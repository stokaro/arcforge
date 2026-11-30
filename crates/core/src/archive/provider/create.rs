//! The ZIP writer shares disk-input validation and the Save publication boundary.

use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use same_file::Handle;
use zip::result::ZipError;
use zip::write::FullFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

use super::super::destination::DestinationParent;
use super::super::zip_metadata::EntryTime;
use super::super::{
    ArchiveCapabilities, ArchiveError, ArchiveLimits, ArchiveProvider, ArchiveSnapshot,
    CancellationToken, CreateCompression, CreateOptions, CreatePhase, CreateProgress, CreateReport,
    CreatedArchive, FilenamePolicy, MAX_CLASSIC_FILE_BYTES, NameState, NewArchiveInputs,
    StagedInput, StreamLimits, ZIP_DEFLATE_LEVELS, ZipSizeMode,
};
use super::headers::{checked_write_end, u16_at, u32_at, u64_at};
use super::rewrite::{StagingZip, archive_footer, external_attributes};
use super::stream::begin_zip_stream;
use super::{OpenedZip, ProviderRecord, ZipProvider, added, hex, read_zip};
use crate::archive::registry::snapshot_id;

pub(in crate::archive) fn create_zip(
    inputs: &NewArchiveInputs,
    destination: &Path,
    options: &CreateOptions,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<CreatedArchive, ArchiveError> {
    let started = Instant::now();
    check_zip_creation(inputs, options, limits, cancel)?;
    let target = new_zip_destination(destination)?;
    create_zip_at(inputs, &target, options, limits, started, cancel, progress)
        .map(|(archive, _)| archive)
}

/// Publish one preflighted output and report its actual verification reads.
pub(in crate::archive) fn create_zip_at(
    inputs: &NewArchiveInputs,
    target: &DestinationParent,
    options: &CreateOptions,
    limits: &StreamLimits,
    started: Instant,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(CreateProgress),
) -> Result<(CreatedArchive, u64), ArchiveError> {
    cancel.check()?;
    remaining_time(started, limits)?;
    let entries: Vec<_> = inputs.staged().collect();
    let id = snapshot_id()?;
    let descriptor = ZipProvider.descriptor();
    let staging = StagingZip::new(target)?;
    let (file, written_identity) = staging.create_file()?;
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
    let writer = ZipWriter::new_stream(BufWriter::new(file));
    let auto_zip64 = options.size_mode == ZipSizeMode::AllowZip64;
    let mut writer = if auto_zip64 {
        let mut writer = writer.set_auto_large_file();
        // Force an empty, fixed-length ZIP64 trailer while streaming. The
        // dependency otherwise leaves the exact reserved count without a
        // ZIP64 footer, and can emit classic version values in a ZIP64 footer.
        writer.set_raw_zip64_extensible_data_sector(Box::default());
        writer
    } else {
        writer
    };
    let mut checksums = Vec::with_capacity(entries.len());
    for &(name, input) in &entries {
        cancel.check()?;
        remaining_time(started, limits)?;
        let time = input.zip_time();
        let file_options = entry_options(input, options, time)?;
        let crc32 = if input.directory {
            verify_directory_input(input)?;
            writer
                .add_directory(name, file_options)
                .map_err(zip_error)?;
            0
        } else {
            writer.start_file(name, file_options).map_err(zip_error)?;
            added::copy_verified(input, cancel, |chunk| {
                remaining_time(started, limits).map_err(io::Error::other)?;
                writer.write_all(chunk)?;
                progress_sample.bytes_done += chunk.len() as u64;
                progress(progress_sample);
                Ok(())
            })?
        };
        let method = if input.directory {
            added::STORED
        } else {
            match options.compression {
                CreateCompression::Stored => added::STORED,
                CreateCompression::Deflate { .. } => added::DEFLATED,
            }
        };
        checksums.push(EntryVerification {
            crc32,
            method,
            time,
        });
        progress_sample.entries_done += 1;
        progress(progress_sample);
    }
    cancel.check()?;
    remaining_time(started, limits)?;
    let mut file = writer.finish().map_err(zip_error)?.into_inner();
    file.flush()?;
    let mut remaining_reads = limits.max_read_bytes;
    let written_len = file.get_ref().metadata()?.len();
    let bytes_written = if auto_zip64 {
        let (length, reads) = normalize_creation_footer(
            file.get_mut(),
            written_len,
            entries.len() as u64,
            remaining_reads,
        )?;
        remaining_reads = verification_remaining(remaining_reads, reads)?;
        file.get_ref().set_len(length)?;
        length
    } else if written_len > MAX_CLASSIC_FILE_BYTES {
        return Err(ArchiveError::LimitExceeded(
            "archive would require ZIP64".into(),
        ));
    } else {
        written_len
    };
    file.get_ref().sync_all()?;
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
    let mut opened = read_staged_zip(&staging, &policy, limits, remaining_reads, started, cancel)?;
    if opened.source.identity != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    let zip64 = opened.source.uses_zip64();
    if !auto_zip64 && zip64 {
        return Err(ArchiveError::LimitExceeded(
            "archive would require ZIP64".into(),
        ));
    }
    if checksums.iter().any(|entry| !entry.time.has_dos_date())
        || opened
            .source
            .records
            .iter()
            .any(|record| creation_versions(record).needs_patch())
    {
        remaining_reads = verification_remaining(remaining_reads, opened.bytes_read)?;
        // Normalize headers in the private stage bound to the discovered file.
        let mut patch = staging.open_file_to_patch(&identity, &opened.source.stamp)?;
        let file = patch.as_file_mut();
        normalize_creation_headers(file, &opened, &entries, &checksums, || {
            cancel.check()?;
            remaining_time(started, limits).map(|_| ())
        })?;
        file.sync_all()?;
        drop(patch);
        opened = read_staged_zip(&staging, &policy, limits, remaining_reads, started, cancel)?;
        if opened.source.identity != identity {
            return Err(ArchiveError::DestinationChanged);
        }
    }
    let format = if zip64 { "zip64" } else { "zip" };
    let capability = descriptor
        .variants
        .iter()
        .find(|item| item.id == format)
        .cloned()
        .ok_or_else(|| ArchiveError::Unsupported(format!("no provider descriptor for {format}")))?;

    let mut verifier_limits = limits.clone();
    verifier_limits.operation_timeout = remaining_time(started, limits)?;
    verifier_limits.max_read_bytes = verification_remaining(remaining_reads, opened.bytes_read)?;
    let verification_reads = verify_contents(
        &opened,
        &entries,
        &checksums,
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
    staging.verify_file(&identity, &opened.source.stamp)?;
    cancel.check()?;
    remaining_time(started, limits)?;
    staging.publish(&identity)?;
    let post_commit_warnings = staging.finish_publication(&mut opened.source, &identity);
    let folders = entries.iter().filter(|(_, entry)| entry.directory).count();
    let report = CreateReport {
        destination: target.path.to_string_lossy().into_owned(),
        format: format.into(),
        files: entries.len() - folders,
        folders,
        skipped: inputs.preview().summary().skipped,
        bytes_written,
        post_commit_warnings: post_commit_warnings.into_iter().collect(),
    };
    let metadata_reads = limits.max_read_bytes - verifier_limits.max_read_bytes;
    let total_reads = metadata_reads + verification_reads;
    Ok((
        CreatedArchive {
            report,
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
    max_read_bytes: u64,
    started: Instant,
    cancel: &CancellationToken,
) -> Result<OpenedZip, ArchiveError> {
    read_zip(
        super::ProviderSource {
            path: staging.path(),
            file: staging.open_file()?,
        },
        policy,
        &ArchiveLimits {
            max_entries: limits.max_entries,
            max_read_bytes,
            operation_timeout: remaining_time(started, limits)?,
            ..ArchiveLimits::default()
        },
        cancel,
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

/// Replace the fixed trailer emitted by the streaming writer with the
/// shared single-disk footer. The caller still owns the original writer
/// handle and charges the exact footer reads to the verification budget.
fn normalize_creation_footer(
    file: &mut (impl Read + Seek + Write),
    written_len: u64,
    count: u64,
    available_reads: u64,
) -> Result<(u64, u64), ArchiveError> {
    const TRAILER_BYTES: u64 = 98;
    let end = written_len.checked_sub(TRAILER_BYTES).ok_or_else(|| {
        ArchiveError::InvalidArchive("written ZIP has no fixed ZIP64 trailer".into())
    })?;
    verification_remaining(available_reads, TRAILER_BYTES)?;
    let mut trailer = [0; TRAILER_BYTES as usize];
    file.seek(SeekFrom::Start(end))?;
    file.read_exact(&mut trailer)?;
    let size = u64_at(&trailer, 40);
    let offset = u64_at(&trailer, 48);
    if trailer[..4] != *b"PK\x06\x06"
        || u64_at(&trailer, 4) != 44
        || u32_at(&trailer, 16) != 0
        || u32_at(&trailer, 20) != 0
        || u64_at(&trailer, 24) != count
        || u64_at(&trailer, 32) != count
        || checked_write_end(offset, size)? != end
        || trailer[56..60] != *b"PK\x06\x07"
        || u32_at(&trailer, 60) != 0
        || u64_at(&trailer, 64) != end
        || u32_at(&trailer, 72) != 1
        || trailer[76..80] != *b"PK\x05\x06"
        || u16_at(&trailer, 96) != 0
    {
        return Err(ArchiveError::InvalidArchive(
            "written ZIP trailer disagrees with the plan".into(),
        ));
    }

    let mut reads = TRAILER_BYTES;
    let locator_lookalike = if size >= 20 {
        // Removing the provisional ZIP64 records would expose this suffix
        // exactly where readers search for a locator.
        reads += 4;
        verification_remaining(available_reads, reads)?;
        let mut signature = [0; 4];
        file.seek(SeekFrom::Start(end - 20))?;
        file.read_exact(&mut signature)?;
        signature == *b"PK\x06\x07"
    } else {
        false
    };
    let footer = archive_footer(offset, size, count, &[], locator_lookalike)?;
    file.seek(SeekFrom::Start(end))?;
    file.write_all(&footer)?;
    Ok((checked_write_end(end, footer.len() as u64)?, reads))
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

fn normalize_creation_headers(
    file: &mut (impl Seek + Write),
    opened: &OpenedZip,
    entries: &[(&str, &StagedInput)],
    checksums: &[EntryVerification],
    check_limits: impl Fn() -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    if opened.source.records.len() != entries.len() {
        return Err(ArchiveError::InvalidArchive(
            "written ZIP entry count differs from the plan".into(),
        ));
    }
    let mut central_offset = opened.source.footer.directory_offset;
    for ((record, &(name, _)), expected) in opened.source.records.iter().zip(entries).zip(checksums)
    {
        check_limits()?;
        if record.raw.name != name.as_bytes() || record.local.name != name.as_bytes() {
            return Err(ArchiveError::InvalidArchive(format!(
                "written ZIP entry differs from the plan: {name:?}"
            )));
        }
        let versions = creation_versions(record);
        if versions.local {
            file.seek(SeekFrom::Start(checked_write_end(
                record.raw.local_offset,
                4,
            )?))?;
            file.write_all(&45_u16.to_le_bytes())?;
        }
        if versions.central {
            file.seek(SeekFrom::Start(checked_write_end(central_offset, 6)?))?;
            file.write_all(&45_u16.to_le_bytes())?;
        }
        if !expected.time.has_dos_date() {
            // The streaming writer requires a valid DOS date. Clear its
            // placeholder in both verified headers.
            for offset in [
                checked_write_end(record.raw.local_offset, 10)?,
                checked_write_end(central_offset, 12)?,
            ] {
                file.seek(SeekFrom::Start(offset))?;
                file.write_all(&[0; 4])?;
            }
        }
        central_offset = record.raw.next_offset;
    }
    Ok(())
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
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    cancel.check()?;
    if let CreateCompression::Deflate { level } = options.compression
        && !ZIP_DEFLATE_LEVELS.contains(&level)
    {
        return Err(ArchiveError::Unsupported(
            "Deflate level must be 1 through 9".into(),
        ));
    }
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
    // Both headers carry the name, a timestamp and at most three wide
    // fields. Leave room for the end records as well.
    let mut metadata = 98_u64;
    let max_metadata = ArchiveLimits::default().max_metadata_bytes;
    for (path, input) in inputs.staged() {
        cancel.check()?;
        metadata = metadata.saturating_add((path.len() as u64).saturating_mul(2) + 142);
        if metadata > max_metadata {
            return Err(ArchiveError::LimitExceeded("new ZIP metadata bytes".into()));
        }
        if input.size > limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded("new ZIP entry size".into()));
        }
        if classic && input.size > MAX_CLASSIC_FILE_BYTES {
            return Err(ArchiveError::LimitExceeded(
                "new ZIP entry size would require ZIP64".into(),
            ));
        }
    }
    Ok(())
}

fn entry_options(
    input: &StagedInput,
    options: &CreateOptions,
    time: EntryTime,
) -> Result<FullFileOptions<'static, 'static>, ArchiveError> {
    let (date, clock) = time.dos_datetime();
    let modified = if !time.has_dos_date() {
        DateTime::default()
    } else {
        DateTime::try_from_msdos(date, clock).map_err(|error| {
            ArchiveError::Unsupported(format!("ZIP entry modification time: {error}"))
        })?
    };
    let (method, level) = match options.compression {
        CreateCompression::Stored => (CompressionMethod::Stored, None),
        CreateCompression::Deflate { level } => {
            (CompressionMethod::Deflated, Some(i64::from(level)))
        }
    };
    // The uncompressed size is already known. In Auto mode the descriptor
    // can still widen if the compressed size turns out to require it.
    let needs_wide_size = input.size > MAX_CLASSIC_FILE_BYTES;
    let mut result = FullFileOptions::default()
        .compression_method(method)
        .compression_level(level)
        .last_modified_time(modified)
        .external_attributes(external_attributes(input.mode, input.directory))
        .large_file(options.size_mode == ZipSizeMode::AllowZip64 && needs_wide_size);
    if let Some(seconds) = time.utc_seconds() {
        let mut payload = [1_u8, 0, 0, 0, 0];
        payload[1..].copy_from_slice(&seconds.to_le_bytes());
        result
            .add_extra_field(0x5455, payload, false)
            .map_err(zip_error)?;
    }
    Ok(result)
}

struct EntryVerification {
    crc32: u32,
    method: u16,
    time: EntryTime,
}

fn verify_contents(
    opened: &OpenedZip,
    entries: &[(&str, &StagedInput)],
    checksums: &[EntryVerification],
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
    for (((entry, record), &(name, input)), expected) in opened
        .contents
        .entries
        .iter()
        .zip(&opened.source.records)
        .zip(entries)
        .zip(checksums)
    {
        let mut dos_time = [0; 4];
        dos_time[..2].copy_from_slice(&expected.time.dos_time.to_le_bytes());
        dos_time[2..].copy_from_slice(&expected.time.dos_date.to_le_bytes());
        if entry.name.state != NameState::Resolved
            || entry.name.display != name
            || entry.is_directory != input.directory
            || entry.size != input.size
            || entry.crc32 != expected.crc32
            || entry.compression_method != expected.method
            || creation_versions(record).needs_patch()
            || entry.modified_time.utc_seconds != expected.time.utc_seconds().map(i64::from)
            || record.raw.header[12..16] != dos_time
            || record.local.header[10..14] != dos_time
            || entry.unix_mode != Some(external_attributes(input.mode, input.directory) >> 16)
        {
            return Err(ArchiveError::InvalidArchive(format!(
                "written ZIP entry differs from the plan: {name:?}"
            )));
        }
        stream
            .copy_entry(entry.id, &mut io::sink(), &mut |sample| {
                progress(entry.id, checked_bytes + sample.entry_bytes_written);
            })
            .map_err(staged_error)?;
        checked_bytes += entry.size;
        progress(entry.id + 1, checked_bytes);
    }
    stream
        .finish()
        .map(|totals| totals.bytes_read)
        .map_err(staged_error)
}

fn verify_directory_input(input: &StagedInput) -> Result<(), ArchiveError> {
    if std::fs::symlink_metadata(&input.source)
        .is_ok_and(|metadata| metadata.is_dir() && input.same_file(&metadata))
    {
        Ok(())
    } else {
        Err(ArchiveError::InputUnavailable {
            path: input.source.to_string_lossy().into_owned(),
            reason: "directory was removed or replaced after planning".into(),
        })
    }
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

fn zip_error(error: ZipError) -> ArchiveError {
    match error {
        ZipError::Io(error) => error.into(),
        error => ArchiveError::InvalidArchive(format!("could not write ZIP: {error}")),
    }
}
