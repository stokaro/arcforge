//! Publish a ZIP or ZIP64 copy with staged deletions, names and representations.

use std::cell::Cell;
use std::collections::BTreeMap;
#[cfg(test)]
use std::collections::BTreeSet;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::fs::{Dir, OpenOptions};
use jiff::tz::TimeZone;
use same_file::Handle;
use sha2::{Digest, Sha256};

use super::super::clock::local_zone;
use super::super::destination::{DestinationParent, directory_identity};
use super::super::folder::{self, StageHome};
use super::super::free_space::SpaceChecked;
use super::super::source::FileKey;
#[cfg(test)]
use super::super::temporary::crash;
use super::super::temporary::{SaveJournal, journal_session};
use super::super::zip_metadata::policy::REWRITE_POLICY;
use super::super::zip_metadata::{EntryTime, ZipReplacementMetadata, ZipReplacementPermissions};
use super::super::{
    ArchiveEdits, ArchiveError, ArchiveLimits, CancellationToken, EditReport, EntryId, EntryKind,
    FilenameChoice, FilenameEncoding, FilenamePolicy, NameCandidateId, NameState, NewFolders,
    OpenProgressSink, ProviderSource, Publication, ReviewRewrite, RewriteCommentChange,
    RewriteEncryption, RewriteEntryMetadata, RewriteHeaderMetadata, RewriteMetadataPreview,
    RewriteReplacementMetadata, RewriteReviewDecision, StagedInput, StreamLimits, WorkPhase,
    WorkProgressSink, WrittenArchive,
};
#[cfg(test)]
use super::super::{NO_STAGED_FILES, Renames, Utf8Conversions};
use super::added::{self, LocalFields, WrittenData};
use super::file_metadata;
use super::headers::{checked_write_end, classic_u32, invalid, u16_at, u32_at};
use super::io::BudgetReader;
use super::package;
use super::representation::{self, CommentWrite, NameWrite, SerializedRepresentation, UTF8_FLAG};
use super::stream::begin_zip_stream;
use super::{
    ProviderRecord, SourceStamp, SourceState, ZipProvider, check_session_source, entry_edit_error,
    entry_kind, hex, open_source_reader, read_zip, validate_descriptor, validate_local,
    verify_source,
};

mod finish;
mod metadata;
mod protection;

#[cfg(all(test, target_os = "linux"))]
pub(in crate::archive) use finish::WHILE_CLOSED;
pub(in crate::archive) use metadata::{FileReview, ReviewBinding, review_id};
use protection::{Protection, SourceRecord, WrittenEntry, recoded_central};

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
        &OpenProgressSink::default(),
        None,
    )?;
    rewrite_attempt(
        &opened.source,
        SaveRequest {
            policy,
            edits,
            destination,
            publication: Publication::NewFile,
            review: None,
            progress: &WorkProgressSink::default(),
            output_sha256: None,
        },
        limits,
        cancel,
        before_publish,
    )
    .0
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
        &OpenProgressSink::default(),
        None,
    )?;
    rewrite_attempt(
        &opened.source,
        SaveRequest {
            policy: &policy,
            edits: ArchiveEdits {
                removed,
                renamed: &Renames::new(),
                utf8: &Utf8Conversions::new(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &NO_STAGED_FILES,
            },
            destination,
            publication,
            review: None,
            progress: &WorkProgressSink::default(),
            output_sha256: None,
        },
        limits,
        cancel,
        before_publish,
    )
    .0
}

#[cfg(test)]
pub(in crate::archive) fn rewrite_revalidated_for_test(
    source: &Path,
    removed: &BTreeSet<EntryId>,
    destination: &Path,
    limits: &StreamLimits,
    elapsed_before_retry: [std::time::Duration; 2],
    before_publish: impl FnMut(),
) -> Result<WrittenArchive, ArchiveError> {
    let policy = FilenamePolicy::default();
    let cancel = CancellationToken::new();
    let opened = read_zip(
        ProviderSource::open(source)?,
        &policy,
        &ArchiveLimits::default(),
        &cancel,
        &OpenProgressSink::default(),
        None,
    )?;
    let remaining_samples = std::cell::RefCell::new(elapsed_before_retry.into_iter());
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
        Publication::NewFile,
        limits,
        &cancel,
        None,
        &WorkProgressSink::default(),
        None,
        // Model elapsed time before and after the metadata refresh while
        // keeping the first attempt on its real I/O clock.
        || {
            remaining_samples
                .borrow_mut()
                .next()
                .unwrap_or(elapsed_before_retry[1])
        },
        before_publish,
    )
}

#[derive(Clone, Copy)]
struct SaveRequest<'a> {
    policy: &'a FilenamePolicy,
    edits: ArchiveEdits<'a>,
    destination: &'a Path,
    publication: Publication,
    review: Option<&'a ReviewRewrite<'a>>,
    progress: &'a WorkProgressSink,
    output_sha256: Option<&'a Cell<[u8; 32]>>,
}

#[allow(clippy::too_many_arguments)] // Test builds add a hook for the commit boundary.
pub(super) fn rewrite(
    source: &SourceState,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
    progress: &WorkProgressSink,
    output_sha256: Option<&Cell<[u8; 32]>>,
    #[cfg(test)] elapsed: impl Fn() -> std::time::Duration,
    #[cfg(test)] mut before_publish: impl FnMut(),
) -> Result<WrittenArchive, ArchiveError> {
    #[cfg(not(test))]
    let started = Instant::now();
    #[cfg(not(test))]
    let elapsed = || started.elapsed();
    let stage_approved = std::cell::Cell::new(false);
    let request_decision = |metadata: &RewriteMetadataPreview| {
        let decision = review.expect("a review callback was installed")(metadata)?;
        stage_approved.set(decision == RewriteReviewDecision::Approved);
        Ok(decision)
    };
    let request = SaveRequest {
        policy,
        edits,
        destination,
        publication,
        review: review.map(|_| &request_decision as &ReviewRewrite<'_>),
        progress,
        output_sha256,
    };
    let (result, used) = rewrite_attempt(
        source,
        request,
        limits,
        cancel,
        #[cfg(test)]
        &mut before_publish,
    );
    // Cleanup proofs, saved children, and explicit approval bind to the
    // exact source. A metadata-only refresh cannot carry them to a new one.
    if !matches!(result, Err(ArchiveError::SourceChanged))
        || !edits.files.cleanup_proofs.is_empty()
        || edits
            .files
            .replaced
            .values()
            .any(StagedInput::is_saved_child)
        || stage_approved.get()
    {
        return result;
    }

    // A touched or byte-identical file still matches the staged edits.
    // Charge both attempts and the metadata refresh to a shared budget.
    let remaining_time = || limits.operation_timeout.saturating_sub(elapsed());
    // Reading the listing again belongs to the save the user started: only
    // the save's own limits bound it.
    let metadata_limits = ArchiveLimits {
        max_entries: limits.max_entries,
        max_read_bytes: limits.max_read_bytes - used,
        operation_timeout: remaining_time(),
        ..ArchiveLimits::user_started()
    };
    cancel.check()?;
    let changed_or_limit = |error| match error {
        ArchiveError::Cancelled | ArchiveError::LimitExceeded(_) => error,
        _ => ArchiveError::SourceChanged,
    };
    let current = read_zip(
        ProviderSource::open(&source.path).map_err(changed_or_limit)?,
        policy,
        &metadata_limits,
        cancel,
        &OpenProgressSink::default(),
        #[cfg(test)]
        None,
    )
    .map_err(changed_or_limit)?;
    if current.source.metadata_revision != source.metadata_revision {
        return Err(ArchiveError::SourceChanged);
    }
    current.source.set_password(source.session_password());
    let limits = StreamLimits {
        max_read_bytes: metadata_limits.max_read_bytes - current.source.opened_read,
        operation_timeout: remaining_time(),
        ..limits.clone()
    };
    let (result, _) = rewrite_attempt(
        &current.source,
        request,
        &limits,
        cancel,
        #[cfg(test)]
        before_publish,
    );
    let mut written = result?;
    written.report.source_revalidated = true;
    Ok(written)
}

pub(super) fn preview_rewrite(
    source: &SourceState,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    destination: &Path,
    publication: Publication,
    limits: &StreamLimits,
    cancel: &CancellationToken,
) -> Result<RewriteMetadataPreview, ArchiveError> {
    cancel.check()?;
    let mut reader = open_source_reader(
        source,
        &ArchiveLimits {
            max_read_bytes: limits.max_read_bytes,
            operation_timeout: limits.operation_timeout,
            ..ArchiveLimits::user_started()
        },
        cancel,
    )?;
    let quiet = WorkProgressSink::default();
    let request = SaveRequest {
        policy,
        edits,
        destination,
        publication,
        review: None,
        progress: &quiet,
        output_sha256: None,
    };
    let plan = prepare_rewrite(source, request, limits, cancel, &mut reader)?;
    let review = metadata::ReviewedMetadata::capture(source, request, &plan, &reader)?;
    verify_source(&mut reader, source)?;
    Ok(review.report)
}

fn rewrite_attempt(
    source: &SourceState,
    request: SaveRequest<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    #[cfg(test)] before_publish: impl FnOnce(),
) -> (Result<WrittenArchive, ArchiveError>, u64) {
    let read_limits = ArchiveLimits {
        max_read_bytes: limits.max_read_bytes,
        operation_timeout: limits.operation_timeout,
        ..ArchiveLimits::user_started()
    };
    let mut reader = match cancel
        .check()
        .and_then(|()| open_source_reader(source, &read_limits, cancel))
    {
        Ok(reader) => reader,
        Err(error) => return (Err(error), 0),
    };
    let result = rewrite_from_reader(
        source,
        request,
        limits,
        cancel,
        &mut reader,
        #[cfg(test)]
        before_publish,
    );
    (result, reader.bytes_read())
}

type LocalRegion = (u64, [u8; 32], u64, bool);

struct RewritePreparation<'a> {
    footer_comment: &'a [u8],
    directories: Vec<NewDirectory>,
    added_files: Vec<(&'a [u8], &'a StagedInput)>,
    folders_added: usize,
    copies: Vec<(&'a str, usize)>,
    source_revision: String,
    target: DestinationParent,
    existing: Option<ExistingTarget>,
    physical: Vec<usize>,
    regions: Vec<Option<LocalRegion>>,
    protection: Protection,
    /// The entry an EPUB or OpenDocument file starts with.
    leading_mimetype: Option<usize>,
    output_count: u64,
}

impl RewritePreparation<'_> {
    /// What the save encrypts and decrypts anew.
    fn encryption(
        &self,
        source: &SourceState,
        edits: ArchiveEdits<'_>,
    ) -> Option<RewriteEncryption> {
        let files = edits.files;
        let kept = (0..source.records.len()).filter(|&index| {
            let id = index as EntryId;
            !edits.removed.contains(&id) && !files.replaced.contains_key(&id)
        });
        self.protection.report(
            kept.chain(self.copies.iter().map(|&(_, index)| index))
                .map(|index| &source.records[index]),
            files
                .replaced
                .keys()
                .map(|&id| &source.records[id as usize]),
            self.added_files.len(),
        )
    }
}

fn prepare_rewrite<'a>(
    source: &'a SourceState,
    request: SaveRequest<'a>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    reader: &mut BudgetReader,
) -> Result<RewritePreparation<'a>, ArchiveError> {
    let SaveRequest {
        edits,
        destination,
        publication,
        progress,
        ..
    } = request;
    cancel.check()?;
    let ArchiveEdits {
        removed,
        renamed,
        utf8,
        archive_comment,
        new_folders,
        files,
    } = edits;
    if !source.disabled_edits().is_empty() {
        return Err(ArchiveError::Unsupported(if source.apk_signed {
            super::APK_SIGNED.into()
        } else {
            "rewriting a ZIP64 extensible data sector is unsupported".into()
        }));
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
    package::check_edits(source, edits)?;
    let leading_mimetype = package::leading_mimetype(source);
    if files.cleanup_proofs.keys().any(|id| !removed.contains(id)) {
        return Err(ArchiveError::Unsupported(
            "a portable cleanup proof requires its staged removal".into(),
        ));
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
    let zone = local_zone();
    let mut directories = new_directories(new_folders, now, &zone)?;
    let mut added_files = Vec::new();
    for (path, input) in &files.added {
        if input.directory {
            directories.push(NewDirectory::from_disk(path, input)?);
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
            || (path.ends_with('/') != super::is_directory(record)
                && !super::may_be_directory(record))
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
        Some(ExistingTarget::inspect(
            &target,
            source.file_identity()?,
            publication,
        )?)
    };
    verify_source(reader, source)?;

    // Physical order defines the exact extent of each local record. Central
    // directory ordering and IDs are independent of that order.
    let mut physical: Vec<_> = (0..source.records.len()).collect();
    physical.sort_unstable_by_key(|&index| source.records[index].raw.local_offset);
    // The mark of a split ZIP goes. Nothing else is before the first entry.
    let mut expected_start = if source.window.split_mark {
        source.window.first_entry
    } else {
        0
    };
    let mut retained_bytes = 0_u64;
    let mut regions = vec![None; physical.len()];
    // The entries whose own data the output keeps.
    let mut read = Vec::new();
    for (position, &index) in physical.iter().enumerate() {
        reader.check()?;
        progress.step(
            WorkPhase::Checking,
            position as u64,
            physical.len() as u64,
            0,
        );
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
            reader,
            record,
            source.footer.directory_offset,
            Some(raw_verification_choice()),
        )?;
        let (end, needs_central_sizes) = if raw.flags() & 8 == 0 {
            (local.data_end, false)
        } else {
            let descriptor = validate_descriptor(
                reader,
                record,
                local.data_end,
                source.footer.directory_offset,
            )?;
            (descriptor.end, descriptor.needs_central_sizes)
        };
        if kept || copied {
            // A replaced entry's old data is not read again, but its copies
            // stream and verify the original data.
            let replacement = files.replaced.get(&(index as u64)).filter(|_| kept);
            record.check_rewrite_payload(index as u64, replacement.is_some() && !copied)?;
            if replacement.is_none() || copied {
                read.push(index);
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
            record.check_writable_flags(index as u64)?;
            regions[index] = Some((
                local.data_start,
                local.fingerprint,
                end,
                needs_central_sizes,
            ));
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
    let mut output_count = source.footer.count - removed.len() as u64;
    for additional in [directories.len(), added_files.len(), copies.len()] {
        output_count = output_count
            .checked_add(additional as u64)
            .ok_or_else(|| ArchiveError::LimitExceeded("edited ZIP entry count".into()))?;
    }
    if output_count > limits.max_entries {
        return Err(ArchiveError::LimitExceeded("edited ZIP entry count".into()));
    }
    let protection = Protection::new(source, edits);
    read.sort_unstable();
    protection.check(
        source,
        reader,
        &read,
        !added_files.is_empty()
            || files
                .replaced
                .keys()
                .any(|&id| super::encrypted(&source.records[id as usize])),
        limits.decoder_memory,
        cancel,
    )?;
    check_session_source(reader, source)?;
    Ok(RewritePreparation {
        footer_comment,
        directories,
        added_files,
        folders_added,
        copies,
        source_revision,
        target,
        existing,
        physical,
        regions,
        protection,
        leading_mimetype,
        output_count,
    })
}

fn rewrite_from_reader(
    source: &SourceState,
    request: SaveRequest<'_>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    reader: &mut BudgetReader,
    #[cfg(test)] before_publish: impl FnOnce(),
) -> Result<WrittenArchive, ArchiveError> {
    let SaveRequest {
        policy: original_policy,
        edits,
        publication,
        progress,
        ..
    } = request;
    let ArchiveEdits {
        removed,
        renamed,
        utf8,
        archive_comment,
        files,
        ..
    } = edits;
    let prepared = prepare_rewrite(source, request, limits, cancel, reader)?;
    let mut review = request
        .review
        .map(|_| metadata::ReviewedMetadata::capture(source, request, &prepared, reader))
        .transpose()?;
    let encryption = prepared.encryption(source, edits);
    let RewritePreparation {
        footer_comment,
        directories,
        added_files,
        folders_added,
        copies,
        source_revision,
        target,
        existing,
        physical,
        regions,
        protection,
        leading_mimetype,
        output_count,
    } = prepared;

    let mut staging = StagingZip::new(&target)?;
    let file = staging.create_file()?;
    if let Some(existing) = &existing {
        existing.check_owner(&file.try_clone()?.into_std().metadata()?, &target)?;
    }
    // With No Limits nothing else bounds the write: the stage keeps the
    // free-space reserve of its volume, as extraction does.
    let mut writer = BufWriter::new(SpaceChecked::new(file));
    let mut directory_offset = 0_u64;
    let mut new_offsets = vec![None; regions.len()];
    let mut replaced_data = vec![None; regions.len()];
    // The data of entries encrypted or decrypted anew.
    let mut recoded_data = vec![None; regions.len()];
    let mut local_header = Vec::new();
    // Entries written to the stage so far, reported with its length.
    let mut written_entries = 0_u64;
    let mut report_written = |bytes: u64| {
        progress.step(WorkPhase::Writing, written_entries, output_count, bytes);
        written_entries += 1;
    };
    for &index in &physical {
        let Some(region) = regions[index] else {
            continue;
        };
        if removed.contains(&(index as u64)) {
            // Read only for its copies.
            continue;
        }
        report_written(directory_offset);
        let encoded = serialized_entry(
            &source.records[index],
            index as u64,
            &source_revision,
            edits,
        )?;
        if let Some(input) = files.replaced.get(&(index as u64)) {
            let time = input.zip_time();
            let leading = leading_mimetype == Some(index);
            let extra = replacement_extra(&encoded.local_extra, &time, leading)?;
            let fields = LocalFields {
                stored: leading,
                flags: encoded.local_flags & UTF8_FLAG,
                dos_time: time.dos_time,
                dos_date: time.dos_date,
                name: &encoded.local_name,
                extra: &extra,
            };
            let password = protection.replaced(&source.records[index]);
            let (data, written) = added::write_file(
                &mut writer,
                directory_offset,
                &fields,
                input,
                password,
                || reader.check(),
            )?;
            replaced_data[index] = Some((data, time, input.mode));
            new_offsets[index] = Some(directory_offset);
            directory_offset = checked_write_end(directory_offset, written)?;
            continue;
        }
        let WrittenEntry { data, length } = SourceRecord {
            source,
            index,
            region,
        }
        .write(
            reader,
            &mut writer,
            &encoded,
            &mut local_header,
            &protection,
            limits.decoder_memory,
            cancel,
        )?;
        recoded_data[index] = data;
        new_offsets[index] = Some(directory_offset);
        directory_offset = checked_write_end(directory_offset, length)?;
    }
    let mut directory_offsets = Vec::with_capacity(directories.len());
    for directory in &directories {
        report_written(directory_offset);
        if let Some(input) = files.added.get(directory.name.as_str()) {
            added::verify_directory(input)?;
        }
        directory_offsets.push(directory_offset);
        directory_offset =
            checked_write_end(directory_offset, directory.write_local(&mut writer)? as u64)?;
    }
    let mut added_records = Vec::with_capacity(added_files.len());
    for &(name, input) in &added_files {
        report_written(directory_offset);
        let time = input.zip_time();
        let extra = time.extra();
        let fields = LocalFields {
            stored: false,
            flags: UTF8_FLAG,
            dos_time: time.dos_time,
            dos_date: time.dos_date,
            name,
            extra: &extra,
        };
        let offset = directory_offset;
        let (data, written) = added::write_file(
            &mut writer,
            directory_offset,
            &fields,
            input,
            protection.added(),
            || reader.check(),
        )?;
        directory_offset = checked_write_end(directory_offset, written)?;
        added_records.push((offset, data, time));
    }
    let mut copy_records = Vec::with_capacity(copies.len());
    for &(path, index) in &copies {
        reader.check()?;
        report_written(directory_offset);
        let region = regions[index].ok_or(ArchiveError::EntryNotFound(index as u64))?;
        let encoded = serialized_copy(
            &source.records[index],
            index as u64,
            &source_revision,
            edits,
            path,
        )?;
        let WrittenEntry { data, length } = SourceRecord {
            source,
            index,
            region,
        }
        .write(
            reader,
            &mut writer,
            &encoded,
            &mut local_header,
            &protection,
            limits.decoder_memory,
            cancel,
        )?;
        let needs_central_sizes = data.is_none() && region.3;
        copy_records.push((directory_offset, encoded, needs_central_sizes, data));
        directory_offset = checked_write_end(directory_offset, length)?;
    }
    // Every entry is written; the central directory follows.
    progress.step(
        WorkPhase::Writing,
        written_entries,
        output_count,
        directory_offset,
    );
    let mut directory_size = 0_u64;
    let mut count = 0_u64;
    let mut renamed_count = 0;
    let mut converted_count = 0;
    let mut policy = original_policy.clone();
    policy.entries.clear();
    for (index, offset) in new_offsets.iter().copied().enumerate() {
        reader.check()?;
        let Some(offset) = offset else { continue };
        let record = &source.records[index];
        let raw = &record.raw;
        let encoded = serialized_entry(
            &source.records[index],
            index as u64,
            &source_revision,
            edits,
        )?;
        let mut header = raw.header;
        let mut central_extra = encoded.central_extra.clone();
        let mut central_flags = encoded.central_flags;
        let mut sizes = (raw.size, raw.compressed_size);
        let mut needs_central_sizes = regions[index].is_some_and(|(_, _, _, needed)| needed);
        let mut local_version = u16_at(&record.local.header, 4);
        if let Some((data, time, mode)) = replaced_data[index] {
            let leading = leading_mimetype == Some(index);
            central_extra = data.with_aes(replacement_extra(&central_extra, &time, leading)?)?;
            central_flags &= UTF8_FLAG;
            header = replacement_central_header(data, &time, mode, &raw.header, central_flags);
            central_flags = data.flags(central_flags);
            sizes = (data.size, data.compressed);
            needs_central_sizes = false;
            local_version = data.version();
        } else if let Some(data) = recoded_data[index] {
            (header, central_extra) = recoded_central(&raw.header, data, &central_extra)?;
            central_flags = data.flags(central_flags);
            sizes = (data.size, data.compressed);
            needs_central_sizes = false;
            local_version = data.version();
        }
        let renamed_entry = renamed.contains_key(&(index as u64));
        let converted_entry = utf8.contains_key(&(index as u64));
        renamed_count += usize::from(renamed_entry);
        converted_count += usize::from(converted_entry);
        if renamed_entry || converted_entry {
            // New declarations replace any old entry-qualified candidate and
            // override archive-level raw recovery for this output entry only.
            if policy.archive.recovery {
                policy.entries.insert(count, FilenameChoice::default());
            }
        } else {
            if let Some(choice) = original_policy.entries.get(&(index as u64)) {
                policy.entries.insert(count, *choice);
            }
        }
        let written = write_central(
            &mut writer,
            header,
            &CentralFields {
                flags: central_flags,
                sizes,
                offset,
                needs_central_sizes,
                local_version,
                name: &encoded.central_name,
                extra: &central_extra,
                comment: &encoded.comment,
            },
        )?;
        directory_size = checked_write_end(directory_size, written)?;
        count += 1;
    }
    for (directory, offset) in directories.iter().zip(directory_offsets) {
        reader.check()?;
        if policy.archive.recovery {
            policy.entries.insert(count, FilenameChoice::default());
        }
        let written = directory.write_central(&mut writer, offset)?;
        directory_size = checked_write_end(directory_size, written)?;
        count += 1;
    }
    for (&(name, input), &(offset, data, time)) in added_files.iter().zip(&added_records) {
        reader.check()?;
        if policy.archive.recovery {
            policy.entries.insert(count, FilenameChoice::default());
        }
        let written = write_central(
            &mut writer,
            file_central_header(data, &time, input.mode),
            &CentralFields {
                flags: data.flags(UTF8_FLAG),
                sizes: (data.size, data.compressed),
                offset,
                needs_central_sizes: false,
                local_version: data.version(),
                name,
                extra: &data.with_aes(time.extra().to_vec())?,
                comment: &[],
            },
        )?;
        directory_size = checked_write_end(directory_size, written)?;
        count += 1;
    }
    for (&(_, index), (offset, encoded, needs_central_sizes, data)) in
        copies.iter().zip(&copy_records)
    {
        reader.check()?;
        if policy.archive.recovery {
            policy.entries.insert(count, FilenameChoice::default());
        }
        let raw = &source.records[index].raw;
        let mut fields = CentralFields {
            flags: encoded.central_flags,
            sizes: (raw.size, raw.compressed_size),
            offset: *offset,
            needs_central_sizes: *needs_central_sizes,
            local_version: u16_at(&source.records[index].local.header, 4),
            name: &encoded.central_name,
            extra: &encoded.central_extra,
            comment: &encoded.comment,
        };
        let recoded = data
            .map(|data| recoded_central(&raw.header, data, &encoded.central_extra))
            .transpose()?;
        let mut header = raw.header;
        if let Some((data, (recoded, extra))) = data.zip(recoded.as_ref()) {
            header = *recoded;
            fields.flags = data.flags(fields.flags);
            fields.sizes = (data.size, data.compressed);
            fields.local_version = data.version();
            fields.extra = extra;
        }
        let written = write_central(&mut writer, header, &fields)?;
        directory_size = checked_write_end(directory_size, written)?;
        count += 1;
    }
    if count != output_count {
        return invalid("written ZIP entry count differs from the planned count");
    }

    let central_end = checked_write_end(directory_offset, directory_size)?;
    let locator_lookalike = if directory_size >= 20 {
        // A classic EOCD follows this suffix directly. A real ZIP64
        // locator masks the same signature inside retained metadata.
        let mut signature = [0; 4];
        reader.account_archive_reads(signature.len() as u64)?;
        writer.seek(SeekFrom::Start(central_end - 20))?;
        writer.get_mut().get_mut().read_exact(&mut signature)?;
        writer.seek(SeekFrom::Start(central_end))?;
        signature == *b"PK\x06\x07"
    } else {
        false
    };
    let footer = archive_footer(
        directory_offset,
        directory_size,
        count,
        footer_comment,
        locator_lookalike,
    )?;
    if archive_comment.is_some_and(|comment| !comment.is_empty()) {
        // A changed comment or its new length must not hide a second end
        // signature at or after the classic EOCD. The earlier ZIP64 record
        // is part of the structure and is allowed here.
        let classic = &footer[footer.len() - 22 - footer_comment.len()..];
        if super::super::editing::contains_end_signature(&classic[1..]) {
            return Err(ArchiveError::Unsupported(
                "with this length, the comment would form a second ZIP end-record signature; change its length"
                    .into(),
            ));
        }
    }
    writer.write_all(&footer)?;
    let writer = writer
        .into_inner()
        .map_err(|error| ArchiveError::from(error.into_error()))?
        .finish()?;
    // A file stored after a larger compressed attempt can leave bytes past
    // the end record.
    writer.set_len(checked_write_end(
        checked_write_end(directory_offset, directory_size)?,
        footer.len() as u64,
    )?)?;
    let staged_path = staging.path();
    let mut metadata_warnings = carry_file_metadata(
        &writer,
        &staged_path,
        &target,
        existing.as_ref(),
        (source.file_identity()?.as_file(), &source.path),
    )?;
    crate::durable::sync_all(&writer)?;
    let bytes_written = writer.metadata()?.len();
    // Taken after writing, through the handle written: see create_file.
    let identity = Handle::from_file(writer.try_clone()?.into_std())?;
    drop(writer);
    let (identity, reviewed_stage) = staging.close_written(identity, request.review.is_some())?;

    staging.verify()?;
    // From here on the reads are of the staged output, so a change detected
    // by them belongs to the destination, not to the opened source.
    let staged_changed = |error: ArchiveError| match error {
        ArchiveError::SourceChanged => ArchiveError::DestinationChanged,
        error => error,
    };
    // Reading the written listing back is part of the save: only the
    // save's own limits bound it.
    let metadata_limits = ArchiveLimits {
        max_entries: limits.max_entries,
        max_read_bytes: limits.max_read_bytes - reader.bytes_read(),
        operation_timeout: reader.remaining_time(),
        ..ArchiveLimits::user_started()
    };
    progress.step(WorkPhase::CheckingWritten, 0, count, 0);
    let mut saved = read_zip(
        ProviderSource::open(&staging.path())?,
        &policy,
        &metadata_limits,
        cancel,
        &OpenProgressSink::default(),
        #[cfg(test)]
        None,
    )
    .map_err(staged_changed)?;
    if saved.source.identity.as_ref() != Some(&identity)
        || saved.contents.entries.len() as u64 != count
    {
        return Err(ArchiveError::DestinationChanged);
    }
    if saved.source.footer.comment != footer_comment {
        return invalid("written ZIP comment differs from the planned comment");
    }
    let retained =
        saved.contents.entries.len() - directories.len() - added_records.len() - copy_records.len();
    let added_start = retained + directories.len();
    let copies_start = added_start + added_records.len();
    for ((&(path, index), (.., data)), entry) in copies
        .iter()
        .zip(&copy_records)
        .zip(&saved.contents.entries[copies_start..])
    {
        let original = source
            .records
            .get(index)
            .map(|record| &record.raw)
            .ok_or(ArchiveError::EntryNotFound(index as u64))?;
        if entry.name.state != NameState::Resolved
            || entry.name.display != path
            || entry.is_directory != path.ends_with('/')
            || match data {
                Some(data) => !written_matches(entry, data),
                None => {
                    entry.size != original.size
                        || entry.compressed_size != original.compressed_size
                        || entry.crc32 != original.crc32()
                        || entry.compression_method != original.method()
                }
            }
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
            || entry.name.display != directory.name
            || !added::metadata_matches(
                entry,
                &saved.source.records[entry.id as usize],
                directory.time,
                directory.permissions,
            )
        {
            return invalid("written ZIP folder differs from the planned new folder");
        }
    }
    let written = added_files.iter().zip(&added_records);
    for (((name, input), (_, data, time)), entry) in
        written.zip(&saved.contents.entries[added_start..copies_start])
    {
        if entry.is_directory
            || entry.name.state != NameState::Resolved
            || entry.name.display.as_bytes() != *name
            || !written_matches(entry, data)
            || !added::metadata_matches(
                entry,
                &saved.source.records[entry.id as usize],
                *time,
                input.mode,
            )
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
        if let Some(data) = &recoded_data[original as usize]
            && !written_matches(entry, data)
        {
            return invalid("written ZIP entry differs from the planned encryption");
        }
        if let Some((data, time, mode)) = &replaced_data[original as usize] {
            if !written_matches(entry, data) {
                return invalid("written ZIP entry differs from the planned replacement");
            }
            let old = &source.records[original as usize];
            let output = &saved.source.records[entry.id as usize];
            let encoded = serialized_entry(old, original, &source_revision, edits)?;
            let header = replacement_central_header(
                *data,
                time,
                *mode,
                &old.raw.header,
                encoded.central_flags,
            );
            let offset = new_offsets[original as usize].ok_or_else(|| {
                ArchiveError::InvalidArchive("replacement offset is missing".into())
            })?;
            verify_replacement_metadata(
                &output.local,
                &output.raw,
                &encoded,
                header,
                time,
                *data,
                offset,
                leading_mimetype == Some(original as usize),
            )?;
        }
    }
    reader.account_archive_reads(saved.source.opened_read)?;
    let verify_limits = StreamLimits {
        max_read_bytes: limits.max_read_bytes - reader.bytes_read(),
        operation_timeout: reader.remaining_time(),
        ..limits.clone()
    };
    // This policy is private to byte/CRC verification. It never changes the
    // returned document's names and never supplies a filesystem destination.
    let verification_policy = FilenamePolicy {
        entries: (0..count)
            .map(|id| (id, raw_verification_choice()))
            .collect(),
        ..FilenamePolicy::default()
    };
    // The CRC-32 of each entry's plain data in the output's order, which an
    // encrypted entry does not record, and the source's entry it keeps.
    let mut expected: Vec<(Option<u32>, Option<usize>)> = Vec::new();
    let of_source = |index: usize, data: Option<WrittenData>| {
        let record = &source.records[index];
        let recorded = record.records_crc32().then(|| record.raw.crc32());
        (
            data.map_or(recorded, |data| data.crc32.or(recorded)),
            Some(index),
        )
    };
    for index in (0..regions.len()).filter(|&index| new_offsets[index].is_some()) {
        expected.push(match replaced_data[index] {
            Some((data, ..)) => (data.crc32, None),
            None => of_source(index, recoded_data[index]),
        });
    }
    expected.resize(expected.len() + directories.len(), (None, None));
    expected.extend(added_records.iter().map(|(_, data, _)| (data.crc32, None)));
    expected.extend(
        copies
            .iter()
            .zip(&copy_records)
            .map(|(&(_, index), &(.., data))| of_source(index, data)),
    );
    saved.source.set_password(protection.written());
    let mut stream = begin_zip_stream(&saved.source, &verification_policy, &verify_limits, cancel)
        .map_err(staged_changed)?;
    let mut checked_bytes = 0_u64;
    for (position, (entry, &(crc32, kept))) in
        saved.contents.entries.iter().zip(&expected).enumerate()
    {
        progress.step(
            WorkPhase::CheckingWritten,
            position as u64,
            count,
            checked_bytes,
        );
        let mut found = PlainCrc32::default();
        // A kept link must still be a link; its target, which is its data,
        // is read and checked as a file's data is.
        if kept.is_some_and(|index| entry_kind(&source.records[index]) == EntryKind::Symlink)
            && entry.kind != EntryKind::Symlink
        {
            return invalid("a written ZIP link entry is no longer a link");
        }
        stream
            .verify_entry(entry.id, &mut found, &mut |_| {})
            .map_err(|error| match kept {
                Some(index) => source_damage(source, reader, index, limits, cancel, error),
                None => error,
            })
            .map_err(staged_changed)?;
        if crc32.is_some_and(|crc32| crc32 != found.finalize()) {
            return invalid("a written ZIP entry holds other data than the save gave it");
        }
        checked_bytes = checked_bytes.saturating_add(entry.size);
    }
    progress.step(WorkPhase::CheckingWritten, count, count, checked_bytes);
    reader.account_archive_reads(stream.finish().map_err(staged_changed)?.bytes_read)?;

    let output_sha256 = request
        .output_sha256
        .map(|receipt| {
            // The enclosing save needs to recognize the exact bytes that we
            // are about to publish, independently of filesystem timestamps.
            let mut file = identity.as_file().try_clone()?;
            file.seek(SeekFrom::Start(0))?;
            let mut hash = Sha256::new();
            let mut buffer = vec![0_u8; 64 * 1024];
            let mut bytes = 0;
            while bytes < bytes_written {
                reader.check()?;
                let size = (bytes_written - bytes).min(buffer.len() as u64) as usize;
                reader.account_archive_reads(size as u64)?;
                file.read_exact(&mut buffer[..size])?;
                hash.update(&buffer[..size]);
                bytes += size as u64;
                progress.step(
                    WorkPhase::CheckingWritten,
                    count,
                    count,
                    checked_bytes.saturating_add(bytes),
                );
            }
            Ok::<_, ArchiveError>((receipt, hash.finalize().into()))
        })
        .transpose()?;

    let capabilities = ZipProvider::written_capabilities(&saved.source);
    // Checked: a crash from here on, such as while the user reviews the
    // stage, leaves it for recovery.
    staging.mark_verified()?;
    if let Some((accept, review)) = request.review.zip(review.as_mut()) {
        reader.check()?;
        staging.verify_file(&identity, &saved.source.stamp.get())?;
        verify_reviewed_stage(&identity, &staged_path, reviewed_stage.as_ref())?;
        review.report.file_metadata.stage_verified = true;
        review
            .report
            .file_metadata
            .stage_warnings
            .clone_from(&metadata_warnings);
        accept(&review.report)?;
    }
    #[cfg(test)]
    before_publish();
    verify_source(reader, source)?;
    if !files.cleanup_proofs.is_empty() {
        let proof_limits = StreamLimits {
            max_read_bytes: limits.max_read_bytes - reader.bytes_read(),
            operation_timeout: reader.remaining_time(),
            ..limits.clone()
        };
        let mut original = begin_zip_stream(source, original_policy, &proof_limits, cancel)?;
        for (&id, expected) in &files.cleanup_proofs {
            let mut hash = Sha256::new();
            let verified = original
                .verify_entry(id, &mut hash, &mut |_| {})
                .map_err(|error| match error {
                    ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_) => {
                        ArchiveError::SourceChanged
                    }
                    error => error,
                })?;
            let actual: [u8; 32] = hash.finalize().into();
            if !verified.crc32_verified || &actual != expected {
                return Err(ArchiveError::SourceChanged);
            }
        }
        reader.account_archive_reads(original.finish()?.bytes_read)?;
    }
    // Verify the name still references the validated inode. All writes and
    // publication are relative to the initially opened destination handles.
    staging.verify_file(&identity, &saved.source.stamp.get())?;
    if let Some(review) = review {
        review.verify(source, &target, existing.as_ref())?;
        verify_reviewed_stage(&identity, &staged_path, reviewed_stage.as_ref())?;
    } else if let Some(existing) = &existing {
        existing.verify_unchanged(&target)?;
    }
    reader.check()?;
    if existing.is_some() {
        metadata_warnings.extend(staging.replace(&identity)?);
    } else {
        staging.publish(&identity)?;
    }
    if let Some((receipt, sha256)) = output_sha256 {
        receipt.set(sha256);
    }
    metadata_warnings.extend(staging.finish_publication(&mut saved.source, identity));
    Ok(WrittenArchive {
        report: EditReport {
            destination: saved.source.path.to_string_lossy().into_owned(),
            metadata_policy: Some(REWRITE_POLICY),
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
            entries_retained: retained - files.replaced.len(),
            encryption,
            bytes_written,
            retained_crc32_verified: true,
            retained_copied: 0,
            retained_unverified: 0,
            source_revalidated: false,
            post_commit_warnings: metadata_warnings,
        },
        metadata_revision: hex(&saved.source.metadata_revision),
        contents: saved.contents,
        policy,
        capabilities,
        session: Arc::new(saved.source),
    })
}

/// The CRC-32 of what an entry reads back as.
#[derive(Default)]
pub(super) struct PlainCrc32(crc32fast::Hasher);

impl PlainCrc32 {
    pub(super) fn finalize(self) -> u32 {
        self.0.finalize()
    }
}

impl Write for PlainCrc32 {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Why a kept entry does not read back from the stage: in most cases its
/// data in the source is damaged, or has another password, which reading it
/// there says in the source's terms. `error` is the answer when the source
/// is fine.
fn source_damage(
    source: &SourceState,
    reader: &mut BudgetReader,
    index: usize,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    error: ArchiveError,
) -> ArchiveError {
    if !matches!(
        error,
        ArchiveError::InvalidArchive(_) | ArchiveError::WrongPassword { .. }
    ) {
        return error;
    }
    let (record, id) = (&source.records[index], index as EntryId);
    match source.read_entry(
        reader,
        record,
        id,
        limits.decoder_memory,
        cancel,
        &mut |_| cancel.check(),
    ) {
        Ok(_) => error,
        Err(error) => entry_edit_error(id, error),
    }
}

/// Give the stage the file metadata the published archive keeps: the
/// replaced file's group, permission bits, extended attributes and download
/// mark, or for a new file the source's download mark. Returns what could not
/// be kept.
pub(in crate::archive) fn carry_file_metadata(
    staged: &cap_std::fs::File,
    staged_path: &Path,
    target: &DestinationParent,
    existing: Option<&ExistingTarget>,
    (source, source_path): (&std::fs::File, &Path),
) -> Result<Vec<String>, ArchiveError> {
    let mut warnings = match existing {
        Some(existing) => existing.preserve_metadata(staged, staged_path, target)?,
        None => Vec::new(),
    };
    // Content written from a downloaded archive keeps its mark, whether it
    // goes to a new name or over another file. The source's mark replaces
    // the other file's one; without a source mark the other file's stays.
    if existing.is_none_or(|existing| !existing.is_source) {
        let staged = staged.try_clone()?.into_std();
        let kept = file_metadata::copy_download_mark(source, source_path, &staged, staged_path)
            .map_err(|error| ArchiveError::Io(error.to_string()))?;
        if !kept && !warnings.iter().any(|w| w == file_metadata::MARK_NOT_KEPT) {
            warnings.push(file_metadata::MARK_NOT_KEPT.into());
        }
    }
    Ok(warnings)
}

pub(in crate::archive) fn verify_reviewed_stage(
    identity: &Handle,
    path: &Path,
    expected: Option<&file_metadata::RewriteFileStamp>,
) -> Result<(), ArchiveError> {
    if Some(&file_metadata::RewriteFileStamp::read(
        identity.as_file(),
        path,
    )?) != expected
    {
        return Err(ArchiveError::DestinationChanged);
    }
    Ok(())
}

/// `fields` followed by the extended timestamp of `time`.
fn with_time(mut fields: Vec<u8>, time: &EntryTime) -> Result<Vec<u8>, ArchiveError> {
    fields.extend_from_slice(&time.extra());
    if fields.len() > usize::from(u16::MAX) {
        return Err(ArchiveError::LimitExceeded("ZIP extra-field bytes".into()));
    }
    Ok(fields)
}

/// The extra fields of a replaced entry: what it keeps, and the new time.
/// The `mimetype` an EPUB or OpenDocument file starts with has none.
fn replacement_extra(
    fields: &[u8],
    time: &EntryTime,
    leading_mimetype: bool,
) -> Result<Vec<u8>, ArchiveError> {
    if leading_mimetype {
        return Ok(Vec::new());
    }
    with_time(representation::replaced_extra(fields)?, time)
}

/// External attributes for an entry written from disk or created: the Unix
/// type and permission bits in the high half, as zip writes them on Unix,
/// and the MS-DOS directory and read-only attributes in the low half.
/// The external attributes of a symbolic link made on Unix, as Info-ZIP
/// writes them: the link's type and mode in the high half, no DOS bits.
pub(super) fn link_external_attributes(permissions: u32) -> u32 {
    (0o120_000 | (permissions & 0o7777)) << 16
}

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
    header[6..8].copy_from_slice(&data.version().to_le_bytes());
    header[10..12].copy_from_slice(&data.header_method().to_le_bytes());
    header[12..14].copy_from_slice(&time.dos_time.to_le_bytes());
    header[14..16].copy_from_slice(&time.dos_date.to_le_bytes());
    header[16..20].copy_from_slice(&data.header_crc32().to_le_bytes());
    header[38..42].copy_from_slice(&external_attributes(permissions, false).to_le_bytes());
    header
}

/// Readers choose the code page of a name without the UTF-8 flag by the
/// system that made the entry, so a replaced entry with such a name keeps
/// the original "made by" field. Outside Unix hosts the mode bits mean
/// nothing to readers: the original attributes stay, and only the read-only
/// attribute follows the disk file.
fn replacement_central_header(
    data: WrittenData,
    time: &EntryTime,
    mode: u32,
    original: &[u8; 46],
    flags: u16,
) -> [u8; 46] {
    let mut header = file_central_header(data, time, mode);
    if flags & UTF8_FLAG == 0 {
        header[4..6].copy_from_slice(&original[4..6]);
    }
    if let ZipReplacementPermissions::ReadOnlyFlag { read_only } =
        replacement_permissions(original, flags, mode)
    {
        let attributes =
            u32::from_le_bytes([original[38], original[39], original[40], original[41]]);
        header[38..42].copy_from_slice(&((attributes & !1) | u32::from(read_only)).to_le_bytes());
    }
    header
}

fn replacement_permissions(
    original: &[u8; 46],
    flags: u16,
    mode: u32,
) -> ZipReplacementPermissions {
    const UNIX: u8 = 3;
    const DARWIN: u8 = 19;
    if flags & UTF8_FLAG != 0 || matches!(original[5], UNIX | DARWIN) {
        ZipReplacementPermissions::UnixMode {
            mode: mode & 0o7777,
        }
    } else {
        ZipReplacementPermissions::ReadOnlyFlag {
            read_only: mode & 0o200 == 0,
        }
    }
}

pub(super) fn replacement_metadata(
    record: &ProviderRecord,
    id: u64,
    revision: &str,
    edits: ArchiveEdits<'_>,
    mode: u32,
) -> Result<ZipReplacementMetadata, ArchiveError> {
    record.check_rewrite_payload(id, true)?;
    let encoded = serialized_entry(record, id, revision, edits)?;
    record.check_writable_flags(id)?;
    Ok(ZipReplacementMetadata {
        permissions: replacement_permissions(&record.raw.header, encoded.central_flags, mode),
        discarded_local_extra_fields: representation::discarded_replacement_fields(
            &encoded.local_extra,
        )?,
        discarded_central_extra_fields: representation::discarded_replacement_fields(
            &encoded.central_extra,
        )?,
    })
}

/// Compare both headers with the replacement, including the exact ZIP64
/// fields generated for the planned offset and written payload sizes.
#[expect(
    clippy::too_many_arguments,
    reason = "the two headers, their plan and where the save put them"
)]
fn verify_replacement_metadata(
    local: &super::headers::LocalRecord,
    central: &super::headers::CentralRecord,
    encoded: &SerializedRepresentation,
    mut expected_central: [u8; 46],
    time: &EntryTime,
    data: WrittenData,
    offset: u64,
    leading_mimetype: bool,
) -> Result<(), ArchiveError> {
    let (wide, wide_len) = encode_central_sizes(
        &mut expected_central,
        (data.size, data.compressed),
        offset,
        false,
    );
    let expected_local_extra = replacement_extra(&encoded.local_extra, time, leading_mimetype)?;
    let expected_central_extra = data.with_aes(replacement_extra(
        &encoded.central_extra,
        time,
        leading_mimetype,
    )?)?;
    if local.name != encoded.local_name
        || central.name != encoded.central_name
        || central.comment != encoded.comment
        || local.flags() != data.flags(encoded.local_flags & UTF8_FLAG)
        || central.flags() != data.flags(encoded.central_flags & UTF8_FLAG)
        || local.header[10..14] != expected_central[12..16]
        || central.header[12..16] != expected_central[12..16]
        || central.header[4..6] != expected_central[4..6]
        || central.header[38..42] != expected_central[38..42]
        || local.header[18..26] != data.local_sizes()
        || central.header[20..28] != expected_central[20..28]
        || central.header[42..46] != expected_central[42..46]
        || local.extra != data.local_extra(&expected_local_extra)?
        || central.extra
            != representation::zip64_fields(&expected_central_extra, &wide[..wide_len])?
    {
        return invalid("written ZIP header metadata differs from the planned replacement");
    }
    Ok(())
}

/// Whether a re-read entry holds the data that was written.
fn written_matches(entry: &super::super::ArchiveEntry, data: &WrittenData) -> bool {
    entry.size == data.size
        && entry.compressed_size == data.compressed
        && entry.crc32 == data.header_crc32()
        && entry.compression_method == data.header_method()
        && entry.encrypted == data.encrypted
}

/// An explicit directory record: a staged new folder, or a folder from disk.
/// Stored, empty, with a UTF-8 name and Unix directory mode.
struct NewDirectory {
    name: String,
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
    let time = EntryTime::from_modified(Some(now), zone);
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
            name: folder.to_owned(),
            time,
            permissions,
        })
    }

    /// A folder added from disk keeps its modification time and permissions.
    fn from_disk(folder: &str, input: &StagedInput) -> Result<Self, ArchiveError> {
        Self::new(folder, input.zip_time(), input.mode)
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
        writer.write_all(self.name.as_bytes())?;
        writer.write_all(&extra)?;
        Ok(header.len() + self.name.len() + extra.len())
    }

    fn write_central(&self, writer: &mut impl Write, offset: u64) -> Result<u64, ArchiveError> {
        let mut header = [0_u8; 46];
        header[..4].copy_from_slice(b"PK\x01\x02");
        // Made by Unix, ZIP 3.0, so readers apply the mode bits.
        header[4..6].copy_from_slice(&0x031e_u16.to_le_bytes());
        header[6..8].copy_from_slice(&20_u16.to_le_bytes());
        header[12..14].copy_from_slice(&self.time.dos_time.to_le_bytes());
        header[14..16].copy_from_slice(&self.time.dos_date.to_le_bytes());
        header[38..42].copy_from_slice(&external_attributes(self.permissions, true).to_le_bytes());
        write_central(
            writer,
            header,
            &CentralFields {
                flags: UTF8_FLAG,
                sizes: (0, 0),
                offset,
                needs_central_sizes: false,
                local_version: 20,
                name: self.name.as_bytes(),
                extra: &self.time.extra(),
                comment: &[],
            },
        )
    }
}

/// Verify payloads by source ordinal while preserving unresolved name metadata.
fn raw_verification_choice() -> FilenameChoice {
    FilenameChoice {
        representation: Some(NameCandidateId::CentralRaw(FilenameEncoding::Cp437)),
        ..FilenameChoice::default()
    }
}

/// Preview the same output representations that the writer checks before
/// allocating a stage. Structural ranges and CRCs are still checked at Save.
pub(super) fn check_conversion_output(
    source: &SourceState,
    edits: ArchiveEdits<'_>,
    deadline: Option<Instant>,
    cancel: &CancellationToken,
) -> Result<(), ArchiveError> {
    let check = || {
        cancel.check()?;
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Err(ArchiveError::LimitExceeded(
                "UTF-8 conversion preflight time".into(),
            ));
        }
        Ok(())
    };
    let revision = hex(&source.metadata_revision);
    for (index, record) in source.records.iter().enumerate() {
        check()?;
        let id = index as EntryId;
        if edits.removed.contains(&id) {
            continue;
        }
        record.check_rewrite_payload(id, edits.files.replaced.contains_key(&id))?;
        serialized_entry(record, id, &revision, edits)?;
        record.check_writable_flags(id)?;
    }
    for (name, &id) in &edits.files.copied {
        check()?;
        let record = source.record(id)?;
        record.check_rewrite_payload(id, false)?;
        serialized_copy(record, id, &revision, edits, name)?;
        record.check_writable_flags(id)?;
    }
    check()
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

struct CentralFields<'a> {
    flags: u16,
    /// Uncompressed size, compressed size.
    sizes: (u64, u64),
    offset: u64,
    needs_central_sizes: bool,
    local_version: u16,
    name: &'a [u8],
    extra: &'a [u8],
    comment: &'a [u8],
}

fn write_central(
    writer: &mut impl Write,
    mut header: [u8; 46],
    fields: &CentralFields<'_>,
) -> Result<u64, ArchiveError> {
    let had_zip64_fields = [20, 24, 42]
        .iter()
        .any(|&index| u32_at(&header, index) == u32::MAX)
        || u16_at(&header, 34) == u16::MAX;
    let (wide, length) = encode_central_sizes(
        &mut header,
        fields.sizes,
        fields.offset,
        fields.needs_central_sizes,
    );
    // All output records belong to this single disk.
    header[34..36].fill(0);
    if length != 0 {
        let needed = u16_at(&header, 6).max(45);
        header[6..8].copy_from_slice(&needed.to_le_bytes());
    } else if had_zip64_fields && u16_at(&header, 6) == 45 && fields.local_version < 45 {
        header[6..8].copy_from_slice(&fields.local_version.max(20).to_le_bytes());
    }
    let extra = representation::zip64_fields(fields.extra, &wide[..length])?;
    set_name_fields(&mut header, 8, 28, fields.flags, fields.name, &extra);
    header[32..34].copy_from_slice(&(fields.comment.len() as u16).to_le_bytes());
    for bytes in [&header[..], fields.name, &extra, fields.comment] {
        writer.write_all(bytes)?;
    }
    Ok((header.len() + fields.name.len() + extra.len() + fields.comment.len()) as u64)
}

fn encode_central_sizes(
    header: &mut [u8; 46],
    sizes: (u64, u64),
    offset: u64,
    needs_central_sizes: bool,
) -> ([u8; 24], usize) {
    let mut wide = [0_u8; 24];
    let mut length = 0;
    // The ZIP64 field contains values only for sentinel fields and in the
    // specification's order, which differs from their central header order.
    for (index, value) in [(24, sizes.0), (20, sizes.1), (42, offset)] {
        let classic = if index != 42 && needs_central_sizes {
            u32::MAX
        } else {
            classic_u32(value)
        };
        header[index..index + 4].copy_from_slice(&classic.to_le_bytes());
        if classic == u32::MAX {
            wide[length..length + 8].copy_from_slice(&value.to_le_bytes());
            length += 8;
        }
    }
    (wide, length)
}

pub(super) fn archive_footer(
    offset: u64,
    size: u64,
    count: u64,
    comment: &[u8],
    locator_lookalike: bool,
) -> Result<Vec<u8>, ArchiveError> {
    let classic_count = u16::try_from(count).unwrap_or(u16::MAX);
    let central_end = checked_write_end(offset, size)?;
    let classic_end = checked_write_end(central_end, 22 + comment.len() as u64)?;
    let zip64 =
        locator_lookalike || classic_count == u16::MAX || classic_u32(classic_end) == u32::MAX;
    let mut bytes = Vec::with_capacity(if zip64 { 98 } else { 22 } + comment.len());
    if zip64 {
        checked_write_end(classic_end, 76)?;
        let mut end = [0_u8; 56];
        end[..4].copy_from_slice(b"PK\x06\x06");
        end[4..12].copy_from_slice(&44_u64.to_le_bytes());
        end[12..14].copy_from_slice(&0x032d_u16.to_le_bytes());
        end[14..16].copy_from_slice(&45_u16.to_le_bytes());
        end[24..32].copy_from_slice(&count.to_le_bytes());
        end[32..40].copy_from_slice(&count.to_le_bytes());
        end[40..48].copy_from_slice(&size.to_le_bytes());
        end[48..56].copy_from_slice(&offset.to_le_bytes());
        bytes.extend_from_slice(&end);
        let mut locator = [0_u8; 20];
        locator[..4].copy_from_slice(b"PK\x06\x07");
        locator[8..16].copy_from_slice(&central_end.to_le_bytes());
        locator[16..20].copy_from_slice(&1_u32.to_le_bytes());
        bytes.extend_from_slice(&locator);
    }
    let mut footer = [0; 22];
    footer[..4].copy_from_slice(b"PK\x05\x06");
    footer[8..10].copy_from_slice(&classic_count.to_le_bytes());
    footer[10..12].copy_from_slice(&classic_count.to_le_bytes());
    footer[12..16].copy_from_slice(&classic_u32(size).to_le_bytes());
    footer[16..20].copy_from_slice(&classic_u32(offset).to_le_bytes());
    footer[20..22].copy_from_slice(&(comment.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&footer);
    bytes.extend_from_slice(comment);
    Ok(bytes)
}

#[cfg(test)]
mod field_tests {
    use super::*;
    use crate::archive::provider::headers::{u32_at, u64_at};

    #[test]
    fn central_zip64_fields_contain_only_sentinels_in_size_size_offset_order() {
        let limit = u64::from(u32::MAX);
        let mut bytes = Vec::new();
        let mut header = [0; 46];
        header[6..8].copy_from_slice(&20_u16.to_le_bytes());
        let comment = b"legacy \x82";
        let other = b"UT\x05\x00\x01\x40\x32\x65\x00";
        write_central(
            &mut bytes,
            header,
            &CentralFields {
                flags: 2,
                sizes: (limit + 1, limit - 1),
                offset: limit,
                needs_central_sizes: false,
                local_version: 20,
                name: b"a",
                extra: other,
                comment,
            },
        )
        .unwrap();
        assert_eq!(u16_at(&bytes, 6), 45);
        assert_eq!(u32_at(&bytes, 20), u32::MAX - 1);
        assert_eq!(u32_at(&bytes, 24), u32::MAX);
        assert_eq!(u32_at(&bytes, 42), u32::MAX);
        let zip64 = 47 + other.len();
        assert_eq!(&bytes[47..zip64], other);
        assert_eq!(u16_at(&bytes, zip64), 1);
        assert_eq!(u16_at(&bytes, zip64 + 2), 16);
        assert_eq!(u64_at(&bytes, zip64 + 4), limit + 1);
        assert_eq!(u64_at(&bytes, zip64 + 12), limit);
        assert_eq!(&bytes[zip64 + 20..], comment);
    }

    #[test]
    fn replacement_verification_checks_the_exact_zip64_sizes_and_offset() {
        let time = EntryTime::from_modified(None, &TimeZone::UTC);
        let data = WrittenData {
            method: 0,
            crc32: Some(0),
            compressed: 0,
            size: 0,
            encrypted: false,
            wide: false,
        };
        let header = file_central_header(data, &time, 0o644);
        let name = b"file.txt".to_vec();
        let encoded = SerializedRepresentation {
            local_name: name.clone(),
            central_name: name.clone(),
            local_flags: 0,
            central_flags: 0,
            local_extra: Vec::new(),
            central_extra: Vec::new(),
            comment: Vec::new(),
        };
        let mut local = super::super::headers::LocalRecord {
            header: [0; 30],
            name: name.clone(),
            extra: Vec::new(),
            data_start: 0,
            data_end: 0,
            fingerprint: [0; 32],
        };
        let mut central = super::super::headers::CentralRecord {
            header,
            name,
            extra: Vec::new(),
            comment: Vec::new(),
            next_offset: 0,
            compressed_size: 0,
            size: 0,
            local_offset: 0,
        };
        let result = |local: &_, central: &_| {
            verify_replacement_metadata(local, central, &encoded, header, &time, data, 0, false)
        };
        assert!(result(&local, &central).is_ok());
        let surplus = b"\x01\x00\x08\x00\x01\x00\x00\x00\x00\x00\x00\x00";
        local.extra.extend_from_slice(surplus);
        assert!(
            result(&local, &central).is_err(),
            "surplus local ZIP64 field"
        );
        local.extra.clear();
        central.extra.extend_from_slice(surplus);
        assert!(
            result(&local, &central).is_err(),
            "surplus central ZIP64 field"
        );

        // Model the headers of a compressed file beyond the classic ZIP
        // size limit, placed beyond the classic offset limit.
        let size = (1_u64 << 32) + 5;
        let compressed = 32_u64;
        let offset = (1_u64 << 32) + 128;
        let data = WrittenData {
            method: added::DEFLATED,
            crc32: Some(0),
            compressed,
            size,
            encrypted: false,
            wide: true,
        };
        let header = file_central_header(data, &time, 0o644);
        local.header[18..26].fill(0xff);
        local.extra = b"\x01\x00\x10\x00".to_vec();
        local.extra.extend_from_slice(&size.to_le_bytes());
        local.extra.extend_from_slice(&compressed.to_le_bytes());
        central.header[20..24].copy_from_slice(&32_u32.to_le_bytes());
        central.header[24..28].fill(0xff);
        central.header[42..46].fill(0xff);
        central.extra = b"\x01\x00\x10\x00".to_vec();
        central.extra.extend_from_slice(&size.to_le_bytes());
        central.extra.extend_from_slice(&offset.to_le_bytes());
        let verify = |local: &_, central: &_| {
            verify_replacement_metadata(
                local, central, &encoded, header, &time, data, offset, false,
            )
        };
        assert!(verify(&local, &central).is_ok());
        local.extra[12] ^= 1;
        assert!(verify(&local, &central).is_err(), "wrong compressed size");
        local.extra[12] ^= 1;
        central.extra[12] ^= 1;
        assert!(verify(&local, &central).is_err(), "wrong offset");
    }

    #[test]
    fn footer_uses_checked_directory_offsets_and_reserved_count_sentinels() {
        let limit = u64::from(u32::MAX);
        let classic = archive_footer(limit - 69, 46, 65_534, b"", false).unwrap();
        assert_eq!(classic.len(), 22);
        assert_eq!(u16_at(&classic, 10), 65_534);
        let large_offset = archive_footer(limit, 46, 1, b"archive comment", false).unwrap();
        assert_eq!(u64_at(&large_offset, 48), limit);
        assert_eq!(u64_at(&large_offset, 64), limit + 46);
        assert_eq!(u32_at(&large_offset, 92), u32::MAX);
        let large_count = archive_footer(0, 46 * 65_535, 65_535, b"", false).unwrap();
        assert_eq!(u64_at(&large_count, 32), 65_535);
        assert_eq!(u16_at(&large_count, 86), u16::MAX);
        assert!(matches!(
            archive_footer(u64::MAX, 46, 1, b"", false),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
}

mod publish;
#[cfg(not(windows))]
pub(in crate::archive) use publish::move_new;
pub(in crate::archive) use publish::{Published, names, place_new};

/// Files moved out of a stage that one publication of several holds open
/// until it can no longer be undone, as many as a volume set holds open
/// for reading.
const MAX_HELD_PUBLICATIONS: usize = super::super::source::MAX_OPEN_PARTS;
#[cfg(test)]
pub(in crate::archive) use publish::{
    BEFORE_PLACE, INTRUDE_AFTER_LINK, INTRUDE_BEFORE_RENAME, Placement, test_file_system,
};

pub(in crate::archive) struct StagingZip<'a> {
    directory: Dir,
    identity: Handle,
    // A verified output whose publication failed stays for recovery.
    retained: std::sync::atomic::AtomicBool,
    // The other files staged beside STAGED_FILE, such as the volumes of a
    // new RAR volume set; dropping the stage removes them.
    named: std::sync::Mutex<Vec<PathBuf>>,
    // Staged files hard-linked under their published names, with those
    // names. The stage's name of one is removed only while its published
    // name still names it; otherwise it is the only name the file has.
    linked: std::sync::Mutex<Vec<(PathBuf, PathBuf)>>,
    // Fields drop in declaration order. Windows denies directory removal
    // until both capability handles to this directory have closed.
    cleanup: StagingLocation<'a>,
    // The record of this save in the process's temporary session, which a
    // later scan reads if the process ends before the stage is gone. It
    // drops last, once the stage folder is removed.
    journal: std::sync::Mutex<Option<SaveJournal>>,
}

struct StagingLocation<'a> {
    target: &'a DestinationParent,
    home: StageHome,
    leaf: PathBuf,
    remove_on_drop: bool,
}

impl StagingLocation<'_> {
    /// The stage's path.
    fn path(&self) -> PathBuf {
        self.home.folder(self.target).1.join(&self.leaf)
    }
}

impl<'a> StagingZip<'a> {
    pub(in crate::archive) fn new(target: &'a DestinationParent) -> Result<Self, ArchiveError> {
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random)
            .map_err(|error| ArchiveError::Io(format!("temporary ZIP name: {error}")))?;
        let leaf = PathBuf::from(format!(".arcforge-save-{}", hex(&random)));
        target.verify_parent()?;
        let cleanup = StagingLocation {
            target,
            home: StageHome::create(target, &leaf)?,
            leaf,
            remove_on_drop: false,
        };
        let directory = cleanup
            .home
            .folder(target)
            .0
            .open_dir_nofollow(&cleanup.leaf)?;
        let identity = directory_identity(&directory)?;
        // Without a session the save goes on unrecorded: no scan then ever
        // touches its stage.
        let journal = journal_session().and_then(|session| {
            session
                .journal_save_in(&target.path, &cleanup.path(), &directory)
                .ok()
        });
        Ok(Self {
            directory,
            identity,
            retained: std::sync::atomic::AtomicBool::new(false),
            named: std::sync::Mutex::default(),
            linked: std::sync::Mutex::default(),
            cleanup,
            journal: std::sync::Mutex::new(journal),
        })
    }

    /// Record that the stage file has been read back and checked, so that
    /// a scan after a crash offers it rather than taking it for partial
    /// output. Publication does this too; a save that waits for the user's
    /// review before publishing calls it first.
    pub(in crate::archive) fn mark_verified(&self) -> Result<(), ArchiveError> {
        let leaf = Path::new(&self.cleanup.target.leaf);
        self.record_verified(&[(Path::new(STAGED_FILE), leaf)])
    }

    fn record_verified(&self, files: &[(&Path, &Path)]) -> Result<(), ArchiveError> {
        #[cfg(test)]
        crash::point(crash::Step::Written)?;
        let mut journal = self.journal_slot();
        if let Some(record) = journal.as_mut()
            && record.verified_in(&self.directory, files).is_err()
        {
            // A scan would take a stage still recorded as being written for
            // partial output. Without a record no scan touches it.
            *journal = None;
        }
        drop(journal);
        #[cfg(test)]
        crash::point(crash::Step::Verified)?;
        Ok(())
    }

    fn journal_slot(&self) -> std::sync::MutexGuard<'_, Option<SaveJournal>> {
        self.journal
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Keep the stage, and its record, for recovery.
    fn keep_stage(&self) {
        self.retained
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(journal) = self.journal_slot().as_mut() {
            let _ = journal.retain();
        }
    }

    fn linked_files(&self) -> std::sync::MutexGuard<'_, Vec<(PathBuf, PathBuf)>> {
        self.linked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether the staged file `name` was linked under a published name
    /// that no longer names it, so the stage's name is the only one left.
    fn only_name(&self, name: &Path) -> bool {
        let linked = self.linked_files();
        let Some((_, leaf)) = linked.iter().find(|(staged, _)| staged == name) else {
            return false;
        };
        match open_regular_nofollow(&self.directory, name) {
            Ok(held) => !publish::names(&self.cleanup.target.parent, leaf, &held),
            Err(error) => error.kind() != io::ErrorKind::NotFound,
        }
    }

    /// Create the stage's file. Take its identity once it is written, from
    /// the handle written through: FAT on macOS numbers an empty file
    /// provisionally and gives it its own number with its first data.
    pub(in crate::archive) fn create_file(&self) -> Result<cap_std::fs::File, ArchiveError> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        Ok(self.directory.open_with(STAGED_FILE, &options)?)
    }

    pub(in crate::archive) fn open_file(&self) -> Result<std::fs::File, ArchiveError> {
        self.verify()?;
        Ok(self.open_written(Path::new(STAGED_FILE))?)
    }

    /// Open a staged file to read it, with the times that its volume gave it
    /// when the handle that wrote it was closed.
    fn open_written(&self, name: &Path) -> io::Result<std::fs::File> {
        let file = open_regular_nofollow(&self.directory, name)?;
        #[cfg(target_os = "linux")]
        super::super::network_times::refresh(&file);
        Ok(file)
    }

    pub(in crate::archive) fn mark_export_file(
        &self,
        file: &cap_std::fs::File,
        mark: &super::DownloadMark,
    ) -> Result<(), ArchiveError> {
        mark.set_on_export_stage(file, &self.directory, STAGED_FILE)?;
        Ok(())
    }

    /// Create another private file in the stage, for an output of several
    /// files such as a volume set. `name` is a plain file name. As with
    /// [`Self::create_file`], take its identity once it is written.
    pub(in crate::archive) fn create_named(
        &self,
        name: &Path,
    ) -> Result<std::fs::File, ArchiveError> {
        plain_staged_name(name)?;
        self.verify()?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use cap_std::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = self.directory.open_with(name, &options)?.into_std();
        self.named_files().push(name.to_owned());
        Ok(file)
    }

    pub(in crate::archive) fn open_named(
        &self,
        name: &Path,
    ) -> Result<std::fs::File, ArchiveError> {
        plain_staged_name(name)?;
        self.verify()?;
        Ok(self.open_written(name)?)
    }

    /// Open a staged file to flush it: Windows flushes a file only through
    /// a handle that can write to it.
    pub(in crate::archive) fn open_named_to_sync(
        &self,
        name: &Path,
    ) -> Result<std::fs::File, ArchiveError> {
        plain_staged_name(name)?;
        self.verify()?;
        Ok(open_regular_nofollow_with_write(
            &self.directory,
            name,
            cfg!(windows),
        )?)
    }

    /// Open a staged file to write to it, such as to shorten it.
    pub(in crate::archive) fn open_named_to_write(
        &self,
        name: &Path,
    ) -> Result<std::fs::File, ArchiveError> {
        plain_staged_name(name)?;
        self.verify()?;
        Ok(open_regular_nofollow_with_write(
            &self.directory,
            name,
            true,
        )?)
    }

    /// Rename a file [`Self::create_named`] made, inside the stage.
    pub(in crate::archive) fn rename_named(
        &self,
        from: &Path,
        to: &Path,
    ) -> Result<(), ArchiveError> {
        plain_staged_name(to)?;
        self.verify()?;
        self.directory.rename(from, &self.directory, to)?;
        for name in self
            .named_files()
            .iter_mut()
            .filter(|name| name.as_path() == from)
        {
            to.clone_into(name);
        }
        Ok(())
    }

    /// Take a file another writer put into the stage under `name` as one
    /// of the stage's own, so dropping the stage removes it: rars writes a
    /// repaired archive to a path and renames it there itself.
    pub(in crate::archive) fn adopt_named(&self, name: &Path) -> Result<(), ArchiveError> {
        plain_staged_name(name)?;
        self.verify()?;
        let mut named = self.named_files();
        if !named.iter().any(|held| held == name) {
            named.push(name.to_owned());
        }
        Ok(())
    }

    /// The path of a staged file, for opening it with its siblings.
    pub(in crate::archive) fn named_path(&self, name: &Path) -> PathBuf {
        self.cleanup.path().join(name)
    }

    /// Give the staged file `name`, whose identity is `staged`, the name
    /// `leaf` in the destination's folder, never replacing a file there:
    /// see [`publish`] for how.
    pub(in crate::archive) fn publish_named(
        &self,
        name: &Path,
        leaf: &Path,
        staged: FileKey,
    ) -> Result<Published, ArchiveError> {
        plain_staged_name(name)?;
        self.verify()?;
        self.place(name, leaf, staged)
    }

    /// Check that no file has any of `names` in the destination's folder,
    /// then publish each staged file of the same name there in order.
    /// Files cannot appear at once: when one fails, the ones already
    /// published are removed again, and the error names any that could not
    /// be. A file already there is never replaced. A linked file is held by
    /// the stage; a file moved out of the stage is held open, at most
    /// [`MAX_HELD_PUBLICATIONS`] at once, so a split of many parts does
    /// not run out of descriptors. One published past them is removed only
    /// if it is still the same by its length, time and data.
    pub(in crate::archive) fn publish_all(
        &self,
        files: &[(PathBuf, FileKey)],
    ) -> Result<Vec<Published>, ArchiveError> {
        let target = self.cleanup.target;
        let names: Vec<(&Path, &Path)> = files
            .iter()
            .map(|(name, _)| (name.as_path(), name.as_path()))
            .collect();
        self.record_verified(&names)?;
        for (name, _) in files {
            match target.parent.symlink_metadata(name) {
                Ok(_) => {
                    return Err(ArchiveError::DestinationExists(
                        target.parent_path.join(name).to_string_lossy().into_owned(),
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        let mut published: Vec<Published> = Vec::with_capacity(files.len());
        let mut held = 0;
        for (name, key) in files {
            match self.publish_named(name, name, *key) {
                Ok(mut file) => {
                    if file.holds_handle() {
                        if held < MAX_HELD_PUBLICATIONS {
                            held += 1;
                        } else {
                            file.release();
                        }
                    }
                    published.push(file);
                }
                Err(error) => {
                    #[cfg(test)]
                    if crash::crashed() {
                        return Err(error);
                    }
                    let kept: Vec<String> = files
                        .iter()
                        .zip(&published)
                        .filter(|((name, _), file)| !self.unpublish_named(name, file))
                        .map(|((name, _), _)| {
                            target.parent_path.join(name).to_string_lossy().into_owned()
                        })
                        .collect();
                    return Err(if kept.is_empty() {
                        error
                    } else {
                        ArchiveError::Io(format!(
                            "{error}; the files already published could not be removed again: {}",
                            kept.join(", ")
                        ))
                    });
                }
            }
        }
        Ok(published)
    }

    /// Stop removing `name` when the stage is dropped: it was renamed out
    /// of the stage, or removed.
    fn forget(&self, name: &Path) {
        self.named_files().retain(|named| named != name);
    }

    /// Remember that the staged file `name` is linked as `leaf`.
    fn linked_as(&self, name: &Path, leaf: &Path) {
        self.linked_files()
            .push((name.to_path_buf(), leaf.to_path_buf()));
    }

    /// Forget that `name` is linked: its published name was removed again.
    fn unlinked(&self, name: &Path) {
        self.linked_files().retain(|(staged, _)| staged != name);
    }

    fn named_files(&self) -> std::sync::MutexGuard<'_, Vec<PathBuf>> {
        self.named
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Hold the written stage by a new handle that only reads it, checked
    /// to be the file `written` identifies, and close `written`, which may
    /// duplicate the handle that wrote the file. Windows updates a file's
    /// last write and change times when the last handle that wrote it
    /// closes, so a document stamped while such a handle stays open finds
    /// the file changed once the save returns and closes it. The client of
    /// SMB on Linux shows the time of that close too, until it asks the
    /// server again.
    pub(in crate::archive) fn reopen_written(
        &self,
        written: Handle,
    ) -> Result<Handle, ArchiveError> {
        let identity = Handle::from_file(self.open_file()?)?;
        if identity != written {
            return Err(ArchiveError::DestinationChanged);
        }
        drop(written);
        #[cfg(target_os = "linux")]
        super::super::network_times::refresh(identity.as_file());
        Ok(identity)
    }

    /// [`Self::reopen_written`] for a save that may be reviewed. Its second
    /// value binds an approval to the stage that is verified next, including
    /// metadata changes that do not advance the ordinary last-write time.
    /// That is read from the handle that stays, because on SMB the time of
    /// the file moves when the one that wrote it is closed.
    pub(in crate::archive) fn close_written(
        &self,
        written: Handle,
        reviewed: bool,
    ) -> Result<(Handle, Option<file_metadata::RewriteFileStamp>), ArchiveError> {
        let stamp = |identity: &Handle| {
            reviewed
                .then(|| file_metadata::RewriteFileStamp::read(identity.as_file(), &self.path()))
                .transpose()
        };
        #[cfg(windows)]
        {
            let stamp = stamp(&written)?;
            let identity = if reviewed {
                self.seal_for_review(written)?
            } else {
                self.reopen_written(written)?
            };
            Ok((identity, stamp))
        }
        #[cfg(not(windows))]
        {
            let identity = self.reopen_written(written)?;
            let stamp = stamp(&identity)?;
            Ok((identity, stamp))
        }
    }

    #[cfg(windows)]
    pub(in crate::archive) fn seal_for_review(
        &self,
        writable: Handle,
    ) -> Result<Handle, ArchiveError> {
        use cap_std::fs::OpenOptionsExt;

        self.verify()?;
        let expected = arcforge_platform_fs::input_file_identity(writable.as_file())?;
        drop(writable);
        let mut options = OpenOptions::new();
        options
            .read(true)
            .follow(FollowSymlinks::No)
            .share_mode(arcforge_platform_fs::READ_WITHOUT_WRITE_SHARING);
        let file = self.directory.open_with(STAGED_FILE, &options)?.into_std();
        if arcforge_platform_fs::input_file_identity(&file)? != expected {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(Handle::from_file(file)?)
    }

    pub(in crate::archive) fn verify_file(
        &self,
        identity: &Handle,
        expected_stamp: &SourceStamp,
    ) -> Result<(), ArchiveError> {
        let staged = self.open_file()?;
        let stamp = SourceStamp::of(&staged)?;
        if Handle::from_file(staged)? != *identity || !stamp.same_data(expected_stamp) {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }

    pub(super) fn open_file_to_patch(
        &self,
        identity: &Handle,
        expected_stamp: &SourceStamp,
    ) -> Result<Handle, ArchiveError> {
        self.verify()?;
        let file = open_regular_nofollow_with_write(&self.directory, Path::new(STAGED_FILE), true)?;
        let stamp = SourceStamp::of(&file)?;
        let handle = Handle::from_file(file)?;
        if handle != *identity || !stamp.same_data(expected_stamp) {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(handle)
    }

    /// [`Self::finish`] for a ZIP, whose document is stamped as published.
    /// `identity` is the handle the save held the staged file by, which may
    /// have written it.
    ///
    /// Linking the file under its name, renaming it there and removing the
    /// staging name each move its change time, and on Windows so does closing
    /// a handle: the last handle that wrote a file updates its last write and
    /// change times when it closes, and a name is removed only when the last
    /// handle opened through it closes. So the file is stamped after all of
    /// that, and the document checks the file as it stays.
    pub(super) fn finish_publication(
        self,
        source: &mut SourceState,
        identity: Handle,
    ) -> Vec<String> {
        source.path.clone_from(&self.cleanup.target.path);
        let warnings = self.finish(identity, &mut |file| {
            source.identity = Some(Handle::from_file(file)?);
            Ok(())
        });
        if let Some(Ok(stamp)) = source
            .identity
            .as_ref()
            .map(|identity| SourceStamp::of(identity.as_file()))
        {
            source.stamp.refresh(stamp);
        }
        #[cfg(test)]
        pause_after_publication_stamp();
        warnings
    }

    /// Retain the checked copy when a concurrent writer takes the public name.
    fn retained_output_warning(&self) -> Option<String> {
        let name = self
            .staged_names()
            .into_iter()
            .find(|name| self.only_name(name))?;
        let target = self.cleanup.target;
        let leaf = self
            .linked_files()
            .iter()
            .find(|(staged, _)| *staged == name)
            .map(|(_, leaf)| leaf.clone())?;
        self.keep_stage();
        Some(format!(
            "the new archive was published, but “{}” no longer holds it; the archive ArcForge wrote is kept at “{}”",
            target.parent_path.join(leaf).display(),
            self.named_path(&name).display()
        ))
    }

    fn publication_flush_warning(&self) -> Option<String> {
        self.cleanup.target.sync_parent().err().map(|error| {
            format!("the new archive is published, but flushing its folder entry failed: {error}")
        })
    }

    /// The names that the stage's own files can have in its folder.
    fn staged_names(&self) -> Vec<PathBuf> {
        let mut names = vec![PathBuf::from(STAGED_FILE)];
        names.extend(self.named_files().iter().cloned());
        names
    }

    pub(in crate::archive) fn verify(&self) -> Result<(), ArchiveError> {
        self.cleanup
            .home
            .verify(self.cleanup.target, &self.cleanup.leaf, &self.identity)
    }

    pub(in crate::archive) fn path(&self) -> PathBuf {
        self.cleanup.path().join(STAGED_FILE)
    }

    /// Give the verified stage file the destination's name, never
    /// replacing a file there: see [`publish`] for how. Every way keeps the
    /// file itself, so a document opened from the stage reads it there.
    pub(in crate::archive) fn publish(&self, staged: &Handle) -> Result<Published, ArchiveError> {
        let target = self.cleanup.target;
        self.mark_verified()?;
        let key = FileKey::of(staged.as_file())?;
        self.verify()?;
        self.place(Path::new(STAGED_FILE), Path::new(&target.leaf), key)
            .map_err(|error| match error {
                ArchiveError::DestinationExists(_) => target.exists_error(),
                error => error,
            })
    }

    /// Atomically rename the verified output over the existing destination.
    /// The previous file is never unlinked first. A failed rename keeps the
    /// verified output and reports where it is. Returns a warning when the
    /// published file lost its download mark.
    pub(in crate::archive) fn replace(
        &mut self,
        staged: &Handle,
    ) -> Result<Option<String>, ArchiveError> {
        let target = self.cleanup.target;
        let mark = file_metadata::CarriedMark::of(staged.as_file())?;
        let carry = || {
            let kept = mark.restore(staged.as_file());
            kept.err().map(|error| {
                format!(
                    "the archive was saved without its downloaded-from-the-internet mark: {error}"
                )
            })
        };
        self.mark_verified()?;
        #[cfg(test)]
        if let Some(error) = take_replace_failure() {
            return Err(self.retain(&error));
        }
        let renamed = self
            .directory
            .rename(STAGED_FILE, &target.parent, &target.leaf);
        #[cfg(test)]
        let renamed = renamed.and_then(|()| {
            if REPLACE_REPLY_LOST.with(std::cell::Cell::take) {
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "injected lost rename reply",
                ))
            } else {
                Ok(())
            }
        });
        let Err(error) = renamed else {
            #[cfg(test)]
            crash::point(crash::Step::Placed)?;
            return Ok(carry());
        };
        // A network file system can report an error for a rename that took
        // effect. Then the name already holds the verified archive.
        if self.destination_matches(staged) {
            return Ok(carry());
        }
        Err(self.retain(&error))
    }

    fn destination_matches(&self, staged: &Handle) -> bool {
        let target = self.cleanup.target;
        open_regular_nofollow(&target.parent, &target.leaf)
            .and_then(Handle::from_file)
            .is_ok_and(|published| &published == staged)
    }

    fn retain(&mut self, error: &io::Error) -> ArchiveError {
        self.keep_stage();
        ArchiveError::SaveNotPublished {
            reason: format!("replacing the destination failed: {error}"),
            recovery_path: self.path().to_string_lossy().into_owned(),
        }
    }
}

/// A staged file's name is one plain component, never the main stage file.
fn plain_staged_name(name: &Path) -> Result<(), ArchiveError> {
    let mut components = name.components();
    match (components.next(), components.next()) {
        (Some(std::path::Component::Normal(leaf)), None) if leaf != STAGED_FILE => Ok(()),
        _ => Err(ArchiveError::InvalidDestination(format!(
            "“{}” is not a plain file name",
            name.display()
        ))),
    }
}

fn open_regular_nofollow(directory: &Dir, path: impl AsRef<Path>) -> io::Result<std::fs::File> {
    open_regular_nofollow_with_write(directory, path.as_ref(), false)
}

fn open_regular_nofollow_with_write(
    directory: &Dir,
    path: &Path,
    write: bool,
) -> io::Result<std::fs::File> {
    let not_regular = || io::Error::new(io::ErrorKind::InvalidInput, "expected a regular ZIP file");
    if !directory.symlink_metadata(path)?.is_file() {
        return Err(not_regular());
    }
    let mut options = OpenOptions::new();
    options.read(true).write(write).follow(FollowSymlinks::No);
    // A FIFO can appear after the metadata check. Its open must never block
    // publication, recovery, or the operation's cancellation deadline.
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = directory.open_with(path, &options)?.into_std();
    if !file.metadata()?.is_file() {
        return Err(not_regular());
    }
    Ok(file)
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
    fn dos_fields_hold_the_local_time_and_omit_out_of_range_dates() {
        // 2026-11-30 01:00 UTC is 2026-11-29 20:00 five hours west of UTC.
        let west = TimeZone::fixed(offset(-5));
        let folder = record(1_796_000_400, &west);
        assert_eq!(
            (folder.time.dos_time, folder.time.dos_date),
            (20 << 11, (46 << 9) | (11 << 5) | 29)
        );
        assert_eq!(folder.time.utc_seconds(), Some(1_796_000_400));
        // The leap day 2024-02-29 12:00:00 UTC, odd seconds rounded down.
        let folder = record(1_709_208_001, &TimeZone::UTC);
        assert_eq!(
            (folder.time.dos_time, folder.time.dos_date),
            (12 << 11, (44 << 9) | (2 << 5) | 29)
        );
        let early = record(1_000, &TimeZone::UTC);
        assert_eq!(early.time.dos_datetime(), (0, 0));
        assert_eq!(early.time.utc_seconds(), Some(1_000));
        let late = record(7_258_118_400, &TimeZone::UTC);
        assert_eq!(late.time.dos_datetime(), (0, 0));
        assert_eq!(late.time.utc_seconds(), None);
    }

    #[test]
    fn the_extended_timestamp_is_left_out_after_2038() {
        let folder = record(2_200_000_000, &TimeZone::UTC);
        assert_eq!(folder.time.utc_seconds(), None);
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
    static LINK_REPLY_LOST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static REPLACE_REPLY_LOST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LINK_FAILURE: std::cell::Cell<Option<Option<&'static [u8]>>> =
        const { std::cell::Cell::new(None) };
    static PAUSE_AFTER_STAMP: std::cell::Cell<std::time::Duration> =
        const { std::cell::Cell::new(std::time::Duration::ZERO) };
}

/// Wait `pause` after the next publication on this thread stamps the file,
/// so that whatever the save closes after the stamp falls in a later tick
/// of the system clock and would show in the file's times.
#[cfg(test)]
pub(in crate::archive) fn pause_after_next_publication_stamp(pause: std::time::Duration) {
    PAUSE_AFTER_STAMP.with(|cell| cell.set(pause));
}

/// Wait as [`pause_after_next_publication_stamp`] asked, once. A
/// publication calls this right after it stamps the file.
#[cfg(test)]
pub(in crate::archive) fn pause_after_publication_stamp() {
    std::thread::sleep(PAUSE_AFTER_STAMP.with(std::cell::Cell::take));
}

#[cfg(test)]
pub(in crate::archive) fn lose_next_link_reply() {
    LINK_REPLY_LOST.with(|failed| failed.set(true));
}

/// Make the next exclusive hard link on this thread fail with an error
/// that does not say whether it took effect, as a network file system can
/// (#227), without linking. With `other`, a file of those bytes takes the
/// name first, as another program's would.
#[cfg(test)]
pub(in crate::archive) fn fail_next_link(other: Option<&'static [u8]>) {
    LINK_FAILURE.with(|failure| failure.set(Some(other)));
}

/// Lose the acknowledgment of a successful rename. The caller must
/// check that the replacement actually took this path.
#[cfg(test)]
pub(in crate::archive) fn lose_next_replace_reply() -> impl FnOnce() {
    REPLACE_REPLY_LOST.with(|pending| pending.set(true));
    || {
        assert!(
            !REPLACE_REPLY_LOST.with(std::cell::Cell::take),
            "the rename never succeeded"
        )
    }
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
pub(in crate::archive) struct ExistingTarget {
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
    /// Check the file at `target` before a replacing save: a regular file
    /// this user may change, with one link. `source` is the opened archive,
    /// which `ReplaceSource` requires the file to be.
    pub(in crate::archive) fn inspect(
        target: &DestinationParent,
        source: &Handle,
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
                _ if folder::not_granted(&error) => folder::needed(&target.parent_path),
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
        #[cfg(unix)]
        let std_metadata = file.metadata()?;
        let stamp = SourceStamp::of(&file)?;
        let identity = Handle::from_file(file)?;
        let is_source = identity == *source;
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
            stamp,
            is_source,
        })
    }

    /// Replacement creates a new file owned by this process. Refuse instead of
    /// silently transferring another user's file to the current user.
    pub(in crate::archive) fn check_owner(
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

    /// Whether this file is the opened archive itself.
    pub(in crate::archive) fn is_source(&self) -> bool {
        self.is_source
    }

    /// Detect another application's write or replacement since planning.
    pub(in crate::archive) fn verify_unchanged(
        &self,
        target: &DestinationParent,
    ) -> Result<(), ArchiveError> {
        target.verify_parent()?;
        let current =
            open_regular_nofollow(&target.parent, &target.leaf).map_err(|_| self.changed())?;
        let stamp = SourceStamp::of(&current).map_err(|_| self.changed())?;
        if !stamp.same_data(&self.stamp) || Handle::from_file(current)? != self.identity {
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
        #[cfg(test)]
        if crash::point(crash::Step::Finished).is_err() || crash::crashed() {
            // The process ended here: nothing is removed.
            if let Some(journal) = self.journal_slot().as_mut() {
                journal.abandon();
            }
            return;
        }
        if !self.retained.load(std::sync::atomic::Ordering::Relaxed)
            && self.staged_names().iter().any(|name| self.only_name(name))
        {
            self.keep_stage();
        }
        if self.retained.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        self.remove_names();
        self.cleanup.remove_on_drop = self.verify().is_ok();
    }
}

impl Drop for StagingLocation<'_> {
    fn drop(&mut self) {
        if self.remove_on_drop {
            folder::remove_stage(self.home.folder(self.target).0, &self.leaf);
        }
    }
}
