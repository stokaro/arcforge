//! Publish a classic ZIP copy with staged entry deletions and renames.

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
    FilenamePolicy, NameState, ProviderSource, StreamLimits, WrittenArchive,
};
#[cfg(test)]
use super::super::{EntryId, Renames};
use super::headers::{invalid, u16_at};
use super::stream::{begin_zip_stream, check_streamable};
use super::{
    SourceStamp, SourceState, check_source_identity, hex, open_source_reader, read_zip,
    validate_descriptor, validate_local, verify_source,
};

const STAGED_FILE: &str = "archive.zip";
const UTF8_FLAG: u16 = 1 << 11;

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
        },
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
    let ArchiveEdits { removed, renamed } = edits;
    if !source.can_save_copy() {
        return Err(ArchiveError::Unsupported(
            "Save As currently supports classic ZIP only".into(),
        ));
    }
    if removed.is_empty() && renamed.is_empty() {
        return Err(ArchiveError::Unsupported(
            "make at least one change to the ZIP before saving a copy".into(),
        ));
    }
    if let Some(&id) = removed.last().filter(|&&id| id >= source.footer.count) {
        return Err(ArchiveError::EntryNotFound(id));
    }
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
        let choice = kept.then(|| original_policy.choice_for(index as u64));
        let local = validate_local(&mut reader, record, source.footer.directory_offset, choice)?;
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
            // Moving records is safe for these offset-independent extra fields.
            check_extra_fields(&local.extra)?;
            check_extra_fields(&raw.extra)?;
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
        let written_header = if let Some(new_name) = renamed.get(&(index as u64)) {
            write_renamed_local(&mut writer, &mut local_header, new_name)?
        } else {
            writer.write_all(&local_header)?;
            local_header.len()
        };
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
    let mut policy = original_policy.clone();
    policy.entries.clear();
    for (index, offset) in new_offsets.into_iter().enumerate() {
        reader.check()?;
        let Some(offset) = offset else { continue };
        let raw = &source.records[index].raw;
        let mut header = raw.header;
        header[42..46].copy_from_slice(&offset.to_le_bytes());
        let edited_extra;
        let (name, extra) = if let Some(new_name) = renamed.get(&(index as u64)) {
            renamed_count += 1;
            edited_extra = without_unicode_path(&raw.extra);
            set_utf8_name(&mut header, 8, 28, new_name, &edited_extra);
            if policy.archive.recovery {
                // Honor the new declaration while preserving recovery for unchanged entries.
                policy
                    .entries
                    .insert(u64::from(count), FilenameChoice::default());
            }
            (new_name.as_bytes(), edited_extra.as_slice())
        } else {
            if let Some(choice) = original_policy.entries.get(&(index as u64)) {
                policy.entries.insert(u64::from(count), *choice);
            }
            (raw.name.as_slice(), raw.extra.as_slice())
        };
        for bytes in [&header[..], name, extra, &raw.comment] {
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
        if let Some(expected) = renamed.get(&original)
            && (entry.name.state != NameState::Resolved || entry.name.display != **expected)
        {
            return invalid("written ZIP name differs from the planned rename");
        }
    }
    let verify_limits = StreamLimits {
        operation_timeout: reader.remaining_time(),
        ..limits.clone()
    };
    let mut stream = begin_zip_stream(&saved.source, &policy, &verify_limits, cancel)?;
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

fn write_renamed_local(
    writer: &mut impl Write,
    original: &mut [u8],
    name: &str,
) -> io::Result<usize> {
    let extra_offset = 30 + usize::from(u16_at(original, 26));
    let extra = without_unicode_path(&original[extra_offset..]);
    let header = &mut original[..30];
    set_utf8_name(header, 6, 26, name, &extra);
    writer.write_all(header)?;
    writer.write_all(name.as_bytes())?;
    writer.write_all(&extra)?;
    Ok(header.len() + name.len() + extra.len())
}

fn set_utf8_name(
    header: &mut [u8],
    flags_offset: usize,
    length_offset: usize,
    name: &str,
    extra: &[u8],
) {
    let flags = u16_at(header, flags_offset) | UTF8_FLAG;
    header[flags_offset..flags_offset + 2].copy_from_slice(&flags.to_le_bytes());
    // Name validation bounds the UTF-8 bytes. Filtering only shortens the
    // original extra field, whose length was already stored in a u16.
    header[length_offset..length_offset + 2].copy_from_slice(&(name.len() as u16).to_le_bytes());
    header[length_offset + 2..length_offset + 4]
        .copy_from_slice(&(extra.len() as u16).to_le_bytes());
}

fn without_unicode_path(mut extra: &[u8]) -> Vec<u8> {
    let mut kept = Vec::with_capacity(extra.len());
    while !extra.is_empty() {
        let length = 4 + usize::from(u16_at(extra, 2));
        let (field, remaining) = extra.split_at(length);
        if u16_at(field, 0) != 0x7075 {
            kept.extend_from_slice(field);
        }
        extra = remaining;
    }
    kept
}

fn check_extra_fields(mut fields: &[u8]) -> Result<(), ArchiveError> {
    // Framing was checked while reading the local/central header.
    while !fields.is_empty() {
        let id = u16_at(fields, 0);
        if !matches!(
            id,
            0x000a | 0x5455 | 0x5855 | 0x6375 | 0x7075 | 0x7855 | 0x7875
        ) {
            return Err(ArchiveError::Unsupported(format!(
                "retained entry has unverified ZIP extra field 0x{id:04x}"
            )));
        }
        fields = &fields[4 + usize::from(u16_at(fields, 2))..];
    }
    Ok(())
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
