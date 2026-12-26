//! Transactional previews of filename interpretation decisions.
//!
//! Prepared sources remain private. Applying one revalidates source identity,
//! policy and staged edits. Path readiness does not replace extraction preflight.
//! A review the user starts has no entry, size or time limit: its memory
//! grows with the opened listing, which bytes actually read bound.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::extraction::{below_destination, check_reach, portable_collision_key};
use super::{
    ArchiveEdits, ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryId,
    EntryKind, ExtractionLimits, FilenameChoice, FilenameEncoding, FilenamePolicy, NameCandidate,
    NameProvenance, NameState, WorkProgress, WorkProgressSink, project_names, reinterpret,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "entries", rename_all = "snake_case")]
pub enum FilenameDecisionScope {
    Archive,
    /// Exact identities, already expanded by a caller that selected a folder.
    Entries(BTreeSet<EntryId>),
}

#[derive(Clone, Debug)]
pub struct FilenameDecisionLimits {
    pub max_entries: usize,
    /// Retained text, index memberships and bounded record overhead.
    pub max_preview_bytes: usize,
    pub max_path_nodes: usize,
    pub max_read_bytes: u64,
    pub operation_timeout: Duration,
}

impl FilenameDecisionLimits {
    /// Limits for a review the user started, watches and can cancel, in the
    /// desktop's filename review and the CLI's filename commands: no entry,
    /// size, read or time limit. The review's memory grows with the opened
    /// listing, which the bytes read while opening bound.
    pub fn user_started() -> Self {
        Self {
            max_entries: usize::MAX,
            max_preview_bytes: usize::MAX,
            max_path_nodes: usize::MAX,
            max_read_bytes: u64::MAX,
            operation_timeout: Duration::MAX,
        }
    }
}

/// The short budget the review had before it became user-started work. No
/// caller uses it for work the user starts; explicit limits remain for
/// scripts and tests.
impl Default for FilenameDecisionLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_preview_bytes: 64 * 1024 * 1024,
            max_path_nodes: 100_000,
            max_read_bytes: 256 * 1024 * 1024,
            operation_timeout: Duration::from_secs(15),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct FilenameDecisionRow {
    pub entry_id: EntryId,
    pub previous_path: String,
    pub proposed_path: String,
    pub previous_state: NameState,
    pub state: NameState,
    pub previous_provenance: NameProvenance,
    pub provenance: NameProvenance,
    pub encoding: Option<FilenameEncoding>,
    pub previous_choice: FilenameChoice,
    pub proposed_choice: FilenameChoice,
    pub declarations_overridden: bool,
    /// Validated alternatives retain their exact header-qualified identities.
    pub evidence: Vec<NameCandidate>,
    pub diagnostics: Vec<String>,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FilenameDecisionCollision {
    pub path: String,
    pub entries: Vec<EntryId>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FilenameDecisionPreview {
    pub schema_version: u32,
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub scope: FilenameDecisionScope,
    pub proposed_policy: FilenamePolicy,
    pub rows: Vec<FilenameDecisionRow>,
    pub unresolved_entries: Vec<EntryId>,
    pub collisions: Vec<FilenameDecisionCollision>,
    /// Automatic reset can be applied for browsing even if paths need decisions.
    pub can_apply: bool,
    /// Filename/path readiness only, not a promise of provider or output access.
    pub can_place: bool,
    #[serde(skip)]
    prepared: PreparedDecision,
}

#[derive(Clone, Debug)]
struct PreparedDecision {
    source: Arc<ArchiveSnapshot>,
    binding: [u8; 32],
    can_apply: bool,
}

struct Budget<'a> {
    limits: &'a FilenameDecisionLimits,
    cancel: &'a CancellationToken,
    progress: &'a WorkProgressSink,
    started: Instant,
    bytes: usize,
}

impl Budget<'_> {
    fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self.started.elapsed() >= self.limits.operation_timeout {
            return Err(ArchiveError::LimitExceeded("filename decision time".into()));
        }
        Ok(())
    }

    fn charge(&mut self, bytes: usize) -> Result<(), ArchiveError> {
        self.check()?;
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .filter(|value| *value <= self.limits.max_preview_bytes)
            .ok_or_else(|| ArchiveError::LimitExceeded("filename decision preview bytes".into()))?;
        Ok(())
    }

    fn verify_source(&self, source: &ArchiveSnapshot) -> Result<(), ArchiveError> {
        self.check()?;
        self.progress.report(WorkProgress::verifying());
        // Two observations share this allowance; payload bytes are not hashed.
        // Reading the listing again is part of the review: only the review's
        // own limits bound it.
        source.session.verify_metadata(
            &ArchiveLimits {
                max_entries: u64::try_from(self.limits.max_entries).unwrap_or(u64::MAX),
                max_read_bytes: self.limits.max_read_bytes / 2,
                operation_timeout: self
                    .limits
                    .operation_timeout
                    .saturating_sub(self.started.elapsed()),
                ..ArchiveLimits::user_started()
            },
            self.cancel,
        )
    }
}

/// Preview a common choice. Archive fallback retains individual overrides;
/// archive Automatic clears them. Scoped Automatic is independent of fallback.
pub fn preview_filename_decision(
    source: &Arc<ArchiveSnapshot>,
    edits: ArchiveEdits<'_>,
    scope: &FilenameDecisionScope,
    choice: FilenameChoice,
    limits: &FilenameDecisionLimits,
    cancel: &CancellationToken,
) -> Result<FilenameDecisionPreview, ArchiveError> {
    preview_filename_decision_with_progress(
        source,
        edits,
        scope,
        choice,
        limits,
        cancel,
        &WorkProgressSink::default(),
    )
}

/// [`preview_filename_decision`], reporting how far it has come.
pub fn preview_filename_decision_with_progress(
    source: &Arc<ArchiveSnapshot>,
    edits: ArchiveEdits<'_>,
    scope: &FilenameDecisionScope,
    choice: FilenameChoice,
    limits: &FilenameDecisionLimits,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<FilenameDecisionPreview, ArchiveError> {
    cancel.check()?;
    check_counts(source, edits, scope, limits)?;
    // Bound the policy clone before allocating it; the complete preview accounts
    // for retained snapshots, decoded evidence, rows and path-index memberships.
    if source
        .policy
        .entries
        .len()
        .saturating_mul(4 * size_of::<(EntryId, FilenameChoice)>())
        > limits.max_preview_bytes
    {
        return Err(ArchiveError::LimitExceeded("filename policy bytes".into()));
    }
    let mut policy = source.policy.clone();
    match scope {
        FilenameDecisionScope::Archive => {
            policy.archive = choice;
            if choice == FilenameChoice::default() {
                policy.entries.clear();
            }
        }
        FilenameDecisionScope::Entries(ids) => {
            if choice.representation.is_some() && ids.len() != 1 {
                return Err(ArchiveError::Unsupported(
                    "select a header-qualified representation for one entry at a time".into(),
                ));
            }
            for &id in ids {
                cancel.check()?;
                policy.entries.insert(id, choice);
            }
        }
    }
    preview_filename_policy_with_progress(source, edits, scope, &policy, limits, cancel, progress)
}

/// Preview a complete explicit policy, including different per-entry choices.
pub fn preview_filename_policy(
    source: &Arc<ArchiveSnapshot>,
    edits: ArchiveEdits<'_>,
    scope: &FilenameDecisionScope,
    policy: &FilenamePolicy,
    limits: &FilenameDecisionLimits,
    cancel: &CancellationToken,
) -> Result<FilenameDecisionPreview, ArchiveError> {
    preview_filename_policy_with_progress(
        source,
        edits,
        scope,
        policy,
        limits,
        cancel,
        &WorkProgressSink::default(),
    )
}

/// [`preview_filename_policy`], reporting how far it has come: the two
/// checks that the source is unchanged, and the entries reviewed.
pub fn preview_filename_policy_with_progress(
    source: &Arc<ArchiveSnapshot>,
    edits: ArchiveEdits<'_>,
    scope: &FilenameDecisionScope,
    policy: &FilenamePolicy,
    limits: &FilenameDecisionLimits,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<FilenameDecisionPreview, ArchiveError> {
    let mut budget = Budget {
        limits,
        cancel,
        progress,
        started: Instant::now(),
        bytes: 0,
    };
    budget.check()?;
    check_counts(source, edits, scope, limits)?;
    policy.validate().map_err(ArchiveError::Unsupported)?;
    if policy.entries.len() > limits.max_entries {
        return Err(ArchiveError::LimitExceeded(
            "filename policy entries".into(),
        ));
    }
    charge_snapshot_work(source, policy, &mut budget)?;
    let ids = scoped_ids(source, edits, scope, &mut budget)?;
    if matches!(scope, FilenameDecisionScope::Entries(_)) {
        for entry in &source.entries {
            budget.check()?;
            if !ids.contains(&entry.id)
                && policy.choice_for(entry.id) != source.policy.choice_for(entry.id)
            {
                return Err(ArchiveError::Unsupported(
                    "filename policy changes an entry outside the selected scope".into(),
                ));
            }
        }
    }
    budget.verify_source(source)?;
    let before = project_names(source, edits, cancel)?;
    let proposed_source = Arc::new(reinterpret(source, policy, cancel)?);
    let after = project_names(&proposed_source, edits, cancel)?;
    let mut rows = Vec::new();
    let mut indexes = BTreeMap::new();
    let mut unresolved_entries = Vec::new();
    for (index, &id) in ids.iter().enumerate() {
        budget.check()?;
        progress.entry(index, ids.len());
        let old = &before
            .entry(id)
            .ok_or(ArchiveError::EntryNotFound(id))?
            .name;
        let new = &after.entry(id).ok_or(ArchiveError::EntryNotFound(id))?.name;
        let mut bytes = size_of::<FilenameDecisionRow>() + size_of::<(EntryId, usize)>();
        for text in std::iter::once(old.display.as_str())
            .chain(std::iter::once(new.display.as_str()))
            .chain(new.diagnostics.iter().map(String::as_str))
            .chain(
                new.candidates
                    .iter()
                    .map(|candidate| candidate.display.as_str()),
            )
        {
            bytes = bytes
                .checked_add(text.len())
                .ok_or_else(|| ArchiveError::LimitExceeded("filename decision row bytes".into()))?;
        }
        bytes = bytes
            .checked_add(
                new.candidates
                    .len()
                    .saturating_mul(size_of::<NameCandidate>()),
            )
            .ok_or_else(|| ArchiveError::LimitExceeded("filename candidate bytes".into()))?;
        bytes = bytes
            .checked_add(new.diagnostics.len().saturating_mul(size_of::<String>()))
            .ok_or_else(|| ArchiveError::LimitExceeded("filename diagnostic bytes".into()))?;
        budget.charge(bytes)?;
        let mut problems = Vec::new();
        if new.state != NameState::Resolved {
            let message = match new.state {
                NameState::Provisional => {
                    "Choose an explicit encoding. The one that the name is read in now accepts this interpretation."
                }
                NameState::Conflict => {
                    "Conflicting declarations require a concrete header-qualified choice or valid recovery."
                }
                NameState::Invalid => {
                    "This name has no valid interpretation under the proposed choice."
                }
                NameState::Resolved => unreachable!(),
            };
            budget.charge(message.len() + size_of::<EntryId>())?;
            problems.push(message.to_owned());
            unresolved_entries.push(id);
        }
        indexes.insert(id, rows.len());
        rows.push(FilenameDecisionRow {
            entry_id: id,
            previous_path: old.display.clone(),
            proposed_path: new.display.clone(),
            previous_state: old.state,
            state: new.state,
            previous_provenance: old.provenance,
            provenance: new.provenance,
            encoding: new.encoding,
            previous_choice: source.policy.choice_for(id),
            proposed_choice: policy.choice_for(id),
            declarations_overridden: policy.choice_for(id).recovery
                || policy.choice_for(id).representation.is_some(),
            evidence: new.candidates.clone(),
            diagnostics: new.diagnostics.clone(),
            problems,
        });
    }
    let collisions = check_paths(&after, edits, &indexes, &mut rows, &mut budget)?;
    let can_place = rows.iter().all(|row| row.problems.is_empty());
    let reset = ids
        .iter()
        .all(|&id| policy.choice_for(id) == FilenameChoice::default());
    let can_apply = can_place || reset;
    budget.verify_source(source)?;
    let binding = decision_binding(source, edits, cancel)?;
    budget.check()?;
    Ok(FilenameDecisionPreview {
        schema_version: 1,
        snapshot_id: source.id.clone(),
        metadata_revision: source.metadata_revision.clone(),
        scope: scope.clone(),
        proposed_policy: policy.clone(),
        rows,
        unresolved_entries,
        collisions,
        can_apply,
        can_place,
        prepared: PreparedDecision {
            source: proposed_source,
            binding,
            can_apply,
        },
    })
}

/// Revalidate the same source and edit state. Public report fields cannot
/// authorize an otherwise invalid change or substitute a different policy.
pub fn apply_filename_decision(
    source: &Arc<ArchiveSnapshot>,
    edits: ArchiveEdits<'_>,
    preview: &FilenameDecisionPreview,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<Arc<ArchiveSnapshot>, ArchiveError> {
    cancel.check()?;
    if decision_binding(source, edits, cancel)? != preview.prepared.binding {
        return Err(ArchiveError::SourceChanged);
    }
    if !preview.prepared.can_apply {
        return Err(ArchiveError::Unsupported(
            "resolve the filename preview's decoding, path and collision errors before applying"
                .into(),
        ));
    }
    source.session.verify_metadata(limits, cancel)?;
    cancel.check()?;
    Ok(Arc::clone(&preview.prepared.source))
}

fn check_counts(
    source: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    scope: &FilenameDecisionScope,
    limits: &FilenameDecisionLimits,
) -> Result<(), ArchiveError> {
    let scoped = match scope {
        FilenameDecisionScope::Archive => 0,
        FilenameDecisionScope::Entries(ids) => ids.len(),
    };
    if [
        source.entries.len(),
        source.policy.entries.len(),
        edits.removed.len(),
        edits.renamed.len(),
        edits.utf8.len(),
        scoped,
    ]
    .into_iter()
    .any(|count| count > limits.max_entries)
    {
        return Err(ArchiveError::LimitExceeded(
            "filename decision entry count".into(),
        ));
    }
    Ok(())
}

fn scoped_ids(
    source: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    scope: &FilenameDecisionScope,
    budget: &mut Budget<'_>,
) -> Result<BTreeSet<EntryId>, ArchiveError> {
    let mut result = BTreeSet::new();
    match scope {
        FilenameDecisionScope::Archive => {
            for entry in &source.entries {
                budget.check()?;
                if !edits.removed.contains(&entry.id) {
                    budget.charge(4 * size_of::<EntryId>())?;
                    result.insert(entry.id);
                }
            }
        }
        FilenameDecisionScope::Entries(ids) => {
            if ids.is_empty() {
                return Err(ArchiveError::Unsupported(
                    "select at least one filename".into(),
                ));
            }
            for &id in ids {
                budget.check()?;
                if source.entry(id).is_none() || edits.removed.contains(&id) {
                    return Err(ArchiveError::EntryNotFound(id));
                }
                budget.charge(4 * size_of::<EntryId>())?;
                result.insert(id);
            }
        }
    }
    Ok(result)
}

// Reinterpretation and staged-name projection retain original evidence. Charge
// a conservative bound for three snapshots before any of them is cloned. The
// raw-name allowance also covers expanding legacy bytes into UTF-8 candidates.
fn charge_snapshot_work(
    source: &ArchiveSnapshot,
    policy: &FilenamePolicy,
    budget: &mut Budget<'_>,
) -> Result<(), ArchiveError> {
    budget.charge(
        source
            .policy
            .entries
            .len()
            .saturating_add(policy.entries.len())
            .saturating_mul(12 * size_of::<(EntryId, FilenameChoice)>()),
    )?;
    for entry in &source.entries {
        budget.charge(3 * size_of::<super::ArchiveEntry>())?;
        // A new explicit codec can introduce central/local raw candidates and
        // decision diagnostics absent from the old resolution. Reserve their
        // fixed allocation overhead before decoding and snapshot projection.
        budget.charge(3 * (4 * size_of::<NameCandidate>() + 8 * (size_of::<String>() + 256)))?;
        for text in [
            &entry.name.display,
            &entry.raw_name_hex,
            &entry.raw_local_name_hex,
            &entry.raw_extra_hex,
            &entry.raw_local_extra_hex,
            &entry.raw_comment_hex,
        ]
        .into_iter()
        .chain(entry.name.diagnostics.iter())
        .chain(entry.warnings.iter())
        {
            budget.charge(
                text.len()
                    .saturating_add(size_of::<String>())
                    .saturating_mul(3),
            )?;
        }
        for candidate in &entry.name.candidates {
            budget.charge(
                candidate
                    .display
                    .len()
                    .saturating_add(size_of::<NameCandidate>())
                    .saturating_mul(3),
            )?;
        }
        if let Some(modified) = &entry.modified {
            budget.charge(modified.len().saturating_mul(3))?;
        }
        budget.charge(
            entry
                .raw_name_hex
                .len()
                .saturating_add(entry.raw_local_name_hex.len())
                .saturating_mul(4),
        )?;
    }
    for text in [
        &source.id,
        &source.metadata_revision,
        &source.source,
        &source.comment_hex,
    ]
    .into_iter()
    .chain(source.warnings.iter())
    {
        budget.charge(
            text.len()
                .saturating_add(size_of::<String>())
                .saturating_mul(3),
        )?;
    }
    Ok(())
}

struct PathNode {
    spelling: String,
    directory: bool,
    explicit: bool,
    owners: BTreeSet<EntryId>,
    collided: bool,
}

fn add_problem(
    rows: &mut [FilenameDecisionRow],
    indexes: &BTreeMap<EntryId, usize>,
    id: EntryId,
    message: String,
    budget: &mut Budget<'_>,
) -> Result<(), ArchiveError> {
    if let Some(&index) = indexes.get(&id) {
        budget.charge(message.len() + size_of::<String>())?;
        rows[index].problems.push(message);
    }
    Ok(())
}

fn check_paths(
    effective: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    indexes: &BTreeMap<EntryId, usize>,
    rows: &mut [FilenameDecisionRow],
    budget: &mut Budget<'_>,
) -> Result<Vec<FilenameDecisionCollision>, ArchiveError> {
    let path_limits = ExtractionLimits::default();
    let mut nodes = BTreeMap::<String, PathNode>::new();
    for entry in &effective.entries {
        budget.check()?;
        if edits.removed.contains(&entry.id) {
            continue;
        }
        let path = if entry.kind == EntryKind::Directory {
            entry
                .name
                .display
                .strip_suffix('/')
                .unwrap_or(&entry.name.display)
        } else {
            &entry.name.display
        };
        // An extraction leaves out an entry that would leave its destination,
        // and writes the others.
        let Some(path) = below_destination(path, entry.kind == EntryKind::Directory)
            .filter(|path| check_reach(entry.id, path, &path_limits).is_ok())
        else {
            continue;
        };
        let components: Vec<_> = path.split('/').collect();
        let mut prefix = String::new();
        for (index, component) in components.iter().enumerate() {
            budget.check()?;
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(component);
            let key = portable_collision_key(&prefix);
            let last = index + 1 == components.len();
            let directory = !last || entry.kind == EntryKind::Directory;
            if let Some(node) = nodes.get_mut(&key) {
                node.collided |= node.spelling != prefix
                    || !node.directory
                    || !directory
                    || (last && node.explicit);
                node.explicit |= last;
                if !node.owners.contains(&entry.id) {
                    budget.charge(4 * size_of::<EntryId>())?;
                    node.owners.insert(entry.id);
                }
            } else {
                if nodes.len() >= budget.limits.max_path_nodes {
                    return Err(ArchiveError::LimitExceeded(
                        "filename decision path index".into(),
                    ));
                }
                budget.charge(
                    key.len() + prefix.len() + size_of::<PathNode>() + 4 * size_of::<EntryId>(),
                )?;
                nodes.insert(
                    key,
                    PathNode {
                        spelling: prefix.clone(),
                        directory,
                        explicit: last,
                        owners: BTreeSet::from([entry.id]),
                        collided: false,
                    },
                );
            }
        }
    }
    let mut collisions = Vec::new();
    for node in nodes.into_values() {
        budget.check()?;
        if node.collided && node.owners.iter().any(|id| indexes.contains_key(id)) {
            budget.charge(
                node.spelling.len()
                    + node.owners.len() * size_of::<EntryId>()
                    + size_of::<FilenameDecisionCollision>(),
            )?;
            for &id in &node.owners {
                add_problem(
                    rows,
                    indexes,
                    id,
                    format!("Portable output collision at {:?}.", node.spelling),
                    budget,
                )?;
            }
            collisions.push(FilenameDecisionCollision {
                path: node.spelling,
                entries: node.owners.into_iter().collect(),
            });
        }
    }
    Ok(collisions)
}

fn decision_binding(
    source: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    cancel: &CancellationToken,
) -> Result<[u8; 32], ArchiveError> {
    fn field(hash: &mut Sha256, bytes: &[u8]) {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    let mut hash = Sha256::new();
    field(&mut hash, b"arcforge-filename-decision-v1");
    field(&mut hash, source.id.as_bytes());
    field(&mut hash, source.metadata_revision.as_bytes());
    let archive_choice = serde_json::to_vec(&source.policy.archive)
        .map_err(|error| ArchiveError::InvalidArchive(error.to_string()))?;
    field(&mut hash, &archive_choice);
    for (&id, choice) in &source.policy.entries {
        cancel.check()?;
        field(&mut hash, &id.to_le_bytes());
        let encoded = serde_json::to_vec(choice)
            .map_err(|error| ArchiveError::InvalidArchive(error.to_string()))?;
        field(&mut hash, &encoded);
    }
    field(&mut hash, b"removed");
    for &id in edits.removed {
        cancel.check()?;
        field(&mut hash, &id.to_le_bytes());
    }
    field(&mut hash, b"renamed");
    for (&id, name) in edits.renamed {
        cancel.check()?;
        field(&mut hash, &id.to_le_bytes());
        field(&mut hash, name.as_bytes());
    }
    field(&mut hash, b"utf8");
    for (&id, conversion) in edits.utf8 {
        cancel.check()?;
        if !conversion.is_bound_to(source, id) {
            return Err(ArchiveError::SourceChanged);
        }
        field(&mut hash, &id.to_le_bytes());
        field(&mut hash, conversion.name().as_bytes());
        field(&mut hash, conversion.comment().as_bytes());
        let comment_choice = serde_json::to_vec(&conversion.choice())
            .map_err(|error| ArchiveError::InvalidArchive(error.to_string()))?;
        field(&mut hash, &comment_choice);
    }
    Ok(hash.finalize().into())
}
