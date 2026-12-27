//! The ZIP writer shares disk-input validation and the Save publication boundary.

use std::io::{self, BufWriter};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use same_file::Handle;

use super::super::creation::CreationGuard;
use super::super::destination::DestinationParent;
use super::super::free_space::SpaceChecked;
use super::super::zip_metadata::EntryTime;
use super::super::zip_metadata::policy::CREATE_POLICY;
use super::super::{
    ArchiveCapabilities, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveProvider,
    ArchiveSnapshot, CancellationToken, CreateCompression, CreateOptions, CreatePhase,
    CreateProgress, CreateReport, CreatedArchive, EntryKind, FilenamePolicy,
    MAX_CLASSIC_FILE_BYTES, NameState, NewArchiveEncryption, NewArchiveInputs, StagedInput,
    StreamLimits, ZipSizeMode,
};
use super::crypt::AesField;
use super::headers::{u16_at, u32_at};
use super::payload::SessionPassword;
use super::rewrite::{
    PlainCrc32, StagingZip, archive_footer, external_attributes, link_external_attributes,
};
use super::stream::begin_zip_stream;
use super::{OpenedZip, ProviderRecord, ZipProvider, added, hex, read_zip};
use crate::archive::registry::snapshot_id;

mod compress;
mod entries;
mod parallel;
mod parts;
mod pool;
mod records;
#[cfg(test)]
mod tests;

use records::{EntryWriter, InOrder, Record, Sizes};

pub use entries::{AddZipEntryError, NewZipEntry, WrittenZipEntry, ZipEntries, ZipEntriesSummary};
pub(in crate::archive) use parts::create_zip_parts;

pub(in crate::archive) fn create_zip(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let started = Instant::now();
    check_zip_creation(inputs, options, encryption.is_some(), limits, cancel)?;
    let target = new_zip_destination(destination)?;
    create_zip_at(
        inputs, &target, options, encryption, limits, started, cancel, progress,
    )
    .map(|(archive, _)| archive)
}

/// Publish one preflighted output and report its actual verification reads.
#[allow(clippy::too_many_arguments)] // A batch shares its budget.
pub(in crate::archive) fn create_zip_at(
    inputs: &NewArchiveInputs,
    target: &DestinationParent,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    started: Instant,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<(CreatedArchive, u64), ArchiveError> {
    create_guarded(
        inputs,
        target,
        options,
        encryption,
        limits,
        started,
        cancel,
        progress,
        &mut CreationGuard::default(),
    )
}

#[allow(clippy::too_many_arguments)] // ZIP configuration and its publication check.
pub(in crate::archive) fn create_guarded(
    inputs: &NewArchiveInputs,
    target: &DestinationParent,
    options: &CreateOptions,
    encryption: Option<&NewArchiveEncryption>,
    limits: &StreamLimits,
    started: Instant,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
    guard: &mut CreationGuard<'_>,
) -> Result<(CreatedArchive, u64), ArchiveError> {
    cancel.check()?;
    remaining_time(started, limits)?;
    let entries: Vec<_> = inputs.staged().collect();
    let id = snapshot_id()?;
    let descriptor = ZipProvider.descriptor();
    let staging = StagingZip::new(target)?;
    let file = staging.create_file()?;
    guard.set_mark(&staging, &file)?;
    let mut progress_sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: entries.len() as u64,
        bytes_done: 0,
        bytes_total: inputs.preview().summary().bytes,
    };
    progress(progress_sample);
    // Data descriptors carry the actual compressed sizes. Auto can choose a
    // wide descriptor after compression without reserving a ZIP64 header
    // for a file whose actual sizes both fit the classic fields.
    // With No Limits nothing else bounds the write: the stage keeps the
    // free-space reserve of its volume, as extraction does.
    let mut writer = EntryWriter::new(
        InOrder(BufWriter::new(SpaceChecked::new(file))),
        Sizes::Described,
        options.size_mode,
    );
    let entries = parallel::Ordered {
        writer: &mut writer,
        started,
        limits,
        cancel,
        sample: progress_sample,
        progress,
    }
    .write(&entries, options, encryption)?;
    cancel.check()?;
    remaining_time(started, limits)?;
    let (sink, written) = writer.finish(&[])?;
    let bytes_written = written.length;
    let file = sink
        .0
        .into_inner()
        .map_err(|error| ArchiveError::from(error.into_error()))?
        .finish()?;
    crate::durable::sync_all(&file)?;
    // Taken after writing, through the handle written: see create_file.
    let written_identity = Handle::from_file(file.try_clone()?.into_std())?;
    let identity = Handle::from_file(staging.open_file()?)?;
    if identity != written_identity {
        return Err(ArchiveError::DestinationChanged);
    }
    // Windows may defer updating modification time until write handles close.
    // Keep the file identity pinned through a read-only handle during proof.
    drop(written_identity);
    drop(file);

    progress_sample.phase = CreatePhase::Verifying;
    progress_sample.entries_done = 0;
    progress_sample.bytes_done = 0;
    progress(progress_sample);

    let policy = FilenamePolicy::default();
    let mut opened = read_staged_zip(&staging, &policy, limits, started, cancel)?;
    if opened.source.identity.as_ref() != Some(&identity) {
        return Err(ArchiveError::DestinationChanged);
    }
    let zip64 = opened.source.uses_zip64();
    if options.size_mode == ZipSizeMode::Classic && zip64 {
        return Err(ArchiveError::LimitExceeded(
            "archive would require ZIP64".into(),
        ));
    }
    let format = if zip64 { "zip64" } else { "zip" };
    let capability = descriptor
        .variants
        .iter()
        .find(|item| item.id == format)
        .cloned()
        .ok_or_else(|| ArchiveError::Unsupported(format!("no provider descriptor for {format}")))?;

    // The verification decrypts the output with the password, and the
    // returned document keeps it.
    opened
        .source
        .set_password(encryption.map(|encryption| SessionPassword {
            password: encryption.password.share(),
            checked: true,
        }));
    let mut verifier_limits = limits.clone();
    verifier_limits.operation_timeout = remaining_time(started, limits)?;
    verifier_limits.max_read_bytes =
        verification_remaining(limits.max_read_bytes, opened.source.opened_read)?;
    inputs.require_some(entries.len())?;
    let verification_reads = verify_contents(
        &opened,
        &entries,
        true,
        &verifier_limits,
        cancel,
        &mut |entries_done, bytes_done| {
            progress_sample.entries_done = entries_done;
            progress_sample.bytes_done = bytes_done;
            progress(progress_sample);
        },
    )?;

    progress_sample.phase = CreatePhase::Publishing;
    progress(progress_sample);
    let metadata_reads = limits.max_read_bytes - verifier_limits.max_read_bytes;
    let total_reads = metadata_reads + verification_reads;
    guard.check(total_reads)?;
    staging.verify_file(&identity, &opened.source.stamp.get())?;
    cancel.check()?;
    remaining_time(started, limits)?;
    staging.publish(&identity)?;
    let post_commit_warnings = staging.finish_publication(&mut opened.source, identity);
    let (folders, links) = counts(&entries);
    let report = CreateReport {
        destination: target.path.to_string_lossy().into_owned(),
        format: format.into(),
        files: entries.len() - folders - links,
        links,
        folders,
        skipped: inputs.preview().summary().skipped,
        left_out: Vec::new(),
        notes: Vec::new(),
        bytes_written,
        post_commit_warnings,
        volumes: Vec::new(),
        recovery_volumes: Vec::new(),
        self_extracting: None,
    };
    Ok((
        CreatedArchive {
            report,
            metadata_policy: CREATE_POLICY,
            snapshot: ArchiveSnapshot::from_parts(
                id,
                target.path.clone(),
                hex(&opened.source.metadata_revision),
                opened.contents,
                policy,
                ArchiveCapabilities::new(&descriptor, capability),
                Arc::new(opened.source),
            ),
        },
        total_reads,
    ))
}

fn read_staged_zip(
    staging: &StagingZip,
    policy: &FilenamePolicy,
    limits: &StreamLimits,
    started: Instant,
    cancel: &CancellationToken,
) -> Result<OpenedZip, ArchiveError> {
    read_zip(
        super::ProviderSource::new(staging.path(), staging.open_file()?),
        policy,
        // Only the creation's own limits bound reading its listing back.
        &ArchiveLimits {
            max_entries: limits.max_entries,
            max_read_bytes: limits.max_read_bytes,
            operation_timeout: remaining_time(started, limits)?,
            ..ArchiveLimits::user_started()
        },
        cancel,
        &super::super::OpenProgressSink::default(),
        #[cfg(test)]
        None,
    )
    .map_err(staged_error)
}

fn verification_remaining(available: u64, used: u64) -> Result<u64, ArchiveError> {
    available
        .checked_sub(used)
        .ok_or_else(|| ArchiveError::LimitExceeded("new ZIP verification reads".into()))
}

struct CreationVersions {
    local: bool,
    central: bool,
}

impl CreationVersions {
    fn needs_patch(&self) -> bool {
        self.local || self.central
    }
}

fn creation_versions(record: &ProviderRecord) -> CreationVersions {
    let local = &record.local.header;
    let central = &record.raw.header;
    let wide_sizes = [18, 22]
        .iter()
        .any(|&field| u32_at(local, field) == u32::MAX)
        || [20, 24]
            .iter()
            .any(|&field| u32_at(central, field) == u32::MAX);
    let wide_offset = u32_at(central, 42) == u32::MAX;
    CreationVersions {
        local: wide_sizes && u16_at(local, 4) < 45,
        central: (wide_sizes || wide_offset) && u16_at(central, 6) < 45,
    }
}

pub(in crate::archive) fn new_zip_destination(
    destination: &Path,
) -> Result<DestinationParent, ArchiveError> {
    let target = DestinationParent::open_file(
        destination,
        "choose a ZIP filename under an existing parent",
    )?;
    check_zip_destination(&target)?;
    Ok(target)
}

pub(in crate::archive) fn check_zip_destination(
    target: &DestinationParent,
) -> Result<(), ArchiveError> {
    match target.parent.symlink_metadata(&target.leaf) {
        Ok(_) => Err(target.exists_error()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(in crate::archive) fn check_zip_creation(
    inputs: &NewArchiveInputs,
    options: &CreateOptions,
    encrypted: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    cancel.check()?;
    compress::check_level(options.compression)?;
    if !options.skip_problems
        && let Some(problem) = inputs.preview().problems().next()
        && let crate::archive::InputAction::Skip { reason } = &problem.action
    {
        return Err(ArchiveError::InputUnavailable {
            path: problem.source.as_ref().map_or_else(
                || problem.path.clone(),
                |path| path.to_string_lossy().into_owned(),
            ),
            reason: reason.to_string(),
        });
    }
    let summary = inputs.preview().summary();
    if summary.added == 0 && summary.skipped > 0 {
        return Err(ArchiveError::Unsupported(
            "none of the selected inputs can be added; review the input plan".into(),
        ));
    }
    if summary.added as u64 > limits.max_entries || summary.bytes > limits.max_total_bytes {
        return Err(ArchiveError::LimitExceeded(
            "new ZIP entries or total input size".into(),
        ));
    }
    let classic = options.size_mode == ZipSizeMode::Classic;
    if classic && summary.added >= usize::from(u16::MAX) {
        return Err(ArchiveError::LimitExceeded(
            "new ZIP entry count would require ZIP64".into(),
        ));
    }
    let largest = inputs.staged().map(|(_, input)| input.size).max();
    if let Some(size) = largest.filter(|&size| size > 0) {
        compress::check_memory(options.compression, Some(size), limits.decoder_memory)?;
    }
    // The headers' size has no limit of its own: they hold the planned
    // names, which the input plan and the write profile's entry limit bound.
    for (_, input) in inputs.staged() {
        cancel.check()?;
        if input.size > limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded("new ZIP entry size".into()));
        }
        if classic && stored_size(input, encrypted) > MAX_CLASSIC_FILE_BYTES {
            return Err(ArchiveError::LimitExceeded(
                "new ZIP entry size would require ZIP64".into(),
            ));
        }
    }
    Ok(())
}

/// The bytes `input` takes when it does not compress.
fn stored_size(input: &StagedInput, encrypted: bool) -> u64 {
    let added = if encrypted && !input.directory {
        AesField::written(added::STORED).overhead()
    } else {
        0
    };
    input.size.saturating_add(added)
}

/// The record of a planned input.
fn entry_record<'a>(
    (name, raw_name): (&'a str, Option<&'a [u8]>),
    input: &StagedInput,
    options: &CreateOptions,
    password: Option<&'a ArchivePassword>,
    time: EntryTime,
) -> Record<'a> {
    Record {
        name,
        raw_name,
        folder: input.directory,
        // A link's target is short and stays readable as it is.
        compression: if input.link.is_some() {
            CreateCompression::Stored
        } else {
            options.compression
        },
        time,
        attributes: if input.link.is_some() {
            link_external_attributes(input.mode)
        } else {
            external_attributes(input.mode, input.directory)
        },
        comment: "",
        password,
        size: (!input.directory).then_some(input.size),
    }
}

/// How many of `entries` are folders, and how many are links.
fn counts(entries: &[parallel::Entry<'_>]) -> (usize, usize) {
    let folders = entries.iter().filter(|entry| entry.input.directory);
    let links = entries.iter().filter(|entry| entry.input.link.is_some());
    (folders.count(), links.count())
}

struct EntryVerification {
    /// Of the plain data, as it was read from disk.
    crc32: u32,
    method: u16,
    encrypted: bool,
    time: EntryTime,
}

fn verify_contents(
    opened: &OpenedZip,
    entries: &[parallel::Entry<'_>],
    // Whether the records are read as they are written.
    as_written: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<u64, ArchiveError> {
    if opened.contents.entries.len() != entries.len() {
        return Err(ArchiveError::InvalidArchive(
            "written ZIP entry count differs from the plan".into(),
        ));
    }
    let policy = FilenamePolicy::default();
    let mut stream =
        begin_zip_stream(&opened.source, &policy, limits, cancel).map_err(staged_error)?;
    let mut checked_bytes = 0;
    for ((entry, record), written) in opened
        .contents
        .entries
        .iter()
        .zip(&opened.source.records)
        .zip(entries)
    {
        let (name, input, expected) = (written.name, &*written.input, &written.verification);
        // A link's data is its target.
        let size = input
            .link
            .as_ref()
            .map_or(input.size, |target| target.len() as u64);
        let metadata_matches = if input.link.is_some() {
            added::link_metadata_matches(entry, record, expected.time, input.mode)
        } else {
            entry.kind != EntryKind::Symlink
                && added::metadata_matches(entry, record, expected.time, input.mode)
        };
        let named = match &input.raw_path {
            Some(raw) => entry.raw_name_hex == hex(raw),
            None => entry.name.state == NameState::Resolved && entry.name.display == name,
        };
        if !named
            || entry.is_directory != input.directory
            || entry.size != size
            || entry.encrypted != expected.encrypted
            // An AE-2 entry records no CRC-32; its data is compared below.
            || entry.crc32 != if expected.encrypted { 0 } else { expected.crc32 }
            || record.method() != expected.method
            || entry.posix_permissions != Some(input.mode)
            || (as_written && creation_versions(record).needs_patch())
            || !metadata_matches
        {
            return Err(ArchiveError::InvalidArchive(format!(
                "written ZIP entry differs from the plan: {name:?}"
            )));
        }
        let mut found = PlainCrc32::default();
        let mut report = |sample: super::super::StreamProgress| {
            progress(entry.id, checked_bytes + sample.entry_bytes_written);
        };
        if input.link.is_some() {
            // A link is read as its target, never followed.
            stream.verify_entry(entry.id, &mut found, &mut report)
        } else {
            stream.copy_entry(entry.id, &mut found, &mut report)
        }
        .map_err(staged_error)?;
        if found.finalize() != expected.crc32 {
            return Err(ArchiveError::InvalidArchive(format!(
                "written ZIP entry holds other data than its file: {name:?}"
            )));
        }
        checked_bytes += entry.size;
        progress(entry.id + 1, checked_bytes);
    }
    stream
        .finish()
        .map(|totals| totals.bytes_read)
        .map_err(staged_error)
}

fn remaining_time(started: Instant, limits: &StreamLimits) -> Result<Duration, ArchiveError> {
    limits
        .operation_timeout
        .checked_sub(started.elapsed())
        .filter(|remaining| !remaining.is_zero())
        .ok_or_else(|| ArchiveError::LimitExceeded("ZIP creation deadline".into()))
}

fn staged_error(error: ArchiveError) -> ArchiveError {
    if error == ArchiveError::SourceChanged {
        ArchiveError::DestinationChanged
    } else {
        error
    }
}
