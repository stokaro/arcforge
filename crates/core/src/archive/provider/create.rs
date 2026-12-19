//! The ZIP writer shares disk-input validation and the Save publication boundary.

use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use same_file::Handle;
#[cfg(not(arcforge_variant = "unpacker-free"))]
use zip::AesMode;
use zip::result::ZipError;
use zip::write::FullFileOptions;
use zip::{CompressionMethod, DateTime, System, ZipWriter};

use super::super::creation::CreationGuard;
use super::super::destination::DestinationParent;
use super::super::free_space::SpaceChecked;
use super::super::stream::{DeflateBackend, zip_deflate_way};
use super::super::zip_metadata::EntryTime;
use super::super::zip_metadata::policy::CREATE_POLICY;
use super::super::{
    ArchiveCapabilities, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveProvider,
    ArchiveSnapshot, CancellationToken, CreateCompression, CreateOptions, CreatePhase,
    CreateProgress, CreateReport, CreatedArchive, EntryKind, FilenamePolicy,
    MAX_CLASSIC_FILE_BYTES, NameState, NewArchiveEncryption, NewArchiveInputs, StagedInput,
    StreamLimits, ZIP_DEFLATE_LEVELS, ZipSizeMode,
};
use super::crypt::AesField;
use super::headers::{checked_write_end, u16_at, u32_at, u64_at};
use super::payload::SessionPassword;
use super::rewrite::{
    PlainCrc32, StagingZip, archive_footer, external_attributes, link_external_attributes,
};
use super::stream::begin_zip_stream;
use super::{OpenedZip, ProviderRecord, ZipProvider, added, hex, read_zip};
use crate::archive::registry::snapshot_id;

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
    let writer = ZipWriter::new_stream(BufWriter::new(SpaceChecked::new(file)));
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
    let mut folders = added::InputFolders::default();
    for &(name, input) in &entries {
        cancel.check()?;
        remaining_time(started, limits)?;
        let time = input.zip_time();
        let password = encryption
            .filter(|_| !input.directory)
            .map(|encryption| &encryption.password);
        let file_options = entry_options(input, options, password, time)?;
        let crc32 = if input.directory {
            folders.enter_directory(input)?;
            writer
                .add_directory(name, file_options)
                .map_err(zip_error)?;
            0
        } else if input.link.is_some() {
            // A link made on Unix stores its target as its data, as
            // Info-ZIP writes it. It is read again, not followed.
            let target = folders.verify_link(input)?;
            writer.start_file(name, file_options).map_err(zip_error)?;
            writer.write_all(target.as_bytes())?;
            crc32fast::hash(target.as_bytes())
        } else {
            writer.start_file(name, file_options).map_err(zip_error)?;
            folders.copy_verified(input, cancel, |chunk| {
                remaining_time(started, limits).map_err(io::Error::other)?;
                writer.write_all(chunk)?;
                progress_sample.bytes_done += chunk.len() as u64;
                progress(progress_sample);
                Ok(())
            })?
        };
        let method = if input.directory || input.link.is_some() {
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
            encrypted: password.is_some(),
            time,
        });
        progress_sample.entries_done += 1;
        progress(progress_sample);
    }
    folders.finish()?;
    cancel.check()?;
    remaining_time(started, limits)?;
    let mut file = writer
        .finish()
        .map_err(zip_error)?
        .into_inner()
        .into_inner()
        .map_err(|error| ArchiveError::from(error.into_error()))?
        .finish()?;
    let mut remaining_reads = limits.max_read_bytes;
    let written_len = file.metadata()?.len();
    let bytes_written = if auto_zip64 {
        let (length, reads) = normalize_creation_footer(
            &mut file,
            written_len,
            entries.len() as u64,
            remaining_reads,
        )?;
        remaining_reads = verification_remaining(remaining_reads, reads)?;
        file.set_len(length)?;
        length
    } else if written_len > MAX_CLASSIC_FILE_BYTES {
        return Err(ArchiveError::LimitExceeded(
            "archive would require ZIP64".into(),
        ));
    } else {
        written_len
    };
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
    let mut opened = read_staged_zip(&staging, &policy, limits, remaining_reads, started, cancel)?;
    if opened.source.identity.as_ref() != Some(&identity) {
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
        remaining_reads = verification_remaining(remaining_reads, opened.source.opened_read)?;
        // Normalize headers in the private stage bound to the discovered file.
        let mut patch = staging.open_file_to_patch(&identity, &opened.source.stamp.get())?;
        let file = patch.as_file_mut();
        normalize_creation_headers(file, &opened, &entries, &checksums, || {
            cancel.check()?;
            remaining_time(started, limits).map(|_| ())
        })?;
        crate::durable::sync_all(file)?;
        drop(patch);
        opened = read_staged_zip(&staging, &policy, limits, remaining_reads, started, cancel)?;
        if opened.source.identity.as_ref() != Some(&identity) {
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
        verification_remaining(remaining_reads, opened.source.opened_read)?;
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
    let metadata_reads = limits.max_read_bytes - verifier_limits.max_read_bytes;
    let total_reads = metadata_reads + verification_reads;
    guard.check(total_reads)?;
    staging.verify_file(&identity, &opened.source.stamp.get())?;
    cancel.check()?;
    remaining_time(started, limits)?;
    staging.publish(&identity)?;
    let post_commit_warnings = staging.finish_publication(&mut opened.source, identity);
    let folders = entries.iter().filter(|(_, entry)| entry.directory).count();
    let links = entries
        .iter()
        .filter(|(_, entry)| entry.link.is_some())
        .count();
    let report = CreateReport {
        destination: target.path.to_string_lossy().into_owned(),
        format: format.into(),
        files: entries.len() - folders - links,
        links,
        folders,
        skipped: inputs.preview().summary().skipped,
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
    max_read_bytes: u64,
    started: Instant,
    cancel: &CancellationToken,
) -> Result<OpenedZip, ArchiveError> {
    read_zip(
        super::ProviderSource::new(staging.path(), staging.open_file()?),
        policy,
        // Only the creation's own limits bound reading its listing back.
        &ArchiveLimits {
            max_entries: limits.max_entries,
            max_read_bytes,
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

/// The level the ZIP writer is given for Deflate `level`: zlib-rs's own
/// level, or the one that asks for miniz_oxide, as the level table says.
fn zip_deflate_level(level: u8) -> i64 {
    let way = zip_deflate_way(u32::from(level));
    match way.backend {
        DeflateBackend::MinizOxide => zip::write::miniz_oxide_level(way.level),
        DeflateBackend::ZlibRs => i64::from(way.level),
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

fn entry_options<'a>(
    input: &StagedInput,
    options: &CreateOptions,
    password: Option<&'a ArchivePassword>,
    time: EntryTime,
) -> Result<FullFileOptions<'a, 'static>, ArchiveError> {
    let (date, clock) = time.dos_datetime();
    let modified = if !time.has_dos_date() {
        DateTime::default()
    } else {
        DateTime::try_from_msdos(date, clock).map_err(|error| {
            ArchiveError::Unsupported(format!("ZIP entry modification time: {error}"))
        })?
    };
    let (method, level) = match options.compression {
        // A link's target is short and stays readable as it is.
        _ if input.link.is_some() => (CompressionMethod::Stored, None),
        CreateCompression::Stored => (CompressionMethod::Stored, None),
        CreateCompression::Deflate { level } => {
            (CompressionMethod::Deflated, Some(zip_deflate_level(level)))
        }
    };
    let attributes = if input.link.is_some() {
        link_external_attributes(input.mode)
    } else {
        external_attributes(input.mode, input.directory)
    };
    // The uncompressed size is already known. In Auto mode the descriptor
    // can still widen if the compressed size turns out to require it.
    let needs_wide_size = stored_size(input, password.is_some()) > MAX_CLASSIC_FILE_BYTES;
    let mut result = FullFileOptions::default()
        .compression_method(method)
        .compression_level(level)
        .last_modified_time(modified)
        // The high half of the external attributes encodes Unix permissions on every host.
        .system(System::Unix)
        .external_attributes(attributes)
        .large_file(options.size_mode == ZipSizeMode::AllowZip64 && needs_wide_size);
    #[cfg(arcforge_variant = "unpacker-free")]
    if password.is_some() {
        return Err(super::super::capabilities::not_in_this_build(
            "ZIP encryption",
        ));
    }
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    if let Some(password) = password {
        result = result.with_aes_encryption_bytes(AesMode::Aes256, password.expose());
    }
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
    /// Of the plain data, as it was read from disk.
    crc32: u32,
    method: u16,
    encrypted: bool,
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
        if entry.name.state != NameState::Resolved
            || entry.name.display != name
            || entry.is_directory != input.directory
            || entry.size != size
            || entry.encrypted != expected.encrypted
            // An AE-2 entry records no CRC-32; its data is compared below.
            || entry.crc32 != if expected.encrypted { 0 } else { expected.crc32 }
            || record.method() != expected.method
            || entry.posix_permissions != Some(input.mode)
            || creation_versions(record).needs_patch()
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

fn zip_error(error: ZipError) -> ArchiveError {
    match error {
        ZipError::Io(error) => error.into(),
        error => ArchiveError::InvalidArchive(format!("could not write ZIP: {error}")),
    }
}
