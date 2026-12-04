//! Create and verify standalone 7z archives in a private destination stage.

use std::io::{self, Read};
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use same_file::Handle;
use serde::Serialize;
use sevenz_rust2::encoder_options::Lzma2Options;
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderConfiguration, EncoderMethod, NtTime};

use super::super::destination::DestinationParent;
use super::super::free_space::SpaceChecked;
use super::super::provider::{StagingZip, VerifiedFile, check_zip_destination, verify_directory};
use super::super::registry::snapshot_id;
use super::super::{
    ArchiveCapabilities, ArchiveSnapshot, CreatePhase, CreateProgress, CreateReport,
    CreatedArchive, InputAction, NewArchiveInputs, OpenProgressSink, StagedInput, StreamLimits,
};
use super::{
    ArchiveError, ArchiveLimits, ArchiveProvider, Binding, CancellationToken, FilenamePolicy,
    MetadataAction, MetadataField, MetadataOperation, MetadataPolicy, MetadataRule,
    MetadataRuleGroup, MetadataScope, ProviderSource, SevenZipProvider, USER_HEADER_MEMORY_KIB,
    header_error, open_source,
};

pub const SEVENZ_LEVELS: RangeInclusive<u8> = 0..=9;
pub const SEVENZ_DEFAULT_LEVEL: u8 = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct SevenZipWriteOptions {
    /// Level 0 stores files. Levels 1 through 9 use LZMA2.
    pub level: u8,
}

impl Default for SevenZipWriteOptions {
    fn default() -> Self {
        Self {
            level: SEVENZ_DEFAULT_LEVEL,
        }
    }
}

impl SevenZipWriteOptions {
    pub fn summary(self) -> String {
        if self.level == 0 {
            "Store".into()
        } else {
            format!("LZMA2 level {}", self.level)
        }
    }

    fn encoder(self, size: u64) -> EncoderConfiguration {
        if self.level == 0 {
            return EncoderConfiguration::new(EncoderMethod::COPY);
        }
        let mut options = Lzma2Options::from_level(u32::from(self.level));
        // Bound encoder memory and avoid allocating a large dictionary when
        // the member cannot fill it. Higher levels retain their search tuning.
        // Use an exactly representable LZMA2 dictionary size so the header
        // does not round down below the encoder's match distance.
        let maximum = 1_u64 << (u32::from(self.level) + 15);
        let dictionary = size.clamp(4096, maximum).next_power_of_two() as u32;
        options.set_dictionary_size(dictionary);
        options.into()
    }
}

pub const SEVENZ_CREATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Create,
    "Store regular files, folders, and representable modification times.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: &[
            MetadataRule {
                field: MetadataField::ModificationTime,
                action: MetadataAction::Preserve,
                description: "Store the recorded modification time where 7z can represent it.",
            },
            MetadataRule {
                field: MetadataField::Permissions,
                action: MetadataAction::Drop,
                description: "Use destination defaults when extracting.",
            },
            MetadataRule {
                field: MetadataField::LinksAndSpecialFiles,
                action: MetadataAction::Unsupported,
                description: "Only regular files and directories can be written.",
            },
        ],
    }],
);

pub(in crate::archive) fn new_destination(
    destination: &Path,
) -> Result<DestinationParent, ArchiveError> {
    let target =
        DestinationParent::open_file(destination, "choose a 7z filename under an existing parent")?;
    check_zip_destination(&target)?;
    Ok(target)
}

pub(in crate::archive) fn check_creation(
    inputs: &NewArchiveInputs,
    options: &SevenZipWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    cancel.check()?;
    if !SEVENZ_LEVELS.contains(&options.level) {
        return Err(ArchiveError::Unsupported(
            "7z level must be 0 through 9".into(),
        ));
    }
    let summary = inputs.preview().summary();
    if !skip_problems
        && let Some(problem) = inputs.preview().problems().next()
        && let InputAction::Skip { reason } = &problem.action
    {
        return Err(ArchiveError::InputUnavailable {
            path: problem.source.as_ref().map_or_else(
                || problem.path.clone(),
                |path| path.to_string_lossy().into_owned(),
            ),
            reason: reason.to_string(),
        });
    }
    if summary.added == 0 && summary.skipped != 0 {
        return Err(ArchiveError::Unsupported(
            "none of the selected inputs can be added; review the input plan".into(),
        ));
    }
    // Only the write limits bound the entries and bytes: with
    // `StreamLimits::user_started` a 7z takes any number of them.
    if summary.added as u64 > limits.max_entries || summary.bytes > limits.max_total_bytes {
        return Err(ArchiveError::LimitExceeded(
            "7z creation entries or bytes".into(),
        ));
    }

    // The writer collects its header in memory, and the archive must open
    // again when the user opens it. Allow space for each name and
    // conservatively account for its entry, block, dates and checksums,
    // within the header allowance of an open the user starts.
    let mut header_bytes = 128_usize;
    for (name, input) in inputs.staged() {
        cancel.check()?;
        header_bytes = header_bytes.saturating_add(128 + name.encode_utf16().count() * 2);
        if header_bytes > USER_HEADER_MEMORY_KIB * 1024 || input.size > limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(
                "7z creation metadata or entry size".into(),
            ));
        }
    }
    Ok(())
}

pub(in crate::archive) fn create_archive(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &SevenZipWriteOptions,
    skip_problems: bool,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let started = Instant::now();
    let remaining_time = || {
        limits
            .operation_timeout
            .checked_sub(started.elapsed())
            .filter(|remaining| !remaining.is_zero())
            .ok_or_else(|| ArchiveError::LimitExceeded("7z creation deadline".into()))
    };
    let control = || {
        cancel.check()?;
        remaining_time().map(|_| ())
    };
    check_creation(inputs, options, skip_problems, limits, cancel)?;
    control()?;
    let target = new_destination(destination)?;
    let stage = StagingZip::new(&target)?;
    let file = stage.create_file()?;
    // With no limit set nothing else bounds the write: the stage keeps the
    // free-space reserve of its volume, as extraction does.
    let mut writer =
        ArchiveWriter::new(SpaceChecked::new(file.into_std())).map_err(header_error)?;
    let summary = inputs.preview().summary();
    let mut sample = CreateProgress {
        phase: CreatePhase::Writing,
        entries_done: 0,
        entries_total: summary.added as u64,
        bytes_done: 0,
        bytes_total: summary.bytes,
    };
    let mut checksums = Vec::with_capacity(summary.added);
    let mut folders = 0;
    progress(sample);
    for (name, input) in inputs.staged() {
        control()?;
        let mut entry = if input.directory {
            ArchiveEntry::new_directory(name.trim_end_matches('/'))
        } else {
            ArchiveEntry::new_file(name)
        };
        if let Some(time) = modification_time(input) {
            entry.has_last_modified_date = true;
            entry.last_modified_date = time;
        }
        let expected = if input.directory {
            folders += 1;
            verify_directory(input)?;
            writer
                .push_archive_entry::<io::Empty>(entry, None)
                .map_err(header_error)?;
            None
        } else {
            let mut file = VerifiedFile::open(input)?;
            if input.size == 0 {
                file.read(input, &mut [0])?;
                writer
                    .push_archive_entry::<io::Empty>(entry, None)
                    .map_err(header_error)?;
                None
            } else {
                writer.set_content_methods(vec![options.encoder(input.size)]);
                let mut last_reported = sample.bytes_done;
                let report_bytes = |count: usize| {
                    sample.bytes_done += count as u64;
                    if sample.bytes_done - last_reported >= 1024 * 1024 {
                        progress(sample);
                        last_reported = sample.bytes_done;
                    }
                };
                let source = InputReader {
                    file: &mut file,
                    input,
                    control: &control,
                    report_bytes,
                };
                writer
                    .push_archive_entry(entry, Some(source))
                    .map_err(header_error)?;
                Some(
                    file.crc32()
                        .ok_or_else(|| mismatch("input did not reach its verified end"))?,
                )
            }
        };
        checksums.push(expected);
        sample.entries_done += 1;
        progress(sample);
    }
    control()?;
    let file = writer.finish()?.finish()?;
    crate::durable::sync_all(&file)?;
    let bytes_written = file.metadata()?.len();
    // Taken after writing, through the handle written: see create_file.
    let identity = Handle::from_file(file.try_clone()?)?;
    drop(file);
    #[cfg(windows)]
    let identity = stage.seal_for_review(identity)?;
    // Only the creation's own limits bound reading its listing back.
    let archive_limits = ArchiveLimits {
        max_read_bytes: limits.max_read_bytes,
        operation_timeout: remaining_time()?,
        ..ArchiveLimits::user_started()
    };
    let (contents, mut session, metadata_reads) = open_source(
        ProviderSource::new(stage.path(), stage.open_file()?),
        Some(&stage),
        &archive_limits,
        cancel,
        &OpenProgressSink::default(),
    )?;
    if session.identity != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    if session.archive.files.len() != checksums.len() {
        return Err(mismatch("entry count"));
    }

    sample.phase = CreatePhase::Verifying;
    sample.entries_done = 0;
    sample.bytes_done = 0;
    progress(sample);
    let policy = FilenamePolicy::default();
    let verification_limits = StreamLimits {
        max_read_bytes: limits.max_read_bytes - metadata_reads,
        operation_timeout: remaining_time()?,
        ..limits.clone()
    };
    let mut stream = session.stream_for(Binding::Stage(&stage), &verification_limits, cancel)?;
    for (index, ((name, input), checksum)) in inputs.staged().zip(checksums).enumerate() {
        control()?;
        let entry = &session.archive.files[index];
        if entry.name != name.trim_end_matches('/')
            || entry.is_directory != input.directory
            || entry.size != input.size
            || entry.has_crc.then_some(entry.crc as u32) != checksum
            || entry
                .has_last_modified_date
                .then_some(entry.last_modified_date)
                != modification_time(input)
        {
            return Err(mismatch(
                "entry name, type, size, checksum or modification time",
            ));
        }
        if !input.directory {
            let output = stream.copy_entry(index as u64, &mut io::sink(), &mut |written| {
                sample.bytes_done = written.total_bytes_written;
                progress(sample);
            })?;
            if !output.crc32_verified || output.bytes_written != input.size {
                return Err(mismatch("decoded entry data"));
            }
        }
        sample.entries_done += 1;
        progress(sample);
    }
    stream.finish()?;

    let id = snapshot_id()?;
    // Keep subsequent reads on the same limits as an open the user started.
    session.limits = ArchiveLimits::user_started();
    let descriptor = SevenZipProvider.descriptor();
    let capabilities = ArchiveCapabilities::new(&descriptor, descriptor.variants[0].clone());
    sample.phase = CreatePhase::Publishing;
    progress(sample);
    control()?;
    let staged_file = stage.open_file()?;
    if Handle::from_file(staged_file.try_clone()?)? != identity
        || super::SourceStamp::read(&staged_file)? != session.stamp
    {
        return Err(ArchiveError::DestinationChanged);
    }
    drop(staged_file);
    control()?;
    let published = stage.publish(&identity)?;
    // Without hard links or an exclusive rename the file is published as
    // a verified copy, which is another file: the document reads the copy.
    let copy = stage.reopen_copy(&published, None, |file| {
        Ok(Some((
            super::SourceStamp::read(&file)?,
            Handle::from_file(file)?,
        )))
    })?;
    if let Some((stamp, copy)) = copy {
        session.stamp = stamp;
        session.identity = copy;
    }
    #[cfg(windows)]
    if let Some(published) = stage.published_identity(&identity) {
        session.identity = published;
    }
    drop(identity);
    session.path.clone_from(&target.path);
    let snapshot = ArchiveSnapshot::from_parts(
        id,
        target.path.clone(),
        format!("{:x}", session.metadata.revision),
        contents,
        policy,
        capabilities,
        Arc::new(session),
    );
    let warning = target.sync_parent().err().map(|error| {
        format!("the new archive is published, but flushing its folder entry failed: {error}")
    });
    Ok(CreatedArchive {
        report: CreateReport {
            destination: target.path.to_string_lossy().into_owned(),
            format: "7z".into(),
            files: summary.added - folders,
            folders,
            skipped: summary.skipped,
            bytes_written,
            volumes: Vec::new(),
            post_commit_warnings: warning.into_iter().collect(),
        },
        metadata_policy: SEVENZ_CREATE_POLICY,
        snapshot,
    })
}

fn modification_time(input: &StagedInput) -> Option<NtTime> {
    input.modified.and_then(|time| time.try_into().ok())
}

fn mismatch(field: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("the staged 7z failed verification ({field})"))
}

struct InputReader<'a, F> {
    file: &'a mut VerifiedFile,
    input: &'a StagedInput,
    control: &'a dyn Fn() -> Result<(), ArchiveError>,
    report_bytes: F,
}

impl<F: FnMut(usize)> Read for InputReader<'_, F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (self.control)().map_err(io::Error::other)?;
        let count = self
            .file
            .read(self.input, buffer)
            .map_err(io::Error::other)?;
        (self.report_bytes)(count);
        Ok(count)
    }
}
