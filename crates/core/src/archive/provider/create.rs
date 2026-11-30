//! The ZIP writer shares disk-input validation and the Save publication boundary.

use std::io::{self, BufWriter, Seek, SeekFrom, Write};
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
use super::headers::checked_write_end;
use super::rewrite::{StagingZip, external_attributes};
use super::stream::begin_zip_stream;
use super::{OpenedZip, ZipProvider, added, hex, read_zip};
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
    let mut writer = if options.size_mode == ZipSizeMode::AllowZip64 {
        writer.set_auto_large_file()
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
    file.get_ref().sync_all()?;
    let bytes_written = file.get_ref().metadata()?.len();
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
    let mut remaining_reads = limits.max_read_bytes;
    if checksums.iter().any(|entry| !entry.time.has_dos_date()) {
        let draft = read_staged_zip(&staging, &policy, limits, remaining_reads, started, cancel)?;
        if draft.source.identity != identity {
            return Err(ArchiveError::DestinationChanged);
        }
        remaining_reads = verification_remaining(remaining_reads, draft.bytes_read)?;
        // The streaming writer requires a valid DOS date. Clear its placeholder
        // in both verified headers while the output is still private.
        let mut patch = staging.open_file_to_patch(&identity, &draft.source.stamp)?;
        let file = patch.as_file_mut();
        clear_absent_dos_dates(file, &draft, &entries, &checksums, || {
            cancel.check()?;
            remaining_time(started, limits).map(|_| ())
        })?;
        file.sync_all()?;
    }

    let mut opened = read_staged_zip(&staging, &policy, limits, remaining_reads, started, cancel)?;
    let zip64 = opened.source.uses_zip64();
    if options.size_mode == ZipSizeMode::Classic
        && (zip64 || bytes_written > MAX_CLASSIC_FILE_BYTES)
    {
        return Err(ArchiveError::LimitExceeded(
            "archive would require ZIP64".into(),
        ));
    }
    if opened.source.identity != identity {
        return Err(ArchiveError::DestinationChanged);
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

fn clear_absent_dos_dates(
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
        if !expected.time.has_dos_date() {
            if record.raw.name != name.as_bytes() || record.local.name != name.as_bytes() {
                return Err(ArchiveError::InvalidArchive(format!(
                    "written ZIP entry differs from the plan: {name:?}"
                )));
            }
            // Discovery bounded and validated both fixed headers.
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
