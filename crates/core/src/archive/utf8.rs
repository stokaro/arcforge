//! Explicit, revision-bound filename representation changes.
//!
//! Reading choices never enter this change set. A conversion captures its
//! intended Unicode name and comment, independently of later display choices.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

use serde::Serialize;

use super::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits, ArchiveSnapshot,
    CancellationToken, EntryId, EntryKind, FilenameEncoding, MetadataOperation, MetadataPolicy,
    NameState, WorkProgress, WorkProgressSink,
};

/// Entry-comment decoding is independent of filename decoding and EOCD comments.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct CommentChoice {
    /// A strict fallback when no reliable Unicode comment declaration exists.
    pub encoding: Option<FilenameEncoding>,
    /// Deliberately replace invalid/conflicting declarations using original bytes.
    pub recovery: bool,
}

impl CommentChoice {
    pub fn validate(self) -> Result<(), ArchiveError> {
        if self.recovery && self.encoding.is_none() {
            return Err(ArchiveError::Unsupported(
                "comment recovery requires an explicit comment encoding".into(),
            ));
        }
        Ok(())
    }
}

/// A provider's validated result before a UTF-8 representation is staged.
#[derive(Clone, Debug)]
pub struct Utf8EntryMetadata {
    pub comment: String,
    pub comment_provenance: String,
    pub removed_local_unicode_fields: Vec<u16>,
    pub removed_central_unicode_fields: Vec<u16>,
    pub representation_changed: bool,
}

/// Opaque intent produced by a successful preflight, bound to one source entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Utf8Conversion {
    entry_id: EntryId,
    snapshot_id: Arc<str>,
    metadata_revision: Arc<str>,
    name: Arc<str>,
    comment: Arc<str>,
    comment_choice: CommentChoice,
}

impl Utf8Conversion {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn comment(&self) -> &str {
        &self.comment
    }

    /// Conservative retained size, including shared strings in each history item.
    pub fn retained_bytes(&self) -> usize {
        [
            self.snapshot_id.len(),
            self.metadata_revision.len(),
            self.name.len(),
            self.comment.len(),
        ]
        .into_iter()
        .fold(size_of::<Self>(), usize::saturating_add)
    }

    pub(super) fn choice(&self) -> CommentChoice {
        self.comment_choice
    }

    pub(super) fn matches_record(&self, entry_id: EntryId, revision: &str) -> bool {
        self.entry_id == entry_id && &*self.metadata_revision == revision
    }

    pub(super) fn is_bound_to(&self, snapshot: &ArchiveSnapshot, entry_id: EntryId) -> bool {
        *self.snapshot_id == snapshot.id
            && self.matches_record(entry_id, &snapshot.metadata_revision)
    }

    pub(super) fn validate(
        &self,
        snapshot: &ArchiveSnapshot,
        entry_id: EntryId,
        name: &str,
        replacing_payload: bool,
    ) -> Result<(), ArchiveError> {
        if !self.is_bound_to(snapshot, entry_id) {
            return Err(ArchiveError::SourceChanged);
        }
        let metadata = snapshot.session.prepare_utf8_entry(
            entry_id,
            name,
            self.comment_choice,
            replacing_payload,
        )?;
        if metadata.comment != *self.comment {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(())
    }
}

pub type Utf8Conversions = BTreeMap<EntryId, Utf8Conversion>;

#[derive(Clone, Debug, Serialize)]
pub struct Utf8ConversionRow {
    pub entry_id: EntryId,
    pub name_before: String,
    pub name_after: String,
    pub comment_before_hex: String,
    pub comment_after: String,
    pub comment_provenance: String,
    pub local_flags_before: u16,
    pub central_flags_before: u16,
    pub flags_after: u16,
    pub removed_local_unicode_fields: Vec<u16>,
    pub removed_central_unicode_fields: Vec<u16>,
    pub representation_changed: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Utf8ConversionPlan {
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub rows: Vec<Utf8ConversionRow>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_policy: Option<MetadataPolicy>,
    /// Only actual representation changes, suitable for one atomic undo batch.
    #[serde(skip)]
    pub conversions: Utf8Conversions,
}

/// Preview conversion of exact IDs, or all retained entries when `selected` is
/// empty. No destination or source mutation occurs. Existing renames take
/// precedence over already staged conversions; other staged entries are retained.
///
/// The user starts the conversion and can cancel it, so it has no entry,
/// metadata, read or time limit: [`plan_utf8_conversion_with`] takes
/// explicit limits and reports progress.
pub fn plan_utf8_conversion(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    selected: &BTreeSet<EntryId>,
    comment_choice: CommentChoice,
    cancel: &CancellationToken,
) -> Result<Utf8ConversionPlan, ArchiveError> {
    plan_utf8_conversion_with(
        snapshot,
        edits,
        selected,
        comment_choice,
        &ArchiveLimits::user_started(),
        cancel,
        &WorkProgressSink::default(),
    )
}

/// [`plan_utf8_conversion`] under `limits`, which bound the entry count,
/// the retained plan's bytes (`max_metadata_bytes`), the rereads that check
/// the source (`max_read_bytes`) and the time, reporting how far it has
/// come.
pub fn plan_utf8_conversion_with(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    selected: &BTreeSet<EntryId>,
    comment_choice: CommentChoice,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<Utf8ConversionPlan, ArchiveError> {
    let started = Instant::now();
    let deadline = limits.deadline(started);
    let check = || {
        cancel.check()?;
        if started.elapsed() >= limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded(
                "UTF-8 conversion preflight time".into(),
            ));
        }
        Ok(())
    };
    check()?;
    snapshot.require(ArchiveCapability::ConvertFilenames)?;
    comment_choice.validate()?;
    if snapshot.entries.len() as u64 > limits.max_entries
        || selected.len() as u64 > limits.max_entries
        || edits.removed.len() as u64 > limits.max_entries
        || edits.renamed.len() as u64 > limits.max_entries
        || edits.utf8.len() as u64 > limits.max_entries
    {
        return Err(ArchiveError::LimitExceeded(
            "UTF-8 conversion entries".into(),
        ));
    }
    for &id in selected {
        check()?;
        if snapshot.entry(id).is_none() || edits.removed.contains(&id) {
            return Err(ArchiveError::EntryNotFound(id));
        }
    }
    let charge = |bytes: &mut usize, added: usize| {
        *bytes = bytes
            .checked_add(added)
            .filter(|&value| value as u64 <= limits.max_metadata_bytes)
            .ok_or_else(|| {
                ArchiveError::LimitExceeded("UTF-8 conversion preview metadata".into())
            })?;
        Ok::<(), ArchiveError>(())
    };
    // Public callers can supply edit maps independently of the source. Bound
    // their counts and all retained strings before cloning any existing intent.
    let mut bytes = 0;
    charge(&mut bytes, snapshot.id.len())?;
    charge(&mut bytes, snapshot.metadata_revision.len())?;
    for value in edits.utf8.values() {
        check()?;
        charge(&mut bytes, value.retained_bytes())?;
    }
    for name in edits.renamed.values() {
        check()?;
        charge(&mut bytes, name.len())?;
    }
    let verify_limits = ArchiveLimits {
        max_read_bytes: limits.max_read_bytes / 2,
        operation_timeout: limits.operation_timeout.saturating_sub(started.elapsed()),
        ..limits.clone()
    };
    progress.report(WorkProgress::verifying());
    snapshot.session.verify_metadata(&verify_limits, cancel)?;
    let mut unresolved = Vec::new();
    for entry in &snapshot.entries {
        check()?;
        if !edits.removed.contains(&entry.id)
            && (selected.is_empty() || selected.contains(&entry.id))
            && !edits.renamed.contains_key(&entry.id)
            && !edits.utf8.contains_key(&entry.id)
            && entry.name.state != NameState::Resolved
        {
            unresolved.push(entry.id);
        }
    }
    if !unresolved.is_empty() {
        return Err(ArchiveError::FilenameEncodingRequired(unresolved));
    }
    let snapshot_id: Arc<str> = Arc::from(snapshot.id.as_str());
    let revision: Arc<str> = Arc::from(snapshot.metadata_revision.as_str());
    let mut rows = Vec::new();
    let mut conversions = Utf8Conversions::new();
    let mut combined = edits.utf8.clone();
    for (index, entry) in snapshot.entries.iter().enumerate() {
        check()?;
        progress.entry(index, snapshot.entries.len());
        if edits.removed.contains(&entry.id)
            || (!selected.is_empty() && !selected.contains(&entry.id))
        {
            continue;
        }
        if !matches!(entry.kind, EntryKind::File | EntryKind::Directory) {
            return Err(ArchiveError::Unsupported(format!(
                "entry {} is not a regular file or directory",
                entry.id,
            )));
        }
        let existing = edits.utf8.get(&entry.id);
        let name = edits
            .renamed
            .get(&entry.id)
            .map(|name| &**name)
            .or_else(|| existing.map(Utf8Conversion::name))
            .unwrap_or(&entry.name.display);
        let replacing_payload = edits.files.replaced.contains_key(&entry.id);
        if let Some(previous) = existing {
            previous.validate(snapshot, entry.id, name, replacing_payload)?;
        }
        let metadata = snapshot.session.prepare_utf8_entry(
            entry.id,
            name,
            comment_choice,
            replacing_payload,
        )?;
        let conversion = Utf8Conversion {
            entry_id: entry.id,
            snapshot_id: snapshot_id.clone(),
            metadata_revision: revision.clone(),
            name: Arc::from(name),
            comment: Arc::from(metadata.comment.as_str()),
            comment_choice,
        };
        let retained = size_of::<Utf8ConversionRow>()
            + conversion.retained_bytes()
            + entry.name.display.len()
            + name.len()
            + entry.raw_comment_hex.len()
            + metadata.comment.len()
            + metadata.comment_provenance.len()
            + (metadata.removed_local_unicode_fields.len()
                + metadata.removed_central_unicode_fields.len())
                * size_of::<u16>();
        charge(&mut bytes, retained)?;
        rows.push(Utf8ConversionRow {
            entry_id: entry.id,
            name_before: entry.name.display.clone(),
            name_after: name.to_owned(),
            comment_before_hex: entry.raw_comment_hex.clone(),
            comment_after: metadata.comment,
            comment_provenance: metadata.comment_provenance,
            local_flags_before: entry.local_flags,
            central_flags_before: entry.flags,
            flags_after: entry.flags | (1 << 11),
            removed_local_unicode_fields: metadata.removed_local_unicode_fields,
            removed_central_unicode_fields: metadata.removed_central_unicode_fields,
            representation_changed: metadata.representation_changed,
        });
        if metadata.representation_changed {
            conversions.insert(entry.id, conversion.clone());
        }
        // Even selected no-op representations must pass path/collision checks.
        combined.insert(entry.id, conversion);
    }
    // Collision validation includes existing edits and all untouched entries.
    let proposed = ArchiveEdits {
        utf8: &combined,
        ..edits
    };
    super::editing::validate_names(snapshot, proposed, super::editing::Reserved::NONE, cancel)?;
    super::editing::check_new_folders(snapshot, proposed, cancel)?;
    drop(combined);
    // A no-op can still be inspected. Check the rewrite only when the plan
    // will stage changes, using the same conversions that staging applies.
    if !conversions.is_empty() {
        let mut staged = edits.utf8.clone();
        staged.extend(conversions.iter().map(|(&id, value)| (id, value.clone())));
        snapshot.session.check_conversion_output(
            ArchiveEdits {
                utf8: &staged,
                ..edits
            },
            deadline,
            cancel,
        )?;
    }
    check()?;
    let final_limits = ArchiveLimits {
        max_read_bytes: limits.max_read_bytes / 2,
        operation_timeout: limits.operation_timeout.saturating_sub(started.elapsed()),
        ..limits.clone()
    };
    progress.report(WorkProgress::verifying());
    snapshot.session.verify_metadata(&final_limits, cancel)?;
    check()?;
    Ok(Utf8ConversionPlan {
        snapshot_id: snapshot.id.clone(),
        metadata_revision: snapshot.metadata_revision.clone(),
        rows,
        metadata_policy: snapshot
            .capabilities()
            .format
            .metadata_policy(MetadataOperation::ConvertFilenames),
        conversions,
    })
}
