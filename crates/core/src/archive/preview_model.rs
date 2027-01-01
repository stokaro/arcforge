//! Bounded metadata-only hierarchy for native archive preview hosts.
//!
//! Building this model never reopens the source, reads payloads, or creates files.
//! A host must reject a result whose snapshot/generation is no longer current.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveSnapshot, CancellationToken, EntryAccess,
    EntryId, EntryKind, ModifiedTime, NameCandidate, NameProvenance, NameResolution, NameState,
    escape_display,
};

/// IDs belong to one `PreviewIdentity`; filenames are never payload selectors.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum PreviewNodeId {
    Entry(EntryId),
    /// Exact interpreted path without its final slash. No case folding or NFC.
    InferredDirectory(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PreviewIdentity {
    pub snapshot_id: String,
    pub metadata_revision: String,
    pub provider: String,
    pub format: String,
    /// The host advances this on interpretation, staged edits, or source changes.
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewLimit {
    Source,
    Records,
    Nodes,
    Depth,
    Text,
    Work,
    Time,
    Totals,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum PreviewFailure {
    Unsupported,
    ExcludedBySettings,
    PasswordRequired,
    Corrupt,
    SourceChanged,
    Limit(PreviewLimit),
    Cancelled,
    Unreadable,
    /// Another volume of the set, or another file the archive needs beside
    /// it, is missing or may not be read: a Quick Look extension may read
    /// only the file it previews. The application can ask for the file.
    VolumesUnavailable,
}

impl PreviewFailure {
    /// The calling host retains its bounded diagnostic alongside this stable state.
    /// An unsupported operation is not guessed to be an encryption failure.
    pub fn from_archive_error(error: &ArchiveError) -> Self {
        match error {
            ArchiveError::Unsupported(_)
            | ArchiveError::UnsupportedLayout(_)
            | ArchiveError::NeedsLevel { .. } => Self::Unsupported,
            ArchiveError::SourceChanged => Self::SourceChanged,
            ArchiveError::Cancelled => Self::Cancelled,
            ArchiveError::LimitExceeded(_) | ArchiveError::MemoryNeeded { .. } => {
                Self::Limit(PreviewLimit::Source)
            }
            ArchiveError::InvalidArchive(_) | ArchiveError::DamagedOrEncrypted { .. } => {
                Self::Corrupt
            }
            // A preview never supplies a password, so a wrong one means the
            // provider tried an empty or remembered one: either way the
            // archive needs a password the preview does not ask for.
            ArchiveError::PasswordRequired { .. } | ArchiveError::WrongPassword { .. } => {
                Self::PasswordRequired
            }
            ArchiveError::ProviderUnavailable { .. } => Self::Unsupported,
            ArchiveError::MissingSidecar { .. } | ArchiveError::SidecarDenied { .. } => {
                Self::VolumesUnavailable
            }
            _ => Self::Unreadable,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "reason", rename_all = "snake_case")]
pub enum PreviewState {
    Loading,
    Empty,
    Complete,
    Partial(PreviewFailure),
    Unavailable(PreviewFailure),
}

/// Metadata availability never proves that an entry's payload was read or checked.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum PreviewPayload {
    NoFileContent,
    /// The provider permits a read; a separate bounded operation must validate it.
    RequiresValidation,
    Unavailable(PreviewFailure),
}

#[derive(Clone, Debug, Serialize)]
pub struct PreviewRecord {
    pub entry_id: EntryId,
    pub name: NameResolution,
    /// Original filename evidence, available for deliberate diagnostic disclosure.
    pub raw_name_hex: String,
    pub kind: EntryKind,
    pub original_size: Option<u64>,
    pub compressed_size: Option<u64>,
    pub modified: Option<String>,
    /// The same time in a form a host can format in its own locale.
    pub modified_time: ModifiedTime,
    pub encrypted: bool,
    pub compression_method: u16,
    pub payload: PreviewPayload,
    /// At most 1024 UTF-8 bytes; an ellipsis marks a truncated provider diagnostic.
    pub payload_diagnostic: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct PreviewCounts {
    /// Display rows: original records plus inferred directories.
    pub items: u64,
    pub records: u64,
    pub files: u64,
    pub directory_records: u64,
    pub symlinks: u64,
    pub special: u64,
    pub inferred_directories: u64,
    /// Sum of original-record sizes, including unusual nonempty directory records.
    /// Inferred directories contribute zero, not another copy of descendant bytes.
    pub original_bytes: u64,
    pub compressed_bytes: u64,
    /// Records whose original size is not recorded, as in a gzip stream;
    /// `original_bytes` leaves them out and is then a lower bound. A folder
    /// has no bytes of its own, so one without a size does not count.
    pub unknown_original_sizes: u64,
    /// Records whose packed size is not recorded, as in every member of a
    /// compressed TAR; `compressed_bytes` is then a lower bound.
    pub unknown_packed_sizes: u64,
}

fn unknown(kind: EntryKind, size: Option<u64>) -> u64 {
    u64::from(size.is_none() && kind != EntryKind::Directory)
}

impl PreviewCounts {
    fn checked_add(self, other: Self) -> Option<Self> {
        Some(Self {
            items: self.items.checked_add(other.items)?,
            records: self.records.checked_add(other.records)?,
            files: self.files.checked_add(other.files)?,
            directory_records: self
                .directory_records
                .checked_add(other.directory_records)?,
            symlinks: self.symlinks.checked_add(other.symlinks)?,
            special: self.special.checked_add(other.special)?,
            inferred_directories: self
                .inferred_directories
                .checked_add(other.inferred_directories)?,
            original_bytes: self.original_bytes.checked_add(other.original_bytes)?,
            compressed_bytes: self.compressed_bytes.checked_add(other.compressed_bytes)?,
            unknown_original_sizes: self
                .unknown_original_sizes
                .checked_add(other.unknown_original_sizes)?,
            unknown_packed_sizes: self
                .unknown_packed_sizes
                .checked_add(other.unknown_packed_sizes)?,
        })
    }

    fn for_record(entry: &ArchiveEntry) -> Self {
        Self {
            items: 1,
            records: 1,
            files: u64::from(entry.kind == EntryKind::File),
            directory_records: u64::from(entry.kind == EntryKind::Directory),
            symlinks: u64::from(entry.kind == EntryKind::Symlink),
            special: u64::from(entry.kind == EntryKind::Special),
            original_bytes: entry.recorded_size().unwrap_or(0),
            compressed_bytes: entry.recorded_packed_size().unwrap_or(0),
            unknown_original_sizes: unknown(entry.kind, entry.recorded_size()),
            unknown_packed_sizes: unknown(entry.kind, entry.recorded_packed_size()),
            ..Self::default()
        }
    }

    fn inferred_directory() -> Self {
        Self {
            items: 1,
            inferred_directories: 1,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PreviewNode {
    pub id: PreviewNodeId,
    /// Escaped for control/bidi characters; the original interpretation is retained.
    pub label: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub hidden: bool,
    /// None for inferred folders: no timestamp or zero-sized archive record invented.
    pub record: Option<PreviewRecord>,
    /// Invalid/ambiguous paths stay visible at the root instead of being normalized.
    pub unstructured_path: bool,
    /// Complete for this loaded subtree, including hidden descendants. None when
    /// cancellation or limits prevented aggregate preparation.
    pub totals: Option<PreviewCounts>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct PreviewSummary {
    pub loaded: PreviewCounts,
    /// Includes expanded and collapsed records; hiding changes this, collapsing does not.
    pub visible: PreviewCounts,
    /// Exact input snapshot record count, even when the model stops early.
    pub snapshot_records: Option<u64>,
    /// Full archive totals are intentionally absent for partial/unavailable models.
    pub archive: Option<PreviewCounts>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ArchivePreviewModel {
    pub identity: Option<PreviewIdentity>,
    pub state: PreviewState,
    pub roots: Vec<usize>,
    pub nodes: Vec<PreviewNode>,
    pub snapshot_records: Option<u64>,
    /// Effective document capability; individual records may still be unavailable.
    pub payload_preview_supported: bool,
    loaded: PreviewCounts,
    visible: PreviewCounts,
}

impl ArchivePreviewModel {
    pub fn loading() -> Self {
        Self {
            identity: None,
            state: PreviewState::Loading,
            roots: Vec::new(),
            nodes: Vec::new(),
            snapshot_records: None,
            payload_preview_supported: false,
            loaded: PreviewCounts::default(),
            visible: PreviewCounts::default(),
        }
    }

    /// Also usable by a host whose header index itself is unavailable.
    pub fn unavailable(reason: PreviewFailure) -> Self {
        Self {
            state: PreviewState::Unavailable(reason),
            ..Self::loading()
        }
    }

    pub fn summary(&self, show_hidden: bool) -> PreviewSummary {
        PreviewSummary {
            loaded: self.loaded,
            visible: if show_hidden {
                self.loaded
            } else {
                self.visible
            },
            snapshot_records: self.snapshot_records,
            archive: matches!(self.state, PreviewState::Complete | PreviewState::Empty)
                .then_some(self.loaded),
        }
    }

    /// No records are dropped when the host toggles hidden items. Invalid parent
    /// indices return no children; expansion state uses node IDs, not row indices.
    pub fn children(
        &self,
        parent: Option<usize>,
        show_hidden: bool,
    ) -> impl Iterator<Item = (usize, &PreviewNode)> {
        let indices = match parent {
            Some(index) => self.nodes.get(index).map(|node| node.children.as_slice()),
            None => Some(self.roots.as_slice()),
        };
        indices.into_iter().flatten().filter_map(move |&index| {
            let node = &self.nodes[index];
            (show_hidden || !node.hidden).then_some((index, node))
        })
    }

    fn stop(&mut self, reason: PreviewFailure) {
        self.state = if self.loaded.records == 0 {
            PreviewState::Unavailable(reason)
        } else {
            PreviewState::Partial(reason)
        };
    }
}

#[derive(Clone, Debug)]
pub struct PreviewModelLimits {
    pub max_records: usize,
    pub max_nodes: usize,
    pub max_depth: usize,
    /// Cumulative owned text and string descriptors, including escaped labels
    /// and retained diagnostic/candidate vectors. Node/map/edge counts have separate bounds.
    pub max_text_bytes: usize,
    /// Metadata/ancestor bytes examined, with bounded tree lookup costs charged.
    pub max_work: usize,
    pub timeout: Duration,
}

impl Default for PreviewModelLimits {
    fn default() -> Self {
        Self {
            max_records: 100_000,
            max_nodes: 110_000,
            max_depth: 128,
            max_text_bytes: 64 * 1024 * 1024,
            max_work: 256 * 1024 * 1024,
            timeout: Duration::from_secs(5),
        }
    }
}

/// Build off the UI thread, then apply only to the matching host generation.
///
/// Record order determines sibling order. Exact slash-delimited paths form the
/// hierarchy; case and Unicode normalization are never used to merge records.
pub fn build_archive_preview(
    snapshot: &ArchiveSnapshot,
    generation: u64,
    limits: &PreviewModelLimits,
    cancel: &CancellationToken,
) -> ArchivePreviewModel {
    let mut builder = Builder {
        model: ArchivePreviewModel::loading(),
        limits,
        cancel,
        started: Instant::now(),
        text_bytes: 0,
        work: 0,
        folders: BTreeMap::new(),
        ids: BTreeSet::new(),
    };
    builder.model.snapshot_records = Some(snapshot.entries.len() as u64);
    let result = builder.build(snapshot, generation);
    if let Err(reason) = result {
        builder.model.stop(reason);
    }
    builder.model
}

struct Builder<'a> {
    model: ArchivePreviewModel,
    limits: &'a PreviewModelLimits,
    cancel: &'a CancellationToken,
    started: Instant,
    text_bytes: usize,
    work: usize,
    // Keys borrow the immutable input; only output nodes own path text.
    folders: BTreeMap<&'a str, usize>,
    ids: BTreeSet<EntryId>,
}

struct EntryPlan<'a> {
    path: &'a str,
    folders: Vec<&'a str>,
    label: &'a str,
    unstructured: bool,
    hidden: bool,
    attach_directory: bool,
    new_nodes: usize,
    new_text: usize,
    payload: PreviewPayload,
    payload_diagnostic: Option<String>,
}

impl<'a> Builder<'a> {
    fn build(
        &mut self,
        snapshot: &'a ArchiveSnapshot,
        generation: u64,
    ) -> Result<(), PreviewFailure> {
        self.control()?;
        self.charge_text(snapshot.id.len())?;
        self.charge_text(snapshot.metadata_revision.len())?;
        self.charge_text(snapshot.capabilities().provider.len())?;
        self.charge_text(snapshot.capabilities().format.id.len())?;
        self.model.identity = Some(PreviewIdentity {
            snapshot_id: snapshot.id.clone(),
            metadata_revision: snapshot.metadata_revision.clone(),
            provider: snapshot.capabilities().provider.clone(),
            format: snapshot.capabilities().format.id.clone(),
            generation,
        });
        self.model.payload_preview_supported =
            snapshot.capabilities().supports(ArchiveCapability::Preview);
        for entry in &snapshot.entries {
            self.control()?;
            if self.ids.len() >= self.limits.max_records {
                return Err(PreviewFailure::Limit(PreviewLimit::Records));
            }
            if self.ids.contains(&entry.id) {
                return Err(PreviewFailure::Corrupt);
            }
            if entry.is_top_folder() {
                continue;
            }
            let (payload, diagnostic) = payload_availability(snapshot, entry);
            self.control()?;
            let plan = self.plan(entry, payload, diagnostic)?;
            self.commit(entry, plan);
        }
        self.prepare_totals()?;
        self.control()?;
        self.model.state = if snapshot.entries.is_empty() {
            PreviewState::Empty
        } else {
            PreviewState::Complete
        };
        Ok(())
    }

    fn control(&self) -> Result<(), PreviewFailure> {
        if self.cancel.is_cancelled() {
            Err(PreviewFailure::Cancelled)
        } else if self.started.elapsed() >= self.limits.timeout {
            Err(PreviewFailure::Limit(PreviewLimit::Time))
        } else {
            Ok(())
        }
    }

    fn charge_work(&mut self, bytes: usize) -> Result<(), PreviewFailure> {
        self.work = self
            .work
            .checked_add(bytes)
            .filter(|&value| value <= self.limits.max_work)
            .ok_or(PreviewFailure::Limit(PreviewLimit::Work))?;
        Ok(())
    }

    fn charge_text(&mut self, bytes: usize) -> Result<(), PreviewFailure> {
        self.text_bytes = self
            .text_bytes
            .checked_add(bytes)
            .filter(|&value| value <= self.limits.max_text_bytes)
            .ok_or(PreviewFailure::Limit(PreviewLimit::Text))?;
        Ok(())
    }

    fn plan(
        &mut self,
        entry: &'a ArchiveEntry,
        payload: PreviewPayload,
        payload_diagnostic: Option<String>,
    ) -> Result<EntryPlan<'a>, PreviewFailure> {
        let mut metadata_bytes = entry.name.display.len();
        for (field, (size, descriptor)) in std::iter::once(entry.raw_name_hex.len())
            .chain(entry.modified.iter().map(String::len))
            .chain(entry.name.diagnostics.iter().map(String::len))
            .chain(entry.warnings.iter().map(String::len))
            .chain(payload_diagnostic.iter().map(String::len))
            .map(|size| (size, std::mem::size_of::<String>()))
            .chain(entry.name.candidates.iter().map(|candidate| {
                (
                    candidate.display.len(),
                    std::mem::size_of::<NameCandidate>(),
                )
            }))
            .enumerate()
        {
            metadata_bytes = metadata_bytes
                .checked_add(size)
                .and_then(|n| n.checked_add(descriptor))
                .ok_or(PreviewFailure::Limit(PreviewLimit::Text))?;
            if metadata_bytes > self.limits.max_text_bytes.saturating_sub(self.text_bytes) {
                return Err(PreviewFailure::Limit(PreviewLimit::Text));
            }
            if field % 64 == 0 {
                self.control()?;
            }
        }
        self.charge_work(metadata_bytes)?;
        // escape_display expands each scalar by at most ten bytes. Validate
        // that bound before calculating escaped lengths or allocating labels.
        entry
            .name
            .display
            .len()
            .checked_mul(10)
            .ok_or(PreviewFailure::Limit(PreviewLimit::Text))?;
        if metadata_bytes > self.limits.max_text_bytes.saturating_sub(self.text_bytes) {
            return Err(PreviewFailure::Limit(PreviewLimit::Text));
        }
        let directory = entry.kind == EntryKind::Directory;
        let path = if directory {
            entry
                .name
                .display
                .strip_suffix('/')
                .unwrap_or(&entry.name.display)
        } else {
            &entry.name.display
        };
        let unstructured = matches!(entry.name.state, NameState::Invalid | NameState::Conflict)
            || path.is_empty()
            || path
                .split('/')
                .any(|part| part.is_empty() || matches!(part, "." | ".."));
        let hidden = is_hidden_archive_path(path);
        let mut folders = Vec::new();
        let label = if unstructured {
            entry.name.display.as_str()
        } else {
            let mut depth = 1_usize;
            for (offset, _) in path.match_indices('/') {
                depth += 1;
                if depth > self.limits.max_depth {
                    return Err(PreviewFailure::Limit(PreviewLimit::Depth));
                }
                folders.push(&path[..offset]);
            }
            if depth > self.limits.max_depth {
                return Err(PreviewFailure::Limit(PreviewLimit::Depth));
            }
            if directory {
                folders.push(path);
            }
            path.rsplit('/').next().unwrap_or(path)
        };
        let lookup_cost = self.limits.max_nodes.saturating_add(1).ilog2() as usize + 1;
        let mut new_folders = 0usize;
        let mut new_text = metadata_bytes;
        for folder in &folders {
            self.control()?;
            self.charge_work(folder.len().saturating_mul(lookup_cost))?;
            if !self.folders.contains_key(folder) {
                new_folders += 1;
                new_text = new_text
                    .checked_add(folder.len())
                    .and_then(|n| {
                        n.checked_add(escaped_len(folder.rsplit('/').next().unwrap_or(folder)))
                    })
                    .ok_or(PreviewFailure::Limit(PreviewLimit::Text))?;
            }
        }
        let attach_directory = directory
            && !unstructured
            && self
                .folders
                .get(path)
                .is_none_or(|&index| self.model.nodes[index].record.is_none());
        let new_nodes = new_folders + usize::from(!attach_directory);
        if self
            .model
            .nodes
            .len()
            .checked_add(new_nodes)
            .is_none_or(|n| n > self.limits.max_nodes)
        {
            return Err(PreviewFailure::Limit(PreviewLimit::Nodes));
        }
        // For an attached directory the inferred label is replaced; charging both
        // versions conservatively bounds cumulative allocation as well as retention.
        new_text = new_text
            .checked_add(escaped_len(label))
            .ok_or(PreviewFailure::Limit(PreviewLimit::Text))?;
        if new_text > self.limits.max_text_bytes.saturating_sub(self.text_bytes) {
            return Err(PreviewFailure::Limit(PreviewLimit::Text));
        }
        self.model
            .loaded
            .checked_add(PreviewCounts::for_record(entry))
            .ok_or(PreviewFailure::Limit(PreviewLimit::Totals))?;
        self.charge_work(new_nodes)?; // reserve the bounded final aggregate pass
        Ok(EntryPlan {
            path,
            folders,
            label,
            unstructured,
            hidden,
            attach_directory,
            new_nodes,
            new_text,
            payload,
            payload_diagnostic,
        })
    }

    fn commit(&mut self, entry: &ArchiveEntry, plan: EntryPlan<'a>) {
        // All fallible limits are checked before an entry adds any hierarchy nodes.
        self.text_bytes += plan.new_text;
        self.model.nodes.reserve(plan.new_nodes);
        let mut parent = None;
        for folder in plan.folders {
            let index = if let Some(&index) = self.folders.get(folder) {
                index
            } else {
                let index = self.push_node(
                    PreviewNode {
                        id: PreviewNodeId::InferredDirectory(folder.to_owned()),
                        label: escape_display(folder.rsplit('/').next().unwrap_or(folder)),
                        parent,
                        children: Vec::new(),
                        hidden: is_hidden_archive_path(folder),
                        record: None,
                        unstructured_path: false,
                        totals: None,
                    },
                    PreviewCounts::inferred_directory(),
                );
                self.folders.insert(folder, index);
                index
            };
            parent = Some(index);
        }
        let record = PreviewRecord {
            entry_id: entry.id,
            name: entry.name.clone(),
            raw_name_hex: entry.raw_name_hex.clone(),
            kind: entry.kind,
            original_size: entry.recorded_size(),
            compressed_size: entry.recorded_packed_size(),
            modified: entry.modified.clone(),
            modified_time: entry.modified_time,
            encrypted: entry.encrypted,
            compression_method: entry.compression_method,
            payload: plan.payload,
            payload_diagnostic: plan.payload_diagnostic,
            warnings: entry.warnings.clone(),
        };
        let label = if entry.name.provenance == NameProvenance::EscapedBytes {
            plan.label.to_owned()
        } else {
            escape_display(plan.label)
        };
        let counts = PreviewCounts::for_record(entry);
        if plan.attach_directory {
            let index = self.folders[plan.path];
            let node = &mut self.model.nodes[index];
            node.id = PreviewNodeId::Entry(entry.id);
            node.label = label;
            node.record = Some(record);
            self.model.loaded.items -= 1;
            self.model.loaded.inferred_directories -= 1;
            self.model.loaded = self
                .model
                .loaded
                .checked_add(counts)
                .expect("preflighted counts");
            if !node.hidden {
                self.model.visible.items -= 1;
                self.model.visible.inferred_directories -= 1;
                self.model.visible = self
                    .model
                    .visible
                    .checked_add(counts)
                    .expect("subset of loaded counts");
            }
        } else {
            if entry.kind == EntryKind::Directory && !plan.unstructured {
                parent = parent.and_then(|index| self.model.nodes[index].parent);
            }
            self.push_node(
                PreviewNode {
                    id: PreviewNodeId::Entry(entry.id),
                    label,
                    parent,
                    children: Vec::new(),
                    hidden: plan.hidden,
                    record: Some(record),
                    unstructured_path: plan.unstructured,
                    totals: None,
                },
                counts,
            );
        }
        self.ids.insert(entry.id);
    }

    fn push_node(&mut self, node: PreviewNode, counts: PreviewCounts) -> usize {
        let index = self.model.nodes.len();
        if let Some(parent) = node.parent {
            self.model.nodes[parent].children.push(index);
        } else {
            self.model.roots.push(index);
        }
        self.model.loaded = self
            .model
            .loaded
            .checked_add(counts)
            .expect("preflighted counts");
        if !node.hidden {
            self.model.visible = self
                .model
                .visible
                .checked_add(counts)
                .expect("subset of loaded counts");
        }
        self.model.nodes.push(node);
        index
    }

    fn prepare_totals(&mut self) -> Result<(), PreviewFailure> {
        let mut totals = Vec::with_capacity(self.model.nodes.len());
        for node in &self.model.nodes {
            self.control()?;
            let own = if let Some(record) = &node.record {
                PreviewCounts {
                    items: 1,
                    records: 1,
                    files: u64::from(record.kind == EntryKind::File),
                    directory_records: u64::from(record.kind == EntryKind::Directory),
                    symlinks: u64::from(record.kind == EntryKind::Symlink),
                    special: u64::from(record.kind == EntryKind::Special),
                    original_bytes: record.original_size.unwrap_or(0),
                    compressed_bytes: record.compressed_size.unwrap_or(0),
                    unknown_original_sizes: unknown(record.kind, record.original_size),
                    unknown_packed_sizes: unknown(record.kind, record.compressed_size),
                    ..PreviewCounts::default()
                }
            } else {
                PreviewCounts::inferred_directory()
            };
            totals.push(own);
        }
        for index in (0..self.model.nodes.len()).rev() {
            self.control()?;
            if let Some(parent) = self.model.nodes[index].parent {
                totals[parent] = totals[parent]
                    .checked_add(totals[index])
                    .ok_or(PreviewFailure::Limit(PreviewLimit::Totals))?;
            }
        }
        self.control()?;
        for (node, total) in self.model.nodes.iter_mut().zip(totals) {
            node.totals = Some(total);
        }
        Ok(())
    }
}

/// Whether Quick Look and the Mac workspace hide a display path by default.
/// Visibility is independent of selection, extraction and path safety.
pub fn is_hidden_archive_path(path: &str) -> bool {
    visible_archive_prefix(path).len() != path.len()
}

/// The full display path if visible, otherwise the containing folder up
/// to the first hidden component. The archive root is the empty string.
pub fn visible_archive_prefix(path: &str) -> &str {
    // `.` and `..` say where a path leads and hide nothing: an entry that
    // leaves the archive's folder is shown.
    let mut offset = 0;
    for component in path.split_inclusive('/') {
        let part = component.strip_suffix('/').unwrap_or(component);
        if (part.starts_with('.') && !matches!(part, "." | ".."))
            || (offset == 0 && part == "__MACOSX")
        {
            return &path[..offset];
        }
        offset += component.len();
    }
    path
}

fn escaped_len(value: &str) -> usize {
    value
        .chars()
        .map(|character| match character {
            '\n' | '\r' | '\t' | '\\' => 2,
            c if c.is_control()
                || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') =>
            {
                // Same spelling as escape_display: backslash-u-braces plus hex digits.
                4 + ((32 - u32::from(c).leading_zeros()).max(1) as usize).div_ceil(4)
            }
            c => c.len_utf8(),
        })
        .sum()
}

fn payload_availability(
    snapshot: &ArchiveSnapshot,
    entry: &ArchiveEntry,
) -> (PreviewPayload, Option<String>) {
    if entry.kind == EntryKind::Directory && entry.size == 0 {
        return (PreviewPayload::NoFileContent, None);
    }
    match snapshot.check_entry(EntryAccess::Preview, entry.id) {
        Ok(()) => (PreviewPayload::RequiresValidation, None),
        Err(error) => (
            PreviewPayload::Unavailable(PreviewFailure::from_archive_error(&error)),
            Some(bounded_diagnostic(&error)),
        ),
    }
}

/// `message`, cut to at most 1024 UTF-8 bytes with an ellipsis, without
/// formatting more of it than fits.
pub(super) fn bounded_diagnostic(message: &dyn std::fmt::Display) -> String {
    let mut diagnostic = BoundedDiagnostic::default();
    let _ = write!(diagnostic, "{message}");
    if diagnostic.truncated {
        diagnostic.text.push('…');
    }
    diagnostic.text
}

#[derive(Default)]
struct BoundedDiagnostic {
    text: String,
    truncated: bool,
}

impl std::fmt::Write for BoundedDiagnostic {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        const BOUND: usize = 1024 - '…'.len_utf8();
        let remaining = BOUND.saturating_sub(self.text.len());
        if text.len() <= remaining {
            self.text.push_str(text);
            return Ok(());
        }
        let end = text.floor_char_boundary(remaining);
        self.text.push_str(&text[..end]);
        self.truncated = true;
        Err(std::fmt::Error)
    }
}
