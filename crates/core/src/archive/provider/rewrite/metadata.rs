//! Preflight evidence for the record and filesystem effects of Save.
//!
//! [`FileReview`] and the review binding describe what a save does to files
//! on disk, for any format. [`ReviewedMetadata`] adds the ZIP records.

mod binding;

use std::mem::size_of;

pub(in crate::archive) use binding::{ReviewBinding, review_id};

use super::super::super::RewriteFileMetadata;
#[cfg(unix)]
use super::super::super::RewriteFileMode;
use super::super::resolve_record_name;
use super::*;

/// The archive file's metadata as a save will leave it, and the stamps of
/// the source and of the file being replaced, captured before anything is
/// written and checked again before publication.
pub(in crate::archive) struct FileReview {
    metadata: RewriteFileMetadata,
    source: file_metadata::RewriteFileStamp,
    existing: Option<file_metadata::RewriteFileStamp>,
}

impl FileReview {
    pub(in crate::archive) fn capture(
        (source_file, source_path): (&std::fs::File, &Path),
        target: &DestinationParent,
        existing: Option<&ExistingTarget>,
    ) -> Result<Self, ArchiveError> {
        let source = file_metadata::RewriteFileStamp::read(source_file, source_path)?;
        let replaced = existing.map(|target| target.identity.as_file());
        let existing_stamp = replaced
            .map(|file| file_metadata::RewriteFileStamp::read(file, &target.path))
            .transpose()?;
        #[cfg(unix)]
        if let Some((target, stamp)) = existing.zip(existing_stamp.as_ref())
            && !stamp.matches_owner_and_mode(target.uid, target.gid, target.mode)
        {
            return Err(target.changed());
        }
        let metadata = RewriteFileMetadata {
            #[cfg(unix)]
            mode: existing.map(|target| RewriteFileMode {
                original: target.mode & 0o7777,
                output: target.mode & 0o777,
            }),
            #[cfg(not(unix))]
            mode: None,
            attributes: file_metadata::review_attributes(
                replaced.unwrap_or(source_file),
                existing.is_some(),
            ),
            download_mark: file_metadata::review_download_mark(
                (source_file, source_path),
                replaced.map(|file| (file, target.path.as_path())),
                existing.is_some_and(|target| target.is_source),
            ),
            stage_verified: false,
            stage_warnings: Vec::new(),
        };
        Ok(Self {
            metadata,
            source,
            existing: existing_stamp,
        })
    }

    /// The review's file metadata, before the stage is verified.
    pub(in crate::archive) fn metadata(&self) -> RewriteFileMetadata {
        self.metadata.clone()
    }

    /// Fail if the source, the destination folder or the file being replaced
    /// changed since the capture.
    pub(in crate::archive) fn verify(
        &self,
        (source_file, source_path): (&std::fs::File, &Path),
        target: &DestinationParent,
        existing: Option<&ExistingTarget>,
    ) -> Result<(), ArchiveError> {
        target.verify_parent()?;
        if self.source != file_metadata::RewriteFileStamp::read(source_file, source_path)? {
            return Err(ArchiveError::SourceChanged);
        }
        if let Some(existing) = existing {
            existing.verify_unchanged(target)?;
            let current =
                file_metadata::RewriteFileStamp::read(existing.identity.as_file(), &target.path)?;
            if self.existing.as_ref() != Some(&current) {
                return Err(existing.changed());
            }
        }
        Ok(())
    }
}

pub(super) struct ReviewedMetadata {
    pub report: RewriteMetadataPreview,
    file: FileReview,
}

impl ReviewedMetadata {
    pub(super) fn capture(
        source: &SourceState,
        request: SaveRequest<'_>,
        plan: &RewritePreparation<'_>,
        reader: &BudgetReader,
    ) -> Result<Self, ArchiveError> {
        let target = &plan.target;
        let existing = plan.existing.as_ref();
        let file =
            FileReview::capture((source.identity.as_file(), &source.path), target, existing)?;
        let mut entries = Vec::new();
        let mut bytes = 0;
        let edits = request.edits;
        for id in
            edits
                .renamed
                .keys()
                .chain(
                    edits
                        .utf8
                        .keys()
                        .filter(|id| !edits.renamed.contains_key(id)),
                )
                .chain(
                    edits.files.replaced.keys().filter(|id| {
                        !edits.renamed.contains_key(id) && !edits.utf8.contains_key(id)
                    }),
                )
        {
            reader.check()?;
            if edits.removed.contains(id) {
                continue;
            }
            let record = source.record(*id)?;
            let encoded = serialized_entry(record, *id, &plan.source_revision, edits)?;
            if let Some(row) = entry_change(
                record,
                *id,
                encoded,
                request.policy.choice_for(*id),
                edits
                    .renamed
                    .get(id)
                    .map(|name| &**name)
                    .or_else(|| edits.utf8.get(id).map(|conversion| conversion.name())),
                false,
                edits.files.replaced.get(id),
            )? {
                add_row(&mut entries, &mut bytes, row)?;
            }
        }
        for &(name, index) in &plan.copies {
            reader.check()?;
            let id = index as EntryId;
            let record = &source.records[index];
            let encoded = serialized_copy(record, id, &plan.source_revision, edits, name)?;
            if let Some(row) = entry_change(
                record,
                id,
                encoded,
                request.policy.choice_for(id),
                Some(name),
                true,
                None,
            )? {
                add_row(&mut entries, &mut bytes, row)?;
            }
        }
        entries.sort_unstable_by(|left, right| {
            (left.entry_id, left.copy, &left.output_path).cmp(&(
                right.entry_id,
                right.copy,
                &right.output_path,
            ))
        });
        let mut review = Self {
            report: RewriteMetadataPreview {
                metadata_revision: plan.source_revision.clone(),
                review_id: None,
                destination: target.path.to_string_lossy().into_owned(),
                native_destination: target.path.clone(),
                publication: if existing.is_some_and(|target| target.is_source) {
                    Publication::ReplaceSource
                } else {
                    request.publication
                },
                archive_comment: comment_change(&source.footer.comment, plan.footer_comment),
                entries,
                file_metadata: file.metadata(),
            },
            file,
        };
        review.report.review_id = review_id(
            ReviewBinding {
                format: "zip",
                source: (&source.path, source.identity.as_file(), &source.stamp),
                target,
                existing,
                file: &review.file,
                report: &review.report,
                policy: request.policy,
                edits,
            },
            &|| reader.check(),
        )?;
        review.verify(source, target, existing)?;
        reader.check()?;
        Ok(review)
    }

    pub(super) fn verify(
        &self,
        source: &SourceState,
        target: &DestinationParent,
        existing: Option<&ExistingTarget>,
    ) -> Result<(), ArchiveError> {
        self.file
            .verify((source.identity.as_file(), &source.path), target, existing)
    }
}

fn add_row(
    rows: &mut Vec<RewriteEntryMetadata>,
    bytes: &mut usize,
    row: RewriteEntryMetadata,
) -> Result<(), ArchiveError> {
    let size = size_of::<RewriteEntryMetadata>()
        + row.output_path.len()
        + (row.local.removed_extra_fields.len() + row.central.removed_extra_fields.len())
            * size_of::<u16>()
        + row.replacement.as_ref().map_or(0, |replacement| {
            (replacement.output.discarded_local_extra_fields.len()
                + replacement.output.discarded_central_extra_fields.len())
                * size_of::<u16>()
        });
    *bytes = bytes
        .checked_add(size)
        .filter(|&bytes| bytes as u64 <= ArchiveLimits::default().max_metadata_bytes)
        .ok_or_else(|| ArchiveError::LimitExceeded("ZIP rewrite review metadata".into()))?;
    rows.push(row);
    Ok(())
}

fn entry_change(
    record: &ProviderRecord,
    id: EntryId,
    encoded: SerializedRepresentation,
    choice: FilenameChoice,
    output_path: Option<&str>,
    copy: bool,
    replacement: Option<&StagedInput>,
) -> Result<Option<RewriteEntryMetadata>, ArchiveError> {
    let mut local_extra = encoded.local_extra;
    let mut central_extra = encoded.central_extra;
    let replacement = replacement
        .map(|input| {
            let output = ZipReplacementMetadata {
                permissions: replacement_permissions(
                    &record.raw.header,
                    encoded.central_flags,
                    input.mode,
                ),
                discarded_local_extra_fields: representation::discarded_replacement_fields(
                    &local_extra,
                )?,
                discarded_central_extra_fields: representation::discarded_replacement_fields(
                    &central_extra,
                )?,
            };
            let time = input.zip_time();
            local_extra = with_time(representation::replaced_extra(&local_extra)?, &time)?;
            central_extra = with_time(representation::replaced_extra(&central_extra)?, &time)?;
            Ok::<_, ArchiveError>(RewriteReplacementMetadata {
                input: input.zip_metadata(),
                output,
            })
        })
        .transpose()?;
    let local = header_change(
        &record.local.extra,
        &local_extra,
        record.local.flags(),
        encoded.local_flags,
    )?;
    let central = header_change(
        &record.raw.extra,
        &central_extra,
        record.raw.flags(),
        encoded.central_flags,
    )?;
    let comment = comment_change(&record.raw.comment, &encoded.comment);
    if local.removed_extra_fields.is_empty()
        && central.removed_extra_fields.is_empty()
        && local.utf8.is_none()
        && central.utf8.is_none()
        && comment.is_none()
        && replacement.is_none()
    {
        return Ok(None);
    }
    let output_path = output_path.map_or_else(
        || resolve_record_name(record, choice).display,
        str::to_owned,
    );
    Ok(Some(RewriteEntryMetadata {
        entry_id: id,
        output_path,
        copy,
        local,
        central,
        comment,
        replacement,
    }))
}

fn header_change(
    before: &[u8],
    after: &[u8],
    flags_before: u16,
    flags_after: u16,
) -> Result<RewriteHeaderMetadata, ArchiveError> {
    Ok(RewriteHeaderMetadata {
        removed_extra_fields: representation::removed_extra_fields(before, after)?,
        utf8: ((flags_before ^ flags_after) & UTF8_FLAG != 0)
            .then_some(flags_after & UTF8_FLAG != 0),
    })
}

fn comment_change(before: &[u8], after: &[u8]) -> Option<RewriteCommentChange> {
    (before != after).then_some(RewriteCommentChange {
        original_bytes: before.len(),
        output_bytes: after.len(),
    })
}
