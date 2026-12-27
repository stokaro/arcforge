//! Create a standalone stored cabinet using the MS-CAB record layout.

use std::collections::BTreeSet;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::Arc;

use same_file::Handle;
use sha2::{Digest, Sha256};

use super::super::creation::parts::{PartsTarget, PartsWriter, check_room, joined, publish};
use super::super::destination::DestinationParent;
use super::super::free_space::SpaceChecked;
use super::super::provider::{
    SourceStamp, StagingZip, check_zip_destination, copy_verified, verify_directory,
};
use super::super::registry::{ArchiveProvider, ArchiveSession, ProviderSource, snapshot_id};
use super::super::source::HostFile;
use super::super::write_budget::{WriteBudget, check_entries};
use super::super::{
    ArchiveCapabilities, ArchiveContents, ArchiveError, ArchiveLimits, ArchiveSnapshot,
    CancellationToken, CreatePhase, CreateProgress, CreateReport, CreatedArchive, FilenamePolicy,
    InputAction, NewArchiveInputs, OpenProgressSink, StagedInput, StreamLimits,
};
use super::checksum::block_checksum;
use super::format::{BLOCK_SIZE, NAME_IS_UTF8, SIGNATURE};
use super::policy::{CAB_CREATE_POLICY, MAX_NAME_BYTES};
use super::{CabProvider, CabSession, Place, bytes, read_cabinet, read_cabinet_of};

/// CFHEADER and a single CFFOLDER.
const FILE_TABLE_AT: u32 = 44;
const FILE_RECORD_BYTES: u64 = 16;
const BLOCK_HEADER_BYTES: u64 = 8;
const MAX_FOLDER_BYTES: u64 = u16::MAX as u64 * BLOCK_SIZE as u64;
const MAX_CABINET_BYTES: u64 = i32::MAX as u64;

struct Member<'a> {
    name: &'a str,
    input: &'a StagedInput,
    offset: u32,
    date: u16,
    time: u16,
}

struct Plan<'a> {
    files: Vec<Member<'a>>,
    folders: Vec<&'a StagedInput>,
    bytes: u64,
    data_at: u32,
    blocks: u16,
    cabinet_size: u32,
}

impl<'a> Plan<'a> {
    fn new(
        inputs: &'a NewArchiveInputs,
        skip_problems: bool,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        cancel.check()?;
        if !skip_problems
            && let Some(problem) = inputs.preview().problems().next()
            && let InputAction::Skip { reason } = &problem.action
        {
            return Err(ArchiveError::InputUnavailable {
                path: problem.path.clone(),
                reason: reason.to_string(),
            });
        }
        check_entries(
            limits,
            "CAB creation",
            inputs.staged().map(|(_, input)| input.size),
        )?;
        let mut files = Vec::new();
        let mut directories = Vec::new();
        let mut bytes = 0_u64;
        let mut data_at = u64::from(FILE_TABLE_AT);
        for (name, input) in inputs.staged() {
            cancel.check()?;
            if input.directory {
                directories.push((name, input));
                continue;
            }
            if name.len() > MAX_NAME_BYTES {
                return Err(ArchiveError::Unsupported(format!(
                    "the CAB path “{name}” exceeds {MAX_NAME_BYTES} UTF-8 bytes"
                )));
            }
            if files.len() == usize::from(u16::MAX) {
                return Err(ArchiveError::LimitExceeded("CAB file count".into()));
            }
            let offset = bytes as u32;
            bytes = bytes
                .checked_add(input.size)
                .filter(|&size| size <= MAX_FOLDER_BYTES)
                .ok_or_else(|| ArchiveError::LimitExceeded("CAB folder size".into()))?;
            data_at += FILE_RECORD_BYTES + name.len() as u64 + 1;
            let (date, time) = input.zip_time().dos_datetime();
            files.push(Member {
                name,
                input,
                offset,
                date,
                time,
            });
        }
        let paths: BTreeSet<_> = files.iter().map(|entry| entry.name).collect();
        let mut folders = Vec::with_capacity(directories.len());
        for (name, input) in directories {
            cancel.check()?;
            if !paths
                .range(name..)
                .next()
                .is_some_and(|path| path.starts_with(name))
            {
                return Err(ArchiveError::Unsupported(format!(
                    "CAB cannot include the empty folder “{}”",
                    name.trim_end_matches('/')
                )));
            }
            folders.push(input);
        }
        if files.is_empty() {
            return Err(ArchiveError::Unsupported(
                "choose at least one file to create a CAB archive".into(),
            ));
        }
        let blocks = bytes.div_ceil(BLOCK_SIZE as u64);
        let cabinet_size = data_at + bytes + blocks * BLOCK_HEADER_BYTES;
        if cabinet_size > MAX_CABINET_BYTES {
            return Err(ArchiveError::LimitExceeded("CAB archive size".into()));
        }
        Ok(Self {
            files,
            folders,
            bytes,
            data_at: data_at as u32,
            blocks: blocks as u16,
            cabinet_size: cabinet_size as u32,
        })
    }

    fn header(&self, out: &mut impl Write) -> std::io::Result<()> {
        out.write_all(SIGNATURE)?;
        out.write_all(&[0; 4])?;
        out.write_all(&self.cabinet_size.to_le_bytes())?;
        out.write_all(&[0; 4])?;
        out.write_all(&FILE_TABLE_AT.to_le_bytes())?;
        out.write_all(&[0; 4])?;
        out.write_all(&[3, 1])?; // Version 1.3, minor first.
        out.write_all(&1_u16.to_le_bytes())?; // One folder.
        out.write_all(&(self.files.len() as u16).to_le_bytes())?;
        out.write_all(&[0; 6])?; // No flags, set ID or volume index.
        out.write_all(&self.data_at.to_le_bytes())?;
        out.write_all(&self.blocks.to_le_bytes())?;
        out.write_all(&[0; 2])?; // Stored compression.
        for member in &self.files {
            out.write_all(&(member.input.size as u32).to_le_bytes())?;
            out.write_all(&member.offset.to_le_bytes())?;
            out.write_all(&[0; 2])?; // Index of the one folder.
            out.write_all(&member.date.to_le_bytes())?;
            out.write_all(&member.time.to_le_bytes())?;
            let attributes = if member.name.is_ascii() {
                0
            } else {
                NAME_IS_UTF8
            };
            out.write_all(&attributes.to_le_bytes())?;
            out.write_all(member.name.replace('/', "\\").as_bytes())?;
            out.write_all(&[0])?;
        }
        Ok(())
    }
}

fn stored_block(out: &mut impl Write, block: &[u8]) -> std::io::Result<()> {
    let length = (block.len() as u16).to_le_bytes();
    let sizes = [length[0], length[1], length[0], length[1]];
    let (checksum, _) = block_checksum(sizes, &[], block);
    out.write_all(&checksum.to_le_bytes())?;
    out.write_all(&sizes)?;
    out.write_all(block)
}

pub(in crate::archive) fn check_creation(
    inputs: &NewArchiveInputs,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    Plan::new(inputs, skip_problems, limits, cancel).map(drop)
}

pub(in crate::archive) fn new_destination(
    destination: &Path,
) -> Result<DestinationParent, ArchiveError> {
    let target = DestinationParent::open_file(
        destination,
        "choose a CAB filename under an existing parent",
    )?;
    check_zip_destination(&target)?;
    Ok(target)
}

pub(in crate::archive) fn create_cabinet(
    inputs: &NewArchiveInputs,
    destination: &Path,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let budget = WriteBudget::new("CAB creation", limits);
    budget.run(cancel, |cancel| {
        let plan = Plan::new(inputs, skip_problems, limits, cancel)?;
        write_cabinet(
            inputs,
            &plan,
            destination,
            limits,
            &budget,
            cancel,
            progress,
        )
    })
}

type Checksum = sha2::digest::Output<Sha256>;

impl Plan<'_> {
    fn progress(&self) -> CreateProgress {
        CreateProgress {
            phase: CreatePhase::Writing,
            entries_done: 0,
            entries_total: self.files.len() as u64,
            bytes_done: 0,
            bytes_total: self.bytes,
        }
    }

    /// Write the cabinet, from its start to its end. Returns the SHA-256 of
    /// each file as it was read.
    fn write(
        &self,
        out: &mut impl Write,
        sample: &mut CreateProgress,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(CreateProgress),
    ) -> Result<Vec<Checksum>, ArchiveError> {
        self.header(out)?;
        let mut block = Vec::with_capacity(BLOCK_SIZE);
        let mut expected = Vec::with_capacity(self.files.len());
        for member in &self.files {
            let mut hash = Sha256::new();
            copy_verified(member.input, cancel, |mut data| {
                hash.update(data);
                sample.bytes_done += data.len() as u64;
                while !data.is_empty() {
                    let take = data.len().min(BLOCK_SIZE - block.len());
                    block.extend_from_slice(&data[..take]);
                    data = &data[take..];
                    if block.len() == BLOCK_SIZE {
                        stored_block(out, &block)?;
                        block.clear();
                    }
                }
                progress(*sample);
                Ok(())
            })?;
            expected.push(hash.finalize());
            sample.entries_done += 1;
            progress(*sample);
        }
        if !block.is_empty() {
            stored_block(out, &block)?;
        }
        Ok(expected)
    }

    /// Compare the written cabinet with the plan and with the files as they
    /// were read.
    #[allow(clippy::too_many_arguments)] // The cabinet, and the creation's terms.
    fn check(
        &self,
        contents: &ArchiveContents,
        session: &CabSession,
        expected: Vec<Checksum>,
        limits: &StreamLimits,
        budget: &WriteBudget,
        cancel: &CancellationToken,
        sample: &mut CreateProgress,
        progress: &mut dyn FnMut(CreateProgress),
    ) -> Result<(), ArchiveError> {
        if contents.entries.len() != expected.len()
            || contents.compressed_size != u64::from(self.cabinet_size)
            || !contents.warnings.is_empty()
        {
            return Err(verification_error("cabinet records"));
        }

        sample.phase = CreatePhase::Verifying;
        sample.entries_done = 0;
        sample.bytes_done = 0;
        progress(*sample);
        let verification_limits = StreamLimits {
            max_read_bytes: limits.max_read_bytes.saturating_sub(budget.reads()),
            ..limits.clone()
        };
        let policy = FilenamePolicy::default();
        let mut reader = session.begin_stream(&policy, &verification_limits, cancel)?;
        reader.preflight_entries(&mut contents.entries.iter().map(|entry| entry.id))?;
        for ((entry, member), checksum) in contents.entries.iter().zip(&self.files).zip(expected) {
            let record = &session.set.files[entry.id as usize].record;
            if entry.name.display != member.name
                || entry.size != member.input.size
                || record.offset != member.offset
                || record.date != member.date
                || record.time != member.time
            {
                return Err(verification_error("file name, size, offset or time"));
            }
            let mut hash = Sha256::new();
            let output = reader.copy_entry(entry.id, &mut hash, &mut |at| {
                sample.bytes_done = at.total_bytes_written;
                progress(*sample);
            })?;
            if output.bytes_written != member.input.size || hash.finalize() != checksum {
                return Err(verification_error("file contents"));
            }
            sample.entries_done += 1;
            progress(*sample);
        }
        reader.finish()?;
        Ok(())
    }
}

/// Create the cabinet in the numbered parts of `place`. The parts are read
/// back where they are, as one cabinet, and are not opened again.
#[allow(clippy::too_many_arguments)] // The creation's call for one file.
pub(in crate::archive) fn create_parts(
    inputs: &NewArchiveInputs,
    place: &PartsTarget,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreateReport, ArchiveError> {
    let budget = WriteBudget::new("CAB creation", limits);
    budget.run(cancel, |cancel| {
        let plan = Plan::new(inputs, skip_problems, limits, cancel)?;
        check_room(&place.target, plan.cabinet_size.into())?;
        for folder in &plan.folders {
            cancel.check()?;
            verify_directory(folder)?;
        }
        let stage = StagingZip::new(&place.target)?;
        let mut out = PartsWriter::new(&stage, &place.set, place.size);
        let mut sample = plan.progress();
        progress(sample);
        let expected = plan.write(&mut out, &mut sample, cancel, progress)?;
        let parts = out.finish(cancel)?;
        let source = joined(&stage, &parts, &place.set, cancel)?;
        let first = &parts[0].name;
        let (contents, _, session) = read_cabinet_of(
            Place::File(ProviderSource {
                meter: budget.meter().clone(),
                ..ProviderSource::new(stage.named_path(first), stage.open_named(first)?)
            }),
            Some(Arc::clone(&source)),
            None,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            (cancel, &OpenProgressSink::default()),
        )?;
        plan.check(
            &contents,
            &session,
            expected,
            limits,
            &budget,
            cancel,
            &mut sample,
            progress,
        )?;
        drop(session);
        source.check_unchanged()?;
        drop(source);
        sample.phase = CreatePhase::Publishing;
        progress(sample);
        budget.check()?;
        let published = publish(place, stage, &parts, cancel)?;
        Ok(CreateReport {
            destination: published.paths[0].to_string_lossy().into_owned(),
            format: "cab".into(),
            files: plan.files.len(),
            links: 0,
            folders: plan.folders.len(),
            skipped: inputs.preview().summary().skipped,
            left_out: Vec::new(),
            notes: Vec::new(),
            bytes_written: plan.cabinet_size.into(),
            post_commit_warnings: published.warnings,
            volumes: published.paths,
            recovery_volumes: Vec::new(),
            self_extracting: None,
        })
    })
}

fn write_cabinet(
    inputs: &NewArchiveInputs,
    plan: &Plan<'_>,
    destination: &Path,
    limits: &StreamLimits,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let target = new_destination(destination)?;
    for folder in &plan.folders {
        cancel.check()?;
        verify_directory(folder)?;
    }
    let stage = StagingZip::new(&target)?;
    let file = stage.create_file()?;
    let mut out = BufWriter::new(SpaceChecked::new(file.into_std()));
    let mut sample = plan.progress();
    progress(sample);
    let expected = plan.write(&mut out, &mut sample, cancel, progress)?;
    let file = out
        .into_inner()
        .map_err(|error| error.into_error())?
        .finish()?;
    crate::durable::sync_all(&file)?;
    let identity = Handle::from_file(file)?;
    // No handle that wrote the stage stays open: see reopen_written.
    #[cfg(windows)]
    let identity = stage.seal_for_review(identity)?;
    #[cfg(not(windows))]
    let identity = stage.reopen_written(identity)?;
    let staged = stage.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    let stamp = SourceStamp::of(&staged)?;
    let policy = FilenamePolicy::default();
    let (contents, revision, mut session) = read_cabinet(
        Place::File(ProviderSource {
            meter: budget.meter().clone(),
            ..ProviderSource::new(stage.path(), staged)
        }),
        None,
        &policy,
        &ArchiveLimits::user_started(),
        (cancel, &OpenProgressSink::default()),
    )?;
    plan.check(
        &contents,
        &session,
        expected,
        limits,
        budget,
        cancel,
        &mut sample,
        progress,
    )?;
    let id = snapshot_id()?;
    sample.phase = CreatePhase::Publishing;
    progress(sample);
    cancel.check()?;
    budget.check()?;
    stage.verify_file(&identity, &stamp)?;
    stage.publish(&identity)?;
    session.path.clone_from(&target.path);
    let name = target.leaf.to_string_lossy();
    let mut published = None;
    let mut warnings = stage.finish(identity, &mut |file| {
        let host = Arc::new(HostFile::from_open(
            target.path.clone(),
            file.try_clone()?,
            None,
            false,
        )?);
        session.set.cabinets[0].file =
            bytes::host_cabinet(host.clone(), budget.meter().counter(), &name);
        session.file = std::sync::Mutex::new(file);
        published = Some(host);
        Ok(())
    });
    warnings.extend(published.and_then(|host| host.stamp_published()));
    let descriptor = CabProvider.descriptor();
    let capabilities = ArchiveCapabilities::new(&descriptor, descriptor.variants[0].clone());
    let snapshot = ArchiveSnapshot::from_parts(
        id,
        target.path.clone(),
        revision,
        contents,
        policy,
        capabilities,
        Arc::new(session),
    );
    Ok(CreatedArchive {
        report: CreateReport {
            destination: target.path.to_string_lossy().into_owned(),
            format: "cab".into(),
            files: plan.files.len(),
            links: 0,
            folders: plan.folders.len(),
            skipped: inputs.preview().summary().skipped,
            left_out: Vec::new(),
            notes: Vec::new(),
            bytes_written: u64::from(plan.cabinet_size),
            post_commit_warnings: warnings,
            volumes: Vec::new(),
            recovery_volumes: Vec::new(),
            self_extracting: None,
        },
        snapshot,
        metadata_policy: CAB_CREATE_POLICY,
    })
}

fn verification_error(detail: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!(
        "The staged CAB did not match the planned {detail}."
    ))
}
