//! Publish a classic ZIP copy with staged deletions, names and representations.

#[cfg(test)]
use std::collections::BTreeSet;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use same_file::Handle;
use sha2::{Digest, Sha256};

use super::super::destination::{DestinationParent, directory_identity, private_directory_builder};
use super::super::{
    ArchiveEdits, ArchiveError, ArchiveLimits, CancellationToken, EditReport, FilenameChoice,
    FilenameEncoding, FilenamePolicy, NameCandidateId, NameState, ProviderSource, StreamLimits,
    WrittenArchive,
};
#[cfg(test)]
use super::super::{EntryId, Renames, Utf8Conversions};
use super::headers::invalid;
use super::representation::{self, CommentWrite, NameWrite, SerializedRepresentation};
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
        limits,
        cancel,
        before_publish,
    )
}

pub(super) fn rewrite(
    source: &SourceState,
    original_policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    #[cfg(test)] before_publish: impl FnOnce(),
) -> Result<WrittenArchive, ArchiveError> {
    cancel.check()?;
    let ArchiveEdits {
        removed,
        renamed,
        utf8,
    } = edits;
    if !source.can_save_copy() {
        return Err(ArchiveError::Unsupported(
            "Save As currently supports classic ZIP only".into(),
        ));
    }
    if removed.is_empty() && renamed.is_empty() && utf8.is_empty() {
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
    let source_revision = hex(&source.metadata_revision);
    if source.footer.count > limits.max_entries {
        return Err(ArchiveError::LimitExceeded(
            "ZIP rewrite entry count".into(),
        ));
    }
    let target = DestinationParent::open(
        destination,
        "choose a new ZIP filename under an existing parent",
    )?;
    match target.parent.symlink_metadata(&target.leaf) {
        Ok(_) => return Err(target.exists_error()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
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
        if kept {
            check_streamable(record)?;
            retained_bytes = retained_bytes.checked_add(raw.size).ok_or_else(|| {
                ArchiveError::LimitExceeded("total size of retained ZIP entries".into())
            })?;
            if raw.size > limits.max_entry_bytes || retained_bytes > limits.max_total_bytes {
                return Err(ArchiveError::LimitExceeded(
                    "uncompressed size of retained ZIP entries".into(),
                ));
            }
            // Validate every output representation before creating any output.
            serialized_entry(record, index as u64, &source_revision, edits)?;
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
    check_source_identity(&reader, &source.path, &source.identity, &source.stamp)?;

    let staging = StagingZip::new(&target)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = staging.directory.open_with(STAGED_FILE, &options)?;
    let identity = Handle::from_file(file.try_clone()?.into_std())?;
    let mut writer = BufWriter::new(file);
    let mut directory_offset = 0_u64;
    let mut new_offsets = vec![None; regions.len()];
    let mut local_header = Vec::new();
    for index in physical {
        let Some((data_start, fingerprint, end)) = regions[index] else {
            continue;
        };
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
        let written_header = write_local(&mut writer, &mut local_header, &encoded)?;
        let remaining = end - data_start;
        if io::copy(&mut (&mut reader).take(remaining), &mut writer)? != remaining {
            return Err(ArchiveError::SourceChanged);
        }
        new_offsets[index] = Some(classic_field(directory_offset)?);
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
            &encoded.central_extra,
            &encoded.comment,
        ] {
            writer.write_all(bytes)?;
            directory_size += bytes.len() as u64;
        }
        count += 1; // Bounded by the classic ZIP count validated on open.
    }
    classic_field(directory_offset + directory_size + 22 + source.footer.comment.len() as u64)?;
    write_footer(
        &mut writer,
        directory_offset,
        directory_size,
        count,
        &source.footer.comment,
    )?;
    writer.flush()?;
    writer.get_ref().sync_all()?;
    let bytes_written = writer.get_ref().metadata()?.len();
    drop(writer);

    staging.verify()?;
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
    )?;
    if saved.source.identity != identity || saved.contents.entries.len() != usize::from(count) {
        return Err(ArchiveError::DestinationChanged);
    }
    let retained_ids = (0..source.footer.count).filter(|id| !removed.contains(id));
    for (original, entry) in retained_ids.zip(&saved.contents.entries) {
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
    let mut stream = begin_zip_stream(&saved.source, &verification_policy, &verify_limits, cancel)?;
    for entry in &saved.contents.entries {
        stream.copy_entry(entry.id, &mut io::sink(), &mut |_| {})?;
    }
    stream.finish()?;

    #[cfg(test)]
    before_publish();
    verify_source(&mut reader, source)?;
    // Verify the name still references the validated inode. All writes and
    // publication are relative to the initially opened destination handles.
    staging.verify()?;
    let mut read = OpenOptions::new();
    read.read(true).follow(FollowSymlinks::No);
    let staged = staging.directory.open_with(STAGED_FILE, &read)?.into_std();
    let stamp = SourceStamp::from_metadata(staged.metadata()?)?;
    if Handle::from_file(staged)? != identity || stamp != saved.source.stamp {
        return Err(ArchiveError::DestinationChanged);
    }
    saved.source.path.clone_from(&target.path);
    reader.check()?;
    staging.publish()?;
    // The file is published. A late cancel cannot undo the result.
    // Where possible, keep the verified identity through the published name.
    // A Windows handle opened through the staging link can delay its removal.
    if let Ok(file) = target.parent.open_with(&target.leaf, &read)
        && let Ok(published) = Handle::from_file(file.into_std())
        && published == identity
    {
        saved.source.identity = published;
    }
    Ok(WrittenArchive {
        report: EditReport {
            destination: saved.source.path.to_string_lossy().into_owned(),
            entries_removed: removed.len(),
            entries_renamed: renamed_count,
            entries_converted: converted_count,
            entries_retained: usize::from(count),
            bytes_written,
            retained_crc32_verified: true,
        },
        metadata_revision: hex(&saved.source.metadata_revision),
        contents: saved.contents,
        policy,
        disabled: Vec::new(), // The checked output uses the classic ZIP layout.
        session: Arc::new(saved.source),
    })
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

struct StagingZip<'a> {
    directory: Dir,
    identity: Handle,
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
    fn new(target: &'a DestinationParent) -> Result<Self, ArchiveError> {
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
            cleanup: StagingLocation {
                target,
                leaf,
                remove_on_drop: false,
            },
        })
    }

    fn verify(&self) -> Result<(), ArchiveError> {
        self.cleanup
            .target
            .verify_directory(&self.cleanup.leaf, &self.identity)
    }

    fn path(&self) -> PathBuf {
        self.cleanup
            .target
            .parent_path
            .join(&self.cleanup.leaf)
            .join(STAGED_FILE)
    }

    fn publish(&self) -> Result<(), ArchiveError> {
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
}

impl Drop for StagingZip<'_> {
    fn drop(&mut self) {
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
