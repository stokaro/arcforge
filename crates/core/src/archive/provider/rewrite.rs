//! Publish a classic ZIP copy with staged deletions, names and representations.

use std::collections::BTreeMap;
#[cfg(test)]
use std::collections::BTreeSet;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use same_file::Handle;
use sha2::{Digest, Sha256};

use super::super::destination::{DestinationParent, directory_identity, private_directory_builder};
use super::super::{
    ArchiveEdits, ArchiveError, ArchiveLimits, CancellationToken, EditReport, FilenameChoice,
    FilenameEncoding, FilenamePolicy, NameCandidateId, NameState, NewFolders, ProviderSource,
    Publication, StagedInput, StreamLimits, WrittenArchive,
};
#[cfg(test)]
use super::super::{EntryId, NO_STAGED_FILES, Renames, Utf8Conversions};
use super::added::{self, LocalFields, WrittenData};
use super::file_metadata;
use super::headers::invalid;
use super::representation::{self, CommentWrite, NameWrite, SerializedRepresentation, UTF8_FLAG};
use super::stream::{begin_zip_stream, check_streamable};
use super::{
    ProviderRecord, SourceStamp, SourceState, check_source_identity, entry_edit_error, hex,
    open_source_reader, read_zip, validate_descriptor, validate_local, verify_source,
};

const STAGED_FILE: &str = "archive.zip";

#[cfg(test)]
pub(in crate::archive) fn rewrite_for_test(
    source: &Path,
    removed: &BTreeSet<EntryId>,
    destination: &Path,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    before_publish: impl FnOnce(),
) -> Result<WrittenArchive, ArchiveError> {
    let policy = FilenamePolicy::default();
    rewrite_edits_for_test(
        source,
        &policy,
        ArchiveEdits {
            removed,
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &NewFolders::new(),
            files: &NO_STAGED_FILES,
        },
        destination,
        limits,
        cancel,
        before_publish,
    )
}

#[cfg(test)]
pub(in crate::archive) fn rewrite_edits_for_test(
    source: &Path,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    before_publish: impl FnOnce(),
) -> Result<WrittenArchive, ArchiveError> {
    let opened = read_zip(
        ProviderSource::open(source)?,
        policy,
        &ArchiveLimits::default(),
        cancel,
        None,
    )?;
    rewrite(
        &opened.source,
        policy,
        edits,
        destination,
        Publication::NewFile,
        limits,
        cancel,
        before_publish,
    )
}

/// Run a replacing or new-file save with a hook immediately before commit.
#[cfg(test)]
pub(in crate::archive) fn rewrite_publication_for_test(
    source: &Path,
    removed: &BTreeSet<EntryId>,
    destination: &Path,
    publication: Publication,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    before_publish: impl FnOnce(),
) -> Result<WrittenArchive, ArchiveError> {
    let policy = FilenamePolicy::default();
    let opened = read_zip(
        ProviderSource::open(source)?,
        &policy,
        &ArchiveLimits::default(),
        cancel,
        None,
    )?;
    rewrite(
        &opened.source,
        &policy,
        ArchiveEdits {
            removed,
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &NewFolders::new(),
            files: &NO_STAGED_FILES,
        },
        destination,
        publication,
        limits,
        cancel,
        before_publish,
    )
}

#[allow(clippy::too_many_arguments)] // One transaction; test builds add a hook.
pub(super) fn rewrite(
    source: &SourceState,
    original_policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    #[cfg(test)] before_publish: impl FnOnce(),
) -> Result<WrittenArchive, ArchiveError> {
    cancel.check()?;
    let ArchiveEdits {
        removed,
        renamed,
        utf8,
        archive_comment,
        new_folders,
        files,
    } = edits;
    if !source.can_save_copy() {
        return Err(ArchiveError::Unsupported(
            "Save As currently supports classic ZIP only".into(),
        ));
    }
    if edits.is_empty() {
        return Err(ArchiveError::Unsupported(
            "make at least one change to the ZIP before saving a copy".into(),
        ));
    }
    if let Some(&id) = removed.last().filter(|&&id| id >= source.footer.count) {
        return Err(ArchiveError::EntryNotFound(id));
    }
    for &id in renamed.keys().chain(utf8.keys()) {
        source.record(id)?;
    }
    if let Some(comment) = archive_comment {
        super::super::editing::check_archive_comment(comment)?;
    }
    let footer_comment = archive_comment.map_or(source.footer.comment.as_slice(), str::as_bytes);
    for (&id, input) in &files.replaced {
        if removed.contains(&id) || input.directory || super::is_directory(source.record(id)?) {
            return Err(ArchiveError::Unsupported(
                "only a file entry that stays in the archive can be replaced by a file".into(),
            ));
        }
    }
    let now = SystemTime::now();
    let zone = TimeZone::system();
    let mut directories = new_directories(new_folders, now, &zone)?;
    let mut added_files = Vec::new();
    for (path, input) in &files.added {
        if input.directory {
            directories.push(NewDirectory::from_disk(path, input, now, &zone)?);
        } else {
            if path.is_empty()
                || path.ends_with('/')
                || path.contains('\0')
                || path.len() > usize::from(u16::MAX)
            {
                return Err(ArchiveError::Unsupported(format!(
                    "{path} is not a file path"
                )));
            }
            added_files.push((path.as_bytes(), input));
        }
    }
    directories.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    if directories
        .windows(2)
        .any(|pair| pair[0].name == pair[1].name)
    {
        return Err(ArchiveError::Unsupported(
            "the same folder is staged twice".into(),
        ));
    }
    let folders_added = files.added.values().filter(|input| input.directory).count();
    // Copies of entries, written after the added files in path order. A copy
    // of an entry that the save deletes is still written.
    let mut copies = Vec::with_capacity(files.copied.len());
    // The copy paths of each copied entry, so that each record is matched
    // with its copies once.
    let mut copies_by_source = BTreeMap::<usize, Vec<&str>>::new();
    for (path, &id) in &files.copied {
        let record = source.record(id)?;
        if path.is_empty()
            || path.contains('\0')
            || path.len() > usize::from(u16::MAX)
            || path.ends_with('/') != super::is_directory(record)
        {
            return Err(ArchiveError::Unsupported(format!(
                "{path} cannot be a copy of entry {id}"
            )));
        }
        copies.push((&**path, id as usize));
        copies_by_source
            .entry(id as usize)
            .or_default()
            .push(&**path);
    }
    let source_revision = hex(&source.metadata_revision);
    if source.footer.count > limits.max_entries {
        return Err(ArchiveError::LimitExceeded(
            "ZIP rewrite entry count".into(),
        ));
    }
    let target = DestinationParent::open_file(
        destination,
        "choose a ZIP filename under an existing parent",
    )?;
    let existing = if publication == Publication::NewFile {
        match target.parent.symlink_metadata(&target.leaf) {
            Ok(_) => return Err(target.exists_error()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        None
    } else {
        Some(ExistingTarget::inspect(&target, source, publication)?)
    };
    let read_limits = ArchiveLimits {
        max_read_bytes: limits.max_read_bytes,
        operation_timeout: limits.operation_timeout,
        ..ArchiveLimits::default()
    };
    let mut reader = open_source_reader(source, &read_limits, cancel)?;
    verify_source(&mut reader, source)?;

    // Physical order defines the exact extent of each local record. Central
    // directory ordering and IDs are independent of that order.
    let mut physical: Vec<_> = (0..source.records.len()).collect();
    physical.sort_unstable_by_key(|&index| source.records[index].raw.local_offset);
    let mut expected_start = 0;
    let mut retained_bytes = 0_u64;
    let mut regions = vec![None; physical.len()];
    for &index in &physical {
        reader.check()?;
        let record = &source.records[index];
        let raw = &record.raw;
        if raw.local_offset != expected_start {
            return Err(ArchiveError::Unsupported(
                "overlapping local records or unrecognized ZIP padding".into(),
            ));
        }
        let kept = !removed.contains(&(index as u64));
        let copies_of = copies_by_source.get(&index).map_or(&[][..], Vec::as_slice);
        let copied = !copies_of.is_empty();
        // Raw-copy validation uses record identity and byte extents, never a
        // user-visible path. A qualified raw candidate lets conflicting names
        // remain byte-for-byte intact without forcing a display decision.
        let local = validate_local(
            &mut reader,
            record,
            source.footer.directory_offset,
            Some(raw_verification_choice()),
        )?;
        let end = if raw.flags() & 8 == 0 {
            local.data_end
        } else {
            validate_descriptor(
                &mut reader,
                record,
                local.data_end,
                source.footer.directory_offset,
            )?
        };
        if kept || copied {
            // A replaced entry's old data is not read again, but its copies
            // stream and verify the original data.
            let replacement = files.replaced.get(&(index as u64)).filter(|_| kept);
            if replacement.is_none() || copied {
                check_streamable(record, false)?;
            }
            let size = replacement.map_or(raw.size, |input| input.size);
            // Each copy is read back and verified like a retained entry.
            let verified = raw
                .size
                .checked_mul(copies_of.len() as u64)
                .and_then(|copies| copies.checked_add(if kept { size } else { 0 }));
            retained_bytes = verified
                .and_then(|bytes| retained_bytes.checked_add(bytes))
                .ok_or_else(|| {
                    ArchiveError::LimitExceeded("total size of retained ZIP entries".into())
                })?;
            if size.max(if copied { raw.size } else { 0 }) > limits.max_entry_bytes
                || retained_bytes > limits.max_total_bytes
            {
                return Err(ArchiveError::LimitExceeded(
                    "uncompressed size of retained ZIP entries".into(),
                ));
            }
            // Validate every output representation before creating any output.
            if kept {
                serialized_entry(record, index as u64, &source_revision, edits)?;
            }
            for &path in copies_of {
                serialized_copy(record, index as u64, &source_revision, edits, path)?;
            }
            if raw.flags() & !(0x0800 | 0x000e) != 0 {
                return Err(ArchiveError::Unsupported(
                    "retained entry uses ZIP flags that cannot be saved".into(),
                ));
            }
            regions[index] = Some((local.data_start, local.fingerprint, end));
        }
        expected_start = end;
    }
    if expected_start != source.footer.directory_offset {
        return Err(ArchiveError::Unsupported(
            "unrecognized data before ZIP central directory".into(),
        ));
    }
    for (_, input) in &added_files {
        retained_bytes = retained_bytes.checked_add(input.size).ok_or_else(|| {
            ArchiveError::LimitExceeded("total size of the edited archive's entries".into())
        })?;
        if input.size > limits.max_entry_bytes || retained_bytes > limits.max_total_bytes {
            return Err(ArchiveError::LimitExceeded(
                "uncompressed size of files to add".into(),
            ));
        }
    }
    let entries = source.footer.count - removed.len() as u64;
    if entries + (directories.len() + added_files.len() + copies.len()) as u64
        >= u64::from(u16::MAX)
    {
        return Err(ArchiveError::LimitExceeded(
            "edited archive exceeds the classic ZIP entry count".into(),
        ));
    }
    check_source_identity(&reader, &source.path, &source.identity, &source.stamp)?;

    let mut staging = StagingZip::new(&target)?;
    let (file, identity) = staging.create_file()?;
    if let Some(existing) = &existing {
        existing.check_owner(&file.try_clone()?.into_std().metadata()?, &target)?;
    }
    let mut writer = BufWriter::new(file);
    let mut directory_offset = 0_u64;
    let mut new_offsets = vec![None; regions.len()];
    let mut replaced_data = vec![None; regions.len()];
    let mut local_header = Vec::new();
    for &index in &physical {
        let Some((data_start, fingerprint, end)) = regions[index] else {
            continue;
        };
        if removed.contains(&(index as u64)) {
            // Read only for its copies.
            continue;
        }
        let start = source.records[index].raw.local_offset;
        let header_len = (data_start - start) as usize; // 30 fixed bytes and two u16 lengths
        local_header.resize(header_len, 0);
        reader.read_at(start, &mut local_header)?;
        let actual: [u8; 32] = Sha256::digest(&local_header).into();
        if actual != fingerprint {
            return Err(ArchiveError::SourceChanged);
        }
        let encoded = serialized_entry(
            &source.records[index],
            index as u64,
            &source_revision,
            edits,
        )?;
        if let Some(input) = files.replaced.get(&(index as u64)) {
            let time = EntryTime::of(input.modified.unwrap_or(now), &zone);
            let extra = with_time(representation::replaced_extra(&encoded.local_extra)?, &time)?;
            let fields = LocalFields {
                flags: encoded.local_flags & UTF8_FLAG,
                dos_time: time.dos_time,
                dos_date: time.dos_date,
                name: &encoded.local_name,
                extra: &extra,
            };
            let started = std::time::Instant::now();
            let (data, written) =
                added::write_file(&mut writer, directory_offset, &fields, input, cancel)?;
            reader.exclude_time(started.elapsed());
            replaced_data[index] = Some((data, time, input.mode));
            new_offsets[index] = Some(classic_field(directory_offset)?);
            directory_offset += written;
            classic_field(directory_offset)?;
            continue;
        }
        let written_header = write_local(&mut writer, &mut local_header, &encoded)?;
        let remaining = end - data_start;
        if io::copy(&mut (&mut reader).take(remaining), &mut writer)? != remaining {
            return Err(ArchiveError::SourceChanged);
        }
        new_offsets[index] = Some(classic_field(directory_offset)?);
        directory_offset += remaining + written_header as u64;
        classic_field(directory_offset)?;
    }
    let mut directory_offsets = Vec::with_capacity(directories.len());
    for directory in &directories {
        directory_offsets.push(classic_field(directory_offset)?);
        directory_offset += directory.write_local(&mut writer)? as u64;
        classic_field(directory_offset)?;
    }
    let mut added_records = Vec::with_capacity(added_files.len());
    for &(name, input) in &added_files {
        let time = EntryTime::of(input.modified.unwrap_or(now), &zone);
        let extra = time.extra();
        let fields = LocalFields {
            flags: UTF8_FLAG,
            dos_time: time.dos_time,
            dos_date: time.dos_date,
            name,
            extra: &extra,
        };
        let offset = classic_field(directory_offset)?;
        let started = std::time::Instant::now();
        let (data, written) =
            added::write_file(&mut writer, directory_offset, &fields, input, cancel)?;
        reader.exclude_time(started.elapsed());
        directory_offset += written;
        classic_field(directory_offset)?;
        added_records.push((offset, data, time));
    }
    let mut copy_records = Vec::with_capacity(copies.len());
    for &(path, index) in &copies {
        reader.check()?;
        let (data_start, fingerprint, end) =
            regions[index].ok_or(ArchiveError::EntryNotFound(index as u64))?;
        let start = source.records[index].raw.local_offset;
        local_header.resize((data_start - start) as usize, 0);
        reader.read_at(start, &mut local_header)?;
        let actual: [u8; 32] = Sha256::digest(&local_header).into();
        if actual != fingerprint {
            return Err(ArchiveError::SourceChanged);
        }
        let encoded = serialized_copy(
            &source.records[index],
            index as u64,
            &source_revision,
            edits,
            path,
        )?;
        let written_header = write_local(&mut writer, &mut local_header, &encoded)?;
        // The compressed data and any data descriptor, unchanged.
        let remaining = end - data_start;
        if io::copy(&mut (&mut reader).take(remaining), &mut writer)? != remaining {
            return Err(ArchiveError::SourceChanged);
        }
        copy_records.push((classic_field(directory_offset)?, encoded));
        directory_offset += remaining + written_header as u64;
        classic_field(directory_offset)?;
    }
    let mut directory_size = 0_u64;
    let mut count = 0_u16;
    let mut renamed_count = 0;
    let mut converted_count = 0;
    let mut policy = original_policy.clone();
    policy.entries.clear();
    for (index, offset) in new_offsets.into_iter().enumerate() {
        reader.check()?;
        let Some(offset) = offset else { continue };
        let raw = &source.records[index].raw;
        let encoded = serialized_entry(
            &source.records[index],
            index as u64,
            &source_revision,
            edits,
        )?;
        let mut header = raw.header;
        let mut central_extra = encoded.central_extra.clone();
        let mut central_flags = encoded.central_flags;
        if let Some((data, time, mode)) = replaced_data[index] {
            central_extra = with_time(representation::replaced_extra(&central_extra)?, &time)?;
            central_flags &= UTF8_FLAG;
            header = file_central_header(data, &time, mode);
            if central_flags & UTF8_FLAG == 0 {
                keep_legacy_host(&mut header, &raw.header, mode);
            }
        }
        header[42..46].copy_from_slice(&offset.to_le_bytes());
        set_name_fields(
            &mut header,
            8,
            28,
            central_flags,
            &encoded.central_name,
            &central_extra,
        );
        header[32..34].copy_from_slice(&(encoded.comment.len() as u16).to_le_bytes());
        let renamed_entry = renamed.contains_key(&(index as u64));
        let converted_entry = utf8.contains_key(&(index as u64));
        renamed_count += usize::from(renamed_entry);
        converted_count += usize::from(converted_entry);
        if renamed_entry || converted_entry {
            // New declarations replace any old entry-qualified candidate and
            // override archive-level raw recovery for this output entry only.
            if policy.archive.recovery {
                policy
                    .entries
                    .insert(u64::from(count), FilenameChoice::default());
            }
        } else {
            if let Some(choice) = original_policy.entries.get(&(index as u64)) {
                policy.entries.insert(u64::from(count), *choice);
            }
        }
        for bytes in [
            &header[..],
            &encoded.central_name,
            &central_extra,
            &encoded.comment,
        ] {
            writer.write_all(bytes)?;
            directory_size += bytes.len() as u64;
        }
        count += 1; // Bounded by the classic ZIP count validated on open.
    }
    for (directory, offset) in directories.iter().zip(directory_offsets) {
        reader.check()?;
        if policy.archive.recovery {
            policy
                .entries
                .insert(u64::from(count), FilenameChoice::default());
        }
        directory_size += directory.write_central(&mut writer, offset)? as u64;
        count = count
            .checked_add(1)
            .filter(|&count| count < u16::MAX)
            .ok_or_else(|| {
                ArchiveError::LimitExceeded(
                    "edited archive exceeds the classic ZIP entry count".into(),
                )
            })?;
    }
    for (&(name, input), &(offset, data, time)) in added_files.iter().zip(&added_records) {
        reader.check()?;
        if policy.archive.recovery {
            policy
                .entries
                .insert(u64::from(count), FilenameChoice::default());
        }
        let mut header = file_central_header(data, &time, input.mode);
        let extra = time.extra();
        header[42..46].copy_from_slice(&offset.to_le_bytes());
        set_name_fields(&mut header, 8, 28, UTF8_FLAG, name, &extra);
        for bytes in [&header[..], name, &extra] {
            writer.write_all(bytes)?;
            directory_size += bytes.len() as u64;
        }
        count = count
            .checked_add(1)
            .filter(|&count| count < u16::MAX)
            .ok_or_else(|| {
                ArchiveError::LimitExceeded(
                    "edited archive exceeds the classic ZIP entry count".into(),
                )
            })?;
    }
    for (&(_, index), (offset, encoded)) in copies.iter().zip(&copy_records) {
        reader.check()?;
        if policy.archive.recovery {
            policy
                .entries
                .insert(u64::from(count), FilenameChoice::default());
        }
        // The source's central record with the copy's name fields.
        let mut header = source.records[index].raw.header;
        header[42..46].copy_from_slice(&offset.to_le_bytes());
        set_name_fields(
            &mut header,
            8,
            28,
            encoded.central_flags,
            &encoded.central_name,
            &encoded.central_extra,
        );
        header[32..34].copy_from_slice(&(encoded.comment.len() as u16).to_le_bytes());
        for bytes in [
            &header[..],
            &encoded.central_name,
            &encoded.central_extra,
            &encoded.comment,
        ] {
            writer.write_all(bytes)?;
            directory_size += bytes.len() as u64;
        }
        count = count
            .checked_add(1)
            .filter(|&count| count < u16::MAX)
            .ok_or_else(|| {
                ArchiveError::LimitExceeded(
                    "edited archive exceeds the classic ZIP entry count".into(),
                )
            })?;
    }
    classic_field(directory_offset + directory_size + 22 + footer_comment.len() as u64)?;
    if archive_comment.is_some_and(|comment| !comment.is_empty()) {
        // With the final offsets known, refuse a new comment that would put
        // a second end-record signature after the real one.
        let mut footer = Vec::with_capacity(22 + footer_comment.len());
        write_footer(
            &mut footer,
            directory_offset,
            directory_size,
            count,
            footer_comment,
        )?;
        if super::super::editing::contains_end_signature(&footer[1..]) {
            return Err(ArchiveError::Unsupported(
                "with this length, the comment would form a second ZIP end-record signature; change its length"
                    .into(),
            ));
        }
    }
    write_footer(
        &mut writer,
        directory_offset,
        directory_size,
        count,
        footer_comment,
    )?;
    writer.flush()?;
    // A file stored after a larger compressed attempt can leave bytes past
    // the end record.
    writer
        .get_ref()
        .set_len(directory_offset + directory_size + 22 + footer_comment.len() as u64)?;
    let staged_path = staging.path();
    let mut metadata_warnings = match &existing {
        Some(existing) => existing.preserve_metadata(writer.get_ref(), &staged_path, &target)?,
        None => Vec::new(),
    };
    // Content written from a downloaded archive keeps its mark, whether it
    // goes to a new name or over another file. The source's mark replaces
    // the other file's one; without a source mark the other file's stays.
    if existing.as_ref().is_none_or(|existing| !existing.is_source) {
        let staged = writer.get_ref().try_clone()?.into_std();
        let kept = file_metadata::copy_download_mark(
            source.identity.as_file(),
            &source.path,
            &staged,
            &staged_path,
        )
        .map_err(|error| ArchiveError::Io(error.to_string()))?;
        if !kept
            && !metadata_warnings
                .iter()
                .any(|w| w == file_metadata::MARK_NOT_KEPT)
        {
            metadata_warnings.push(file_metadata::MARK_NOT_KEPT.into());
        }
    }
    writer.get_ref().sync_all()?;
    let bytes_written = writer.get_ref().metadata()?.len();
    drop(writer);

    staging.verify()?;
    // From here on the reads are of the staged output, so a change detected
    // by them belongs to the destination, not to the opened source.
    let staged_changed = |error: ArchiveError| match error {
        ArchiveError::SourceChanged => ArchiveError::DestinationChanged,
        error => error,
    };
    let metadata_limits = ArchiveLimits {
        operation_timeout: reader.remaining_time(),
        ..ArchiveLimits::default()
    };
    let mut saved = read_zip(
        ProviderSource::open(&staging.path())?,
        &policy,
        &metadata_limits,
        cancel,
        #[cfg(test)]
        None,
    )
    .map_err(staged_changed)?;
    if saved.source.identity != identity || saved.contents.entries.len() != usize::from(count) {
        return Err(ArchiveError::DestinationChanged);
    }
    if saved.source.footer.comment != footer_comment {
        return invalid("written ZIP comment differs from the planned comment");
    }
    let retained =
        saved.contents.entries.len() - directories.len() - added_records.len() - copy_records.len();
    let added_start = retained + directories.len();
    let copies_start = added_start + added_records.len();
    for (&(path, index), entry) in copies.iter().zip(&saved.contents.entries[copies_start..]) {
        let original = source
            .records
            .get(index)
            .map(|record| &record.raw)
            .ok_or(ArchiveError::EntryNotFound(index as u64))?;
        if entry.name.state != NameState::Resolved
            || entry.name.display != path
            || entry.is_directory != path.ends_with('/')
            || entry.size != original.size
            || entry.compressed_size != original.compressed_size
            || entry.crc32 != original.crc32()
            || entry.compression_method != original.method()
        {
            return invalid("written ZIP copy differs from the entry it copies");
        }
    }
    for (directory, entry) in directories
        .iter()
        .zip(&saved.contents.entries[retained..added_start])
    {
        if !entry.is_directory
            || entry.name.state != NameState::Resolved
            || entry.name.display.as_bytes() != directory.name
        {
            return invalid("written ZIP folder differs from the planned new folder");
        }
    }
    let written = added_files.iter().zip(&added_records);
    for (((name, _), (_, data, _)), entry) in
        written.zip(&saved.contents.entries[added_start..copies_start])
    {
        if entry.is_directory
            || entry.name.state != NameState::Resolved
            || entry.name.display.as_bytes() != *name
            || !written_matches(entry, data)
        {
            return invalid("written ZIP file differs from the planned added file");
        }
    }
    let retained_ids = (0..source.footer.count).filter(|id| !removed.contains(id));
    for (original, entry) in retained_ids.zip(&saved.contents.entries[..retained]) {
        cancel.check()?;
        let expected = renamed
            .get(&original)
            .map(|name| &**name)
            .or_else(|| utf8.get(&original).map(|conversion| conversion.name()));
        if let Some(expected) = expected
            && (entry.name.state != NameState::Resolved || entry.name.display != expected)
        {
            return invalid("written ZIP name differs from the planned representation");
        }
        if let Some((data, _, _)) = &replaced_data[original as usize]
            && !written_matches(entry, data)
        {
            return invalid("written ZIP entry differs from the planned replacement");
        }
    }
    let verify_limits = StreamLimits {
        operation_timeout: reader.remaining_time(),
        ..limits.clone()
    };
    // This policy is private to byte/CRC verification. It never changes the
    // returned document's names and never supplies a filesystem destination.
    let verification_policy = FilenamePolicy {
        entries: (0..u64::from(count))
            .map(|id| (id, raw_verification_choice()))
            .collect(),
        ..FilenamePolicy::default()
    };
    let mut stream = begin_zip_stream(&saved.source, &verification_policy, &verify_limits, cancel)
        .map_err(staged_changed)?;
    for entry in &saved.contents.entries {
        stream
            .copy_entry(entry.id, &mut io::sink(), &mut |_| {})
            .map_err(staged_changed)?;
    }
    stream.finish().map_err(staged_changed)?;

    #[cfg(test)]
    before_publish();
    verify_source(&mut reader, source)?;
    // Verify the name still references the validated inode. All writes and
    // publication are relative to the initially opened destination handles.
    staging.verify_file(&identity, &saved.source.stamp)?;
    if let Some(existing) = &existing {
        existing.verify_unchanged(&target)?;
    }
    reader.check()?;
    if existing.is_some() {
        staging.replace(&identity)?;
    } else {
        staging.publish()?;
    }
    metadata_warnings.extend(staging.finish_publication(&mut saved.source, &identity));
    Ok(WrittenArchive {
        report: EditReport {
            destination: saved.source.path.to_string_lossy().into_owned(),
            publication: match &existing {
                Some(existing) if existing.is_source => Publication::ReplaceSource,
                _ => publication,
            },
            entries_removed: removed.len(),
            entries_renamed: renamed_count,
            entries_converted: converted_count,
            folders_created: directories.len() - folders_added,
            archive_comment_changed: archive_comment
                .is_some_and(|comment| comment.as_bytes() != source.footer.comment.as_slice()),
            files_added: added_records.len(),
            files_replaced: files.replaced.len(),
            folders_added,
            entries_copied: copy_records.len(),
            entries_retained: usize::from(count)
                - directories.len()
                - added_records.len()
                - copy_records.len()
                - files.replaced.len(),
            bytes_written,
            retained_crc32_verified: true,
            source_revalidated: false,
            post_commit_warnings: metadata_warnings,
        },
        metadata_revision: hex(&saved.source.metadata_revision),
        contents: saved.contents,
        policy,
        disabled: Vec::new(), // The checked output uses the classic ZIP layout.
        session: Arc::new(saved.source),
    })
}

/// The modification time of a written entry: the local time in the MS-DOS
/// fields, as every ZIP tool writes them, and, while it fits, the UTC time
/// in an extended timestamp.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct EntryTime {
    dos_time: u16,
    dos_date: u16,
    unix_time: Option<u32>,
}

impl EntryTime {
    pub(super) fn of(time: SystemTime, zone: &TimeZone) -> Self {
        let timestamp = Timestamp::try_from(time).unwrap_or(Timestamp::UNIX_EPOCH);
        let local = zone.to_datetime(timestamp);
        let (dos_time, dos_date) = dos_fields(
            i64::from(local.year()),
            i64::from(local.month()),
            i64::from(local.day()),
            i64::from(local.hour()),
            i64::from(local.minute()),
            i64::from(local.second()),
        );
        // Many readers take the extended timestamp as a signed 32-bit count, so
        // a time outside 1970-2038 is left to the MS-DOS fields.
        let unix_time = i32::try_from(timestamp.as_second())
            .ok()
            .and_then(|seconds| u32::try_from(seconds).ok());
        Self {
            dos_time,
            dos_date,
            unix_time,
        }
    }

    pub(super) fn dos_datetime(self) -> (u16, u16) {
        (self.dos_date, self.dos_time)
    }

    pub(super) fn utc_seconds(self) -> Option<u32> {
        self.unix_time
    }

    /// The 0x5455 extra field with only the modification time, if any.
    fn extra(&self) -> Vec<u8> {
        let Some(unix_time) = self.unix_time else {
            return Vec::new();
        };
        let mut extra = Vec::with_capacity(9);
        extra.extend_from_slice(&0x5455_u16.to_le_bytes());
        extra.extend_from_slice(&5_u16.to_le_bytes());
        extra.push(1);
        extra.extend_from_slice(&unix_time.to_le_bytes());
        extra
    }
}

/// `fields` followed by the extended timestamp of `time`.
fn with_time(mut fields: Vec<u8>, time: &EntryTime) -> Result<Vec<u8>, ArchiveError> {
    fields.extend_from_slice(&time.extra());
    if fields.len() > usize::from(u16::MAX) {
        return Err(ArchiveError::LimitExceeded("ZIP extra-field bytes".into()));
    }
    Ok(fields)
}

/// External attributes for an entry written from disk or created: the Unix
/// type and permission bits in the high half, as zip writes them on Unix,
/// and the MS-DOS directory and read-only attributes in the low half.
pub(super) fn external_attributes(permissions: u32, directory: bool) -> u32 {
    let kind = if directory { 0o040000 } else { 0o100000 };
    let mut dos = if directory { 0x10 } else { 0 };
    if permissions & 0o200 == 0 {
        dos |= 0x01;
    }
    ((kind | (permissions & 0o7777)) << 16) | dos
}

/// A central header for a file written from disk, without the name, extra,
/// comment and offset fields.
fn file_central_header(data: WrittenData, time: &EntryTime, permissions: u32) -> [u8; 46] {
    let mut header = [0_u8; 46];
    header[..4].copy_from_slice(b"PK\x01\x02");
    // Made by Unix, ZIP 3.0, so readers apply the mode bits.
    header[4..6].copy_from_slice(&0x031e_u16.to_le_bytes());
    header[6..8].copy_from_slice(&20_u16.to_le_bytes());
    header[10..12].copy_from_slice(&data.method.to_le_bytes());
    header[12..14].copy_from_slice(&time.dos_time.to_le_bytes());
    header[14..16].copy_from_slice(&time.dos_date.to_le_bytes());
    header[16..20].copy_from_slice(&data.crc32.to_le_bytes());
    header[20..24].copy_from_slice(&data.compressed.to_le_bytes());
    header[24..28].copy_from_slice(&data.size.to_le_bytes());
    header[38..42].copy_from_slice(&external_attributes(permissions, false).to_le_bytes());
    header
}

/// Readers choose the code page of a name without the UTF-8 flag by the
/// system that made the entry, so a replaced entry with such a name keeps
/// the original "made by" field. Outside Unix hosts the mode bits mean
/// nothing to readers: the original attributes stay, and only the read-only
/// attribute follows the disk file.
fn keep_legacy_host(header: &mut [u8; 46], original: &[u8; 46], permissions: u32) {
    const UNIX: u8 = 3;
    const DARWIN: u8 = 19;
    header[4..6].copy_from_slice(&original[4..6]);
    if !matches!(original[5], UNIX | DARWIN) {
        let attributes =
            u32::from_le_bytes([original[38], original[39], original[40], original[41]]);
        let read_only = u32::from(permissions & 0o200 == 0);
        header[38..42].copy_from_slice(&((attributes & !1) | read_only).to_le_bytes());
    }
}

/// Whether a re-read entry holds the data that was written.
fn written_matches(entry: &super::super::ArchiveEntry, data: &WrittenData) -> bool {
    entry.size == u64::from(data.size)
        && entry.compressed_size == u64::from(data.compressed)
        && entry.crc32 == data.crc32
        && entry.compression_method == data.method
}

/// An explicit directory record: a staged new folder, or a folder from disk.
/// Stored, empty, with a UTF-8 name and Unix directory mode.
struct NewDirectory {
    name: Vec<u8>,
    time: EntryTime,
    /// Unix permission bits.
    permissions: u32,
}

const NEW_DIRECTORY_PERMISSIONS: u32 = 0o755;

/// Records for staged new folders, dated at the save.
fn new_directories(
    folders: &NewFolders,
    now: SystemTime,
    zone: &TimeZone,
) -> Result<Vec<NewDirectory>, ArchiveError> {
    let time = EntryTime::of(now, zone);
    folders
        .iter()
        .map(|folder| NewDirectory::new(folder, time, NEW_DIRECTORY_PERMISSIONS))
        .collect()
}

impl NewDirectory {
    fn new(folder: &str, time: EntryTime, permissions: u32) -> Result<Self, ArchiveError> {
        if !folder.ends_with('/') || folder.len() < 2 || folder.len() > usize::from(u16::MAX) {
            return Err(ArchiveError::Unsupported(format!(
                "{folder} is not a folder path"
            )));
        }
        Ok(Self {
            name: folder.as_bytes().to_vec(),
            time,
            permissions,
        })
    }

    /// A folder added from disk keeps its modification time and permissions.
    fn from_disk(
        folder: &str,
        input: &StagedInput,
        now: SystemTime,
        zone: &TimeZone,
    ) -> Result<Self, ArchiveError> {
        let time = EntryTime::of(input.modified.unwrap_or(now), zone);
        Self::new(folder, time, input.mode)
    }

    fn write_local(&self, writer: &mut impl Write) -> io::Result<usize> {
        let mut header = [0_u8; 30];
        header[..4].copy_from_slice(b"PK\x03\x04");
        header[4..6].copy_from_slice(&20_u16.to_le_bytes());
        header[6..8].copy_from_slice(&UTF8_FLAG.to_le_bytes());
        header[10..12].copy_from_slice(&self.time.dos_time.to_le_bytes());
        header[12..14].copy_from_slice(&self.time.dos_date.to_le_bytes());
        header[26..28].copy_from_slice(&(self.name.len() as u16).to_le_bytes());
        let extra = self.time.extra();
        header[28..30].copy_from_slice(&(extra.len() as u16).to_le_bytes());
        writer.write_all(&header)?;
        writer.write_all(&self.name)?;
        writer.write_all(&extra)?;
        Ok(header.len() + self.name.len() + extra.len())
    }

    fn write_central(&self, writer: &mut impl Write, offset: u32) -> io::Result<usize> {
        let mut header = [0_u8; 46];
        header[..4].copy_from_slice(b"PK\x01\x02");
        // Made by Unix, ZIP 3.0, so readers apply the mode bits.
        header[4..6].copy_from_slice(&0x031e_u16.to_le_bytes());
        header[6..8].copy_from_slice(&20_u16.to_le_bytes());
        header[8..10].copy_from_slice(&UTF8_FLAG.to_le_bytes());
        header[12..14].copy_from_slice(&self.time.dos_time.to_le_bytes());
        header[14..16].copy_from_slice(&self.time.dos_date.to_le_bytes());
        header[28..30].copy_from_slice(&(self.name.len() as u16).to_le_bytes());
        let extra = self.time.extra();
        header[30..32].copy_from_slice(&(extra.len() as u16).to_le_bytes());
        header[38..42].copy_from_slice(&external_attributes(self.permissions, true).to_le_bytes());
        header[42..46].copy_from_slice(&offset.to_le_bytes());
        writer.write_all(&header)?;
        writer.write_all(&self.name)?;
        writer.write_all(&extra)?;
        Ok(header.len() + self.name.len() + extra.len())
    }
}

/// MS-DOS time and date fields for a civil date and time, limited to the
/// years 1980-2107 that the fields can hold.
fn dos_fields(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> (u16, u16) {
    if year < 1980 {
        return (0, (1 << 5) | 1);
    }
    if year > 2107 {
        return ((23 << 11) | (59 << 5) | 29, (127 << 9) | (12 << 5) | 31);
    }
    let time = (hour << 11) | (minute << 5) | (second / 2);
    let date = ((year - 1980) << 9) | (month << 5) | day;
    (time as u16, date as u16)
}

fn classic_field(value: u64) -> Result<u32, ArchiveError> {
    u32::try_from(value)
        .ok()
        .filter(|&field| field < u32::MAX)
        .ok_or_else(|| {
            ArchiveError::LimitExceeded("edited archive exceeds the classic ZIP size limit".into())
        })
}

/// Verify payloads by source ordinal while preserving unresolved name metadata.
fn raw_verification_choice() -> FilenameChoice {
    FilenameChoice {
        representation: Some(NameCandidateId::CentralRaw(FilenameEncoding::Cp437)),
        ..FilenameChoice::default()
    }
}

fn serialized_entry(
    record: &ProviderRecord,
    id: u64,
    revision: &str,
    edits: ArchiveEdits<'_>,
) -> Result<SerializedRepresentation, ArchiveError> {
    let conversion = edits.utf8.get(&id);
    let name = edits
        .renamed
        .get(&id)
        .map(|name| &**name)
        .or_else(|| conversion.map(|value| value.name()));
    if let Some(conversion) = conversion {
        if !conversion.matches_record(id, revision) {
            return Err(ArchiveError::SourceChanged);
        }
        let metadata = representation::prepare_utf8(
            record.representation(),
            name.expect("conversion supplies a name"),
            conversion.choice(),
        )
        .map_err(|error| entry_edit_error(id, error))?;
        if metadata.comment != conversion.comment() {
            return Err(ArchiveError::SourceChanged);
        }
    }
    representation::serialize(
        record.representation(),
        name.map_or(NameWrite::Preserve, NameWrite::Utf8),
        conversion.map_or(CommentWrite::Preserve, |value| {
            CommentWrite::Utf8(value.comment())
        }),
    )
    .map_err(|error| entry_edit_error(id, error))
}

/// The representation of a copy of `record` named `name`: a UTF-8 name, as a
/// rename writes it, and the entry's comment as the save keeps it.
fn serialized_copy(
    record: &ProviderRecord,
    id: u64,
    revision: &str,
    edits: ArchiveEdits<'_>,
    name: &str,
) -> Result<SerializedRepresentation, ArchiveError> {
    let conversion = edits.utf8.get(&id);
    if let Some(conversion) = conversion
        && !conversion.matches_record(id, revision)
    {
        return Err(ArchiveError::SourceChanged);
    }
    representation::serialize(
        record.representation(),
        NameWrite::Utf8(name),
        conversion.map_or(CommentWrite::Preserve, |value| {
            CommentWrite::Utf8(value.comment())
        }),
    )
    .map_err(|error| entry_edit_error(id, error))
}

fn write_local(
    writer: &mut impl Write,
    original: &mut [u8],
    encoded: &SerializedRepresentation,
) -> io::Result<usize> {
    let header = &mut original[..30];
    set_name_fields(
        header,
        6,
        26,
        encoded.local_flags,
        &encoded.local_name,
        &encoded.local_extra,
    );
    writer.write_all(header)?;
    writer.write_all(&encoded.local_name)?;
    writer.write_all(&encoded.local_extra)?;
    Ok(header.len() + encoded.local_name.len() + encoded.local_extra.len())
}

fn set_name_fields(
    header: &mut [u8],
    flags_offset: usize,
    length_offset: usize,
    flags: u16,
    name: &[u8],
    extra: &[u8],
) {
    header[flags_offset..flags_offset + 2].copy_from_slice(&flags.to_le_bytes());
    // Shared serialization validates every u16 field before output creation.
    header[length_offset..length_offset + 2].copy_from_slice(&(name.len() as u16).to_le_bytes());
    header[length_offset + 2..length_offset + 4]
        .copy_from_slice(&(extra.len() as u16).to_le_bytes());
}

fn write_footer(
    writer: &mut impl Write,
    offset: u64,
    size: u64,
    count: u16,
    comment: &[u8],
) -> io::Result<()> {
    let mut footer = [0; 22];
    footer[..4].copy_from_slice(b"PK\x05\x06");
    footer[8..10].copy_from_slice(&count.to_le_bytes());
    footer[10..12].copy_from_slice(&count.to_le_bytes());
    footer[12..16].copy_from_slice(&(size as u32).to_le_bytes());
    footer[16..20].copy_from_slice(&(offset as u32).to_le_bytes());
    footer[20..22].copy_from_slice(&(comment.len() as u16).to_le_bytes());
    writer.write_all(&footer)?;
    writer.write_all(comment)
}

pub(super) struct StagingZip<'a> {
    directory: Dir,
    identity: Handle,
    // A verified output whose publication failed stays for recovery.
    retained: bool,
    // Fields drop in declaration order. Windows denies directory removal
    // until both capability handles to this directory have closed.
    cleanup: StagingLocation<'a>,
}

struct StagingLocation<'a> {
    target: &'a DestinationParent,
    leaf: PathBuf,
    remove_on_drop: bool,
}

impl<'a> StagingZip<'a> {
    pub(super) fn new(target: &'a DestinationParent) -> Result<Self, ArchiveError> {
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random)
            .map_err(|error| ArchiveError::Io(format!("temporary ZIP name: {error}")))?;
        let leaf = PathBuf::from(format!(".arcforge-save-{}", hex(&random)));
        target.verify_parent()?;
        target
            .parent
            .create_dir_with(&leaf, &private_directory_builder())?;
        let directory = target.parent.open_dir_nofollow(&leaf)?;
        let identity = directory_identity(&directory)?;
        Ok(Self {
            directory,
            identity,
            retained: false,
            cleanup: StagingLocation {
                target,
                leaf,
                remove_on_drop: false,
            },
        })
    }

    pub(super) fn create_file(&self) -> Result<(cap_std::fs::File, Handle), ArchiveError> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = self.directory.open_with(STAGED_FILE, &options)?;
        let identity = Handle::from_file(file.try_clone()?.into_std())?;
        Ok((file, identity))
    }

    pub(super) fn open_file(&self) -> Result<std::fs::File, ArchiveError> {
        self.verify()?;
        let mut read = OpenOptions::new();
        read.read(true).follow(FollowSymlinks::No);
        Ok(self.directory.open_with(STAGED_FILE, &read)?.into_std())
    }

    pub(super) fn verify_file(
        &self,
        identity: &Handle,
        expected_stamp: &SourceStamp,
    ) -> Result<(), ArchiveError> {
        let staged = self.open_file()?;
        let stamp = SourceStamp::from_metadata(staged.metadata()?)?;
        if Handle::from_file(staged)? != *identity || stamp != *expected_stamp {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }

    pub(super) fn finish_publication(
        &self,
        source: &mut SourceState,
        identity: &Handle,
    ) -> Option<String> {
        let target = self.cleanup.target;
        source.path.clone_from(&target.path);
        let warning = target.sync_parent().err().map(|error| {
            format!("the new archive is published, but flushing its folder entry failed: {error}")
        });
        // Keep the verified identity through the published name when possible.
        // A Windows handle opened through the staging link can delay its removal.
        let mut read = OpenOptions::new();
        read.read(true).follow(FollowSymlinks::No);
        if let Ok(file) = target.parent.open_with(&target.leaf, &read)
            && let Ok(published) = Handle::from_file(file.into_std())
            && published == *identity
        {
            source.identity = published;
        }
        warning
    }

    fn verify(&self) -> Result<(), ArchiveError> {
        self.cleanup
            .target
            .verify_directory(&self.cleanup.leaf, &self.identity)
    }

    pub(super) fn path(&self) -> PathBuf {
        self.cleanup
            .target
            .parent_path
            .join(&self.cleanup.leaf)
            .join(STAGED_FILE)
    }

    pub(super) fn publish(&self) -> Result<(), ArchiveError> {
        let target = self.cleanup.target;
        self.directory
            .hard_link(STAGED_FILE, &target.parent, &target.leaf)
            .map_err(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    target.exists_error()
                } else {
                    ArchiveError::Io(format!(
                        "could not publish the new ZIP using an exclusive hard link: {error}"
                    ))
                }
            })
    }

    /// Atomically rename the verified output over the existing destination.
    /// The previous file is never unlinked first. A failed rename keeps the
    /// verified output and reports where it is.
    fn replace(&mut self, staged: &Handle) -> Result<(), ArchiveError> {
        let target = self.cleanup.target;
        #[cfg(test)]
        if let Some(error) = take_replace_failure() {
            return Err(self.retain(&error));
        }
        let Err(error) = self
            .directory
            .rename(STAGED_FILE, &target.parent, &target.leaf)
        else {
            return Ok(());
        };
        // A network file system can report an error for a rename that took
        // effect. Then the name already holds the verified archive.
        let mut read = OpenOptions::new();
        read.read(true).follow(FollowSymlinks::No);
        if let Ok(file) = target.parent.open_with(&target.leaf, &read)
            && Handle::from_file(file.into_std()).is_ok_and(|published| &published == staged)
        {
            return Ok(());
        }
        Err(self.retain(&error))
    }

    fn retain(&mut self, error: &io::Error) -> ArchiveError {
        self.retained = true;
        ArchiveError::SaveNotPublished {
            reason: format!("replacing the destination failed: {error}"),
            recovery_path: self.path().to_string_lossy().into_owned(),
        }
    }
}

#[cfg(test)]
mod new_directory_tests {
    use super::*;
    use jiff::tz::{TimeZone, offset};

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds)
    }

    fn record(seconds: u64, zone: &TimeZone) -> NewDirectory {
        new_directories(&NewFolders::from([Arc::from("x/")]), at(seconds), zone)
            .unwrap()
            .remove(0)
    }

    #[test]
    fn dos_fields_hold_the_local_time_and_clamp_to_their_range() {
        // 2026-11-30 01:00 UTC is 2026-11-29 20:00 five hours west of UTC.
        let west = TimeZone::fixed(offset(-5));
        let folder = record(1_796_000_400, &west);
        assert_eq!(
            (folder.time.dos_time, folder.time.dos_date),
            (20 << 11, (46 << 9) | (11 << 5) | 29)
        );
        assert_eq!(folder.time.unix_time, Some(1_796_000_400));
        // The leap day 2024-02-29 12:00:00 UTC, odd seconds rounded down.
        let folder = record(1_709_208_001, &TimeZone::UTC);
        assert_eq!(
            (folder.time.dos_time, folder.time.dos_date),
            (12 << 11, (44 << 9) | (2 << 5) | 29)
        );
        assert_eq!(dos_fields(1979, 12, 31, 23, 59, 59), (0, (1 << 5) | 1));
        assert_eq!(
            dos_fields(2108, 1, 1, 0, 0, 0),
            ((23 << 11) | (59 << 5) | 29, (127 << 9) | (12 << 5) | 31)
        );
    }

    #[test]
    fn the_extended_timestamp_is_left_out_after_2038() {
        let folder = record(2_200_000_000, &TimeZone::UTC);
        assert_eq!(folder.time.unix_time, None);
        assert!(folder.time.extra().is_empty());
        let mut central = Vec::new();
        assert_eq!(folder.write_central(&mut central, 0).unwrap(), 46 + 2);
        assert_eq!(&central[30..32], &[0, 0]);
        assert_eq!(record(1_000, &TimeZone::UTC).time.extra().len(), 9);
    }
}

#[cfg(test)]
thread_local! {
    static REPLACE_FAILURE: std::cell::Cell<Option<io::ErrorKind>> =
        const { std::cell::Cell::new(None) };
}

/// Make the next replacement on this thread fail after full verification.
#[cfg(test)]
pub(in crate::archive) fn fail_next_replace(kind: io::ErrorKind) {
    REPLACE_FAILURE.with(|failure| failure.set(Some(kind)));
}

#[cfg(test)]
fn take_replace_failure() -> Option<io::Error> {
    REPLACE_FAILURE
        .with(std::cell::Cell::take)
        .map(|kind| io::Error::new(kind, "injected replacement failure"))
}

/// The regular file a replacing save will atomically supersede.
struct ExistingTarget {
    identity: Handle,
    stamp: SourceStamp,
    #[cfg(unix)]
    mode: u32,
    #[cfg(unix)]
    uid: u32,
    #[cfg(unix)]
    gid: u32,
    is_source: bool,
}

impl ExistingTarget {
    fn inspect(
        target: &DestinationParent,
        source: &SourceState,
        publication: Publication,
    ) -> Result<Self, ArchiveError> {
        let display = || target.path.to_string_lossy().into_owned();
        let not_writable = |reason: &str| ArchiveError::DestinationNotWritable {
            path: display(),
            reason: reason.into(),
        };
        let metadata = match target.parent.symlink_metadata(&target.leaf) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(if publication == Publication::ReplaceSource {
                    ArchiveError::SourceChanged
                } else {
                    ArchiveError::InvalidDestination(
                        "the file chosen for replacement no longer exists; choose the destination again"
                            .into(),
                    )
                });
            }
            Err(error) => return Err(error.into()),
        };
        if metadata.file_type().is_symlink() {
            return Err(ArchiveError::Unsupported(
                "the destination is a symbolic link; ArcForge replaces only regular files, so save to the link's target or choose another name"
                    .into(),
            ));
        }
        if !metadata.is_file() {
            return Err(ArchiveError::InvalidDestination(
                "the destination exists but is not a regular file".into(),
            ));
        }
        if metadata.permissions().readonly() {
            return Err(not_writable("the file is marked read-only"));
        }
        // Opening for writing without truncation proves this user may change
        // the file now. No byte of the existing file is written.
        let mut options = OpenOptions::new();
        options.write(true).follow(FollowSymlinks::No);
        // A FIFO swapped in after the check above must not block the worker.
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
        }
        let file = target
            .parent
            .open_with(&target.leaf, &options)
            .map_err(|error| match error.kind() {
                io::ErrorKind::PermissionDenied => {
                    not_writable("you do not have permission to change the file")
                }
                io::ErrorKind::ReadOnlyFilesystem => not_writable("the volume is read-only"),
                // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
                _ if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) => {
                    not_writable("another application has the file open")
                }
                _ => error.into(),
            })?;
        let opened = file.metadata()?;
        if !opened.is_file() {
            return Err(ArchiveError::InvalidDestination(
                "the destination exists but is not a regular file".into(),
            ));
        }
        let links = cap_fs_ext::MetadataExt::nlink(&opened);
        if links > 1 {
            return Err(not_writable(&format!(
                "the file has {links} hard links, and replacing it would separate them; save a copy instead"
            )));
        }
        let file = file.into_std();
        let std_metadata = file.metadata()?;
        let identity = Handle::from_file(file)?;
        let is_source = identity == source.identity;
        if publication == Publication::ReplaceSource && !is_source {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(Self {
            identity,
            #[cfg(unix)]
            uid: std::os::unix::fs::MetadataExt::uid(&std_metadata),
            #[cfg(unix)]
            mode: std::os::unix::fs::MetadataExt::mode(&std_metadata),
            #[cfg(unix)]
            gid: std::os::unix::fs::MetadataExt::gid(&std_metadata),
            stamp: SourceStamp::from_metadata(std_metadata)?,
            is_source,
        })
    }

    /// Replacement creates a new file owned by this process. Refuse instead of
    /// silently transferring another user's file to the current user.
    fn check_owner(
        &self,
        staged: &std::fs::Metadata,
        target: &DestinationParent,
    ) -> Result<(), ArchiveError> {
        #[cfg(unix)]
        if std::os::unix::fs::MetadataExt::uid(staged) != self.uid {
            return Err(ArchiveError::DestinationNotWritable {
                path: target.path.to_string_lossy().into_owned(),
                reason: "the file belongs to another user, and replacing it would change its owner"
                    .into(),
            });
        }
        #[cfg(not(unix))]
        let _ = (staged, target);
        Ok(())
    }

    /// Carry the replaced file's group, read/write/execute bits, extended
    /// attributes (POSIX ACLs on Linux) and download mark to the new file.
    /// Returns what could not be kept; losing the download mark is an error.
    fn preserve_metadata(
        &self,
        staged: &cap_std::fs::File,
        staged_path: &Path,
        target: &DestinationParent,
    ) -> Result<Vec<String>, ArchiveError> {
        let mut warnings = Vec::new();
        let staged_std = staged.try_clone()?.into_std();
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            if staged_std.metadata()?.gid() != self.gid
                && let Err(error) = std::os::unix::fs::fchown(&staged_std, None, Some(self.gid))
            {
                warnings.push(format!(
                    "the replaced file's group could not be kept ({error}); the file now has your default group"
                ));
            }
            // After fchown, which may clear special bits.
            staged_std.set_permissions(std::fs::Permissions::from_mode(self.mode & 0o777))?;
        }
        let not_kept = file_metadata::copy_from_replaced(
            self.identity.as_file(),
            &target.path,
            &staged_std,
            staged_path,
        )
        .map_err(|error| ArchiveError::DestinationNotWritable {
            path: target.path.to_string_lossy().into_owned(),
            reason: error.to_string(),
        })?;
        warnings.extend(not_kept.warnings("the replaced file"));
        Ok(warnings)
    }

    /// Detect another application's write or replacement since planning.
    fn verify_unchanged(&self, target: &DestinationParent) -> Result<(), ArchiveError> {
        target.verify_parent()?;
        let mut read = OpenOptions::new();
        read.read(true).follow(FollowSymlinks::No);
        let current = target
            .parent
            .open_with(&target.leaf, &read)
            .map_err(|_| self.changed())?
            .into_std();
        let stamp = SourceStamp::from_metadata(current.metadata()?).map_err(|_| self.changed())?;
        if stamp != self.stamp || Handle::from_file(current)? != self.identity {
            return Err(self.changed());
        }
        Ok(())
    }

    fn changed(&self) -> ArchiveError {
        if self.is_source {
            ArchiveError::SourceChanged
        } else {
            ArchiveError::DestinationChanged
        }
    }
}

impl Drop for StagingZip<'_> {
    fn drop(&mut self) {
        if self.retained {
            return;
        }
        let _ = self.directory.remove_file(STAGED_FILE);
        self.cleanup.remove_on_drop = self.verify().is_ok();
    }
}

impl Drop for StagingLocation<'_> {
    fn drop(&mut self) {
        if self.remove_on_drop {
            let _ = self.target.parent.remove_dir(&self.leaf);
        }
    }
}
