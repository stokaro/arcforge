//! One bounded worker for archive I/O and prepared views.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use arcforge_core::access::{Access, Grant};
use arcforge_core::archive::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveItem, ArchiveLimits, ArchivePassword,
    ArchiveProperties, ArchiveSnapshot, CancellationToken, ChangedName, CreateBatchProgress,
    CreateFormat, CreateOptions, CreateProgress, CreateReport, CreatedArchiveBatch, DecoderMemory,
    EditReport, EntryAccess, EntryId, EntryPreviewPayload, ExtractionLimits, ExtractionOptions,
    ExtractionPhase, ExtractionPreview, ExtractionProgress, ExtractionReport, ExtractionSelection,
    ExtractionStatus, FilenamePolicy, InputLimits, InputNames, InputPlan, InputRequest,
    IntegrityMode, ListingFormat, ListingLimits, ListingReport, ListingRequest, ModifiedTime,
    NameProvenance, NameResolution, NameState, NewFolders, NotOpened, OpenPhase, OpenProgress,
    OpenProgressSink, PasswordChange, PlanSummary, RenameTarget, ReviewPoint, Reviewed, SaveTarget,
    StagedFiles, StoredItems, StreamLimits, WorkPhase, WorkProgress, WorkProgressSink,
    WrittenNames, archive_properties, check_create_batch_options, check_creation_options,
    check_staged_files, create_archive_batch_encrypted, export_listing_with_progress,
    extract_archive_reviewed, plan_copy, plan_create_batch_with_names,
    plan_filtered_archive_inputs, plan_move, plan_named_inputs, plan_new_folder,
    plan_portable_cleanup_with_progress, plan_rename_with_edits,
    preview_entry_payload_with_progress, project_names, reinterpret,
    revalidate_archive_with_progress, save_archive_reviewed_with_progress, test_archive,
    validate_archive_comment,
};
use arcforge_core::formatted::FormattedKind;
use arcforge_core::{Edition, Level};

use super::RowKey;
use super::columns::{AUTO_SIZE_SAMPLE_ROWS, MetadataSamples};
use super::edits::{EditAction, EditHistory, FolderRelocation};
use super::folder_list::{FolderList, FolderListBuilder};
use super::new_archive::{Contents, CreationPlan};
use super::preset_use::FollowUp;

pub(super) const DESKTOP_PREVIEW_BYTES: u64 = 25 * 1024 * 1024;
pub(super) const EXTENDED_PREVIEW_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) enum PreviewLoad {
    Automatic,
    OnDemand,
}

impl PreviewLoad {
    pub fn byte_limit(self) -> u64 {
        match self {
            Self::Automatic => DESKTOP_PREVIEW_BYTES,
            Self::OnDemand => EXTENDED_PREVIEW_BYTES,
        }
    }

    /// The limits a preview of this kind reads with. An automatic preview,
    /// which the user did not ask for, keeps the short background budget;
    /// one the user asked for is bound only by the preview size limits.
    pub fn limits(self) -> ArchiveLimits {
        let base = match self {
            Self::Automatic => ArchiveLimits::default(),
            Self::OnDemand => ArchiveLimits::user_started(),
        };
        ArchiveLimits {
            max_preview_bytes: self.byte_limit(),
            max_preview_compressed_bytes: self.byte_limit() + 1024 * 1024,
            ..base
        }
    }

    /// Whether a preview of this kind reads `entry` of `snapshot`, apart
    /// from the entry's own size. A preview also rechecks a ZIP's whole
    /// directory, or decodes the files before a solid RAR entry; an
    /// automatic one starts only when that keeps to its budget, so it never
    /// ends in a limit error the user did not cause. One the user asks for
    /// reads any archive the user opened.
    pub fn permits_archive(self, snapshot: &ArchiveSnapshot, entry: EntryId) -> bool {
        matches!(self, Self::OnDemand) || snapshot.preview_within(entry, &self.limits())
    }

    /// An entry whose size is not recorded is not loaded automatically.
    pub fn permits(self, entry: &ArchiveEntry) -> bool {
        entry
            .recorded_size()
            .is_some_and(|size| size <= self.byte_limit())
            && entry
                .recorded_packed_size()
                .is_none_or(|packed| packed <= self.byte_limit() + 1024 * 1024)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Ticket {
    pub generation: u64,
    pub request: u64,
}

pub(super) use arcforge_core::settings::ListView as ViewMode;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ViewRow {
    pub entry: Option<usize>,
    pub folder: Option<usize>,
    pub depth: usize,
    pub column: Option<usize>,
    /// The rows directly in this folder, of those listed below it. A closed
    /// folder has none.
    pub enclosed: usize,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct FolderTotals {
    /// Sums of recorded values; a `*_unknown` flag says some item had none.
    pub size: u64,
    pub compressed_size: u64,
    pub entries: u64,
    pub pending_compression: bool,
    pub size_unknown: bool,
    pub packed_unknown: bool,
}

impl FolderTotals {
    /// The totals of one row from its recorded values.
    pub fn of(entry: &ArchiveEntry) -> Self {
        Self {
            size: entry.recorded_size().unwrap_or(0),
            compressed_size: entry.recorded_packed_size().unwrap_or(0),
            size_unknown: entry.recorded_size().is_none(),
            packed_unknown: entry.recorded_packed_size().is_none(),
            ..Self::default()
        }
    }

    pub fn known_size(self) -> Option<u64> {
        (!self.size_unknown).then_some(self.size)
    }

    pub fn known_packed(self) -> Option<u64> {
        (!self.pending_compression && !self.packed_unknown).then_some(self.compressed_size)
    }

    #[cfg(test)]
    pub fn add_for_test(&mut self, other: Self) {
        self.add(other).unwrap();
    }

    fn add(&mut self, other: Self) -> Result<(), ArchiveError> {
        let overflow = || ArchiveError::LimitExceeded("prepared folder totals overflow".into());
        self.pending_compression |= other.pending_compression;
        self.size_unknown |= other.size_unknown;
        self.packed_unknown |= other.packed_unknown;
        self.size = self.size.checked_add(other.size).ok_or_else(overflow)?;
        self.compressed_size = self
            .compressed_size
            .checked_add(other.compressed_size)
            .ok_or_else(overflow)?;
        self.entries = self
            .entries
            .checked_add(other.entries)
            .ok_or_else(overflow)?;
        Ok(())
    }
}

pub(super) struct PreparedDocument {
    pub source: Arc<ArchiveSnapshot>,
    pub snapshot: Arc<ArchiveSnapshot>,
    pub remember_source: bool,
    #[cfg(target_os = "macos")]
    pub hide_progress_names: bool,
    #[cfg(target_os = "macos")]
    pub share_file: Option<arcforge_core::archive::SavedArchiveFile>,
    pub recent_archive_bookmark: OnceLock<(PathBuf, arcforge_core::access::RecentArchiveBookmark)>,
    pub edits: EditHistory,
    pub renamed_count: usize,
    pub unresolved_names: usize,
    pub filename_preferences: super::filename_review::PreferenceState,
    pub totals: FolderTotals,
    pub properties: ArchiveProperties,
    /// Whether Direct Mode is offered for the archive (#102).
    pub direct_mode: arcforge_core::archive::DirectMode,
    pub folders: FolderList,
    pub folder_totals: Vec<FolderTotals>,
    /// Rows for staged copies and disk inputs. Their row indices follow the
    /// snapshot's entries. Only saved snapshot entries reach providers.
    pub staged: Vec<ArchiveEntry>,
    /// The rows staged renames and moves change, and the folders holding
    /// any staged change.
    pub changes: super::changes::Changes,
    pub metadata_samples: MetadataSamples,
    search_keys: Vec<String>,
    outline: Vec<ViewRow>,
    /// Deepest level before filtering or collapsing folders.
    pub outline_depth: usize,
    /// The memory the user agreed this document's decoders may take, after
    /// work on it stopped and named the amount; zero before. It belongs
    /// to this document and its edits, not to the next file opened.
    agreed_memory: AtomicU64,
    /// Access to the archive's folder, when the document was opened through
    /// a folder the user allowed in an earlier run. Previews and later jobs
    /// read the archive for as long as the document lives.
    grants: OnceLock<Vec<Grant>>,
}

fn displayed_sizes(edits: &EditHistory, entry: &ArchiveEntry) -> FolderTotals {
    let replacement = edits.files().replaced.get(&entry.id);
    match replacement {
        Some(input) => FolderTotals {
            size: input.size,
            pending_compression: true,
            ..FolderTotals::default()
        },
        None => FolderTotals::of(entry),
    }
}

fn staged_totals(entry: &ArchiveEntry) -> FolderTotals {
    let pending = entry.name.provenance == NameProvenance::StagedDiskInput;
    FolderTotals {
        entries: 1,
        pending_compression: pending,
        // A disk input has no packed size until it is written.
        packed_unknown: !pending && entry.recorded_packed_size().is_none(),
        ..FolderTotals::of(entry)
    }
}

/// A list row only. ZIP-only fields have no value until the entry is written.
fn staged_disk_row(path: &str, size: u64) -> ArchiveEntry {
    ArchiveEntry {
        id: EntryId::MAX,
        name: NameResolution {
            display: path.to_owned(),
            encoding: None,
            provenance: NameProvenance::StagedDiskInput,
            state: NameState::Resolved,
            diagnostics: Vec::new(),
            candidates: Vec::new(),
            selected_candidate: None,
        },
        raw_name_hex: String::new(),
        raw_extra_hex: String::new(),
        raw_comment_hex: String::new(),
        flags: 0,
        raw_local_name_hex: String::new(),
        raw_local_extra_hex: String::new(),
        local_flags: 0,
        compressed_size: 0,
        size,
        compression_method: 0,
        crc32: 0,
        kind: arcforge_core::archive::EntryKind::File,
        unix_mode: None,
        posix_permissions: None,
        is_directory: false,
        encrypted: false,
        local_header_offset: 0,
        modified: None,
        modified_time: ModifiedTime::default(),
        warnings: Vec::new(),
        // The size is the disk file's; the rest is known after the save.
        container: arcforge_core::archive::EntryFacts {
            size: Some(size),
            ..Default::default()
        },
        link: None,
    }
}

impl PreparedDocument {
    /// Count each selected record, including same-name siblings, once.
    /// Folder totals already include staged inputs and replacements.
    #[cfg(target_os = "macos")]
    pub(super) fn selected_bytes(
        &self,
        entries: &BTreeSet<EntryId>,
        folders: &BTreeSet<String>,
        staged: &BTreeSet<String>,
    ) -> Option<u64> {
        self.selected_bytes_in(entries, folders.iter().map(String::as_str), staged)
    }

    /// The caller orders directory paths so their subtrees cannot overlap
    /// any later root. Borrow even long paths while the sheet is visible.
    #[cfg(target_os = "macos")]
    pub(super) fn selected_bytes_in<'a>(
        &self,
        entries: &BTreeSet<EntryId>,
        folders: impl ExactSizeIterator<Item = &'a str>,
        staged: &BTreeSet<String>,
    ) -> Option<u64> {
        // A selected folder always ends with '/'. In lexical order its
        // entire subtree follows it, before the next disjoint selection.
        let mut roots: Vec<&str> = Vec::with_capacity(folders.len());
        let mut bytes = 0_u64;
        for path in folders {
            if roots.last().is_some_and(|root| path.starts_with(root)) {
                continue;
            }
            let index = self.folders.binary_search(path).ok()?;
            bytes = bytes.checked_add(self.folder_totals[index].known_size()?)?;
            roots.push(path);
        }
        let covered = |path: &str| {
            let index = roots.partition_point(|root| *root <= path);
            index != 0 && path.starts_with(roots[index - 1])
        };
        for &id in entries {
            let entry = self.entry(id)?;
            if !covered(&entry.name.display) {
                bytes = bytes.checked_add(displayed_sizes(&self.edits, entry).known_size()?)?;
            }
        }
        for path in staged {
            if !covered(path) {
                let index = self
                    .staged
                    .binary_search_by(|row| row.name.display.cmp(path))
                    .ok()?;
                bytes = bytes.checked_add(self.staged[index].recorded_size()?)?;
            }
        }
        Some(bytes)
    }

    /// The worker has already sorted the outline by the full display path.
    /// Duplicate records can be far apart in the user's current sort.
    #[cfg(target_os = "macos")]
    pub fn path_count(&self, path: &str) -> usize {
        let start = self
            .outline
            .partition_point(|row| super::columns::path(self, *row) < path);
        self.outline[start..].partition_point(|row| super::columns::path(self, *row) == path)
    }

    /// Sample only the leading rows of this subtree. A folder with a
    /// million entries must cost no more to paint than a small one.
    #[cfg(target_os = "macos")]
    pub fn folder_images<'a>(
        &'a self,
        folder: &'a str,
        filter: super::columns::RowFilter,
    ) -> impl Iterator<Item = &'a ArchiveEntry> {
        let start = self
            .outline
            .partition_point(|row| super::columns::path(self, *row) < folder);
        self.outline[start..]
            .iter()
            .take(64)
            .take_while(move |row| super::columns::path(self, **row).starts_with(folder))
            .filter_map(|row| self.snapshot.entries.get(row.entry?))
            .filter(move |entry| {
                !entry.is_directory
                    && filter.includes(&entry.name.display)
                    && !self.edits.files().replaced.contains_key(&entry.id)
                    && super::preview_image::has_image_name(&entry.name.display)
                    && !super::password_prompt::locked(self, entry.id)
            })
    }

    /// Central directory sizes suffice to count a conventionally named
    /// AppleDouble companion. This lookup never opens the companion payload.
    pub fn apple_double_size(&self, path: &str) -> u64 {
        if path.starts_with("__MACOSX/") {
            return 0;
        }
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        if name.starts_with("._") {
            return 0;
        }
        let parent = if parent.is_empty() {
            String::new()
        } else {
            format!("{parent}/")
        };
        let companion = format!("__MACOSX/{parent}._{name}");
        let row_path = |row: &ViewRow| match row.folder {
            Some(folder) => &self.folders[folder],
            None => row
                .entry
                .map_or("", |index| self.row_entry(index).name.display.as_str()),
        };
        let first = self
            .outline
            .partition_point(|row| row_path(row) < companion.as_str());
        let Some(row) = self
            .outline
            .get(first)
            .filter(|row| row_path(row) == companion)
        else {
            return 0;
        };
        if self
            .outline
            .get(first + 1)
            .is_some_and(|row| row_path(row) == companion)
        {
            return 0; // A duplicate name is ambiguous.
        }
        row.entry
            .map(|index| self.row_entry(index))
            .filter(|entry| matches!(entry.kind, arcforge_core::archive::EntryKind::File))
            .map_or(0, |entry| displayed_sizes(&self.edits, entry).size)
    }

    pub fn folder_has_subfolders(&self, index: usize) -> bool {
        // Full folder paths are sorted and end in a slash, so descendants
        // immediately follow their parent.
        self.folders
            .get(index + 1)
            .is_some_and(|next| next.starts_with(&self.folders[index]))
    }

    pub fn new(
        snapshot: ArchiveSnapshot,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        Self::with_edits(Arc::new(snapshot), EditHistory::default(), cancel)
    }

    pub(super) fn with_edits(
        source: Arc<ArchiveSnapshot>,
        edits: EditHistory,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        Self::with_edits_progress(source, edits, cancel, &OpenProgressSink::default())
    }

    pub(super) fn with_edits_progress(
        source: Arc<ArchiveSnapshot>,
        edits: EditHistory,
        cancel: &CancellationToken,
        progress: &OpenProgressSink,
    ) -> Result<Self, ArchiveError> {
        let snapshot = project_names(&source, edits.changes(), cancel)?;
        // Header encryption can require walking the entire provider index.
        // Resolve it once here on the worker, never on a progress frame.
        let hide_progress_names = source.names_encrypted() || source.inside_encrypted_layer();
        #[cfg(target_os = "macos")]
        let share_file = source.saved_file_for_sharing();
        let remember_source =
            !hide_progress_names && super::preferences::remember_recent_path(source.path());
        // Index the AppleDouble names here, on the worker: the Kind column
        // and the inspector ask on the interface thread, and the index of
        // a projection with staged names is its own.
        snapshot.has_apple_double();
        // Every folder of the names: their number and size have no limit,
        // and the list grows with the listing (see `FolderList`).
        let mut folders = FolderListBuilder::new(&snapshot);
        let mut search_keys = Vec::with_capacity(snapshot.entries.len());
        let mut totals = FolderTotals::default();
        let mut renamed_count = 0;
        let mut unresolved_names = 0;
        for (index, entry) in snapshot.entries.iter().enumerate() {
            check_cancel(cancel)?;
            // Report the entries already indexed for the view. Sample at
            // the same stride as the archive's entry progress.
            if index == PREPARATION_REPORT_STRIDE {
                progress.report_now(preparation_sample(index, snapshot.entries.len()));
            } else if index % PREPARATION_REPORT_STRIDE == 0 {
                progress.report(preparation_sample(index, snapshot.entries.len()));
            }
            if edits.removed.contains(&entry.id) {
                search_keys.push(String::new());
                continue;
            }
            totals.add(FolderTotals {
                entries: 1,
                ..displayed_sizes(&edits, entry)
            })?;
            renamed_count += usize::from(edits.changes().renamed.contains_key(&entry.id));
            unresolved_names +=
                usize::from(entry.name.state != arcforge_core::archive::NameState::Resolved);
            search_keys.push(entry.name.display.to_lowercase());
            if !entry.is_top_folder() {
                folders.add_entry(index, cancel)?;
            }
        }
        // The index count is complete. There is still a view to finalize,
        // which takes about as long again for a million entries.
        progress.report_now(finalizing_sample(0, snapshot.entries.len()));
        let mut staged = Vec::new();
        let mut staged_folders = Vec::new();
        for (path, &id) in &edits.files().copied {
            check_cancel(cancel)?;
            if path.ends_with('/') {
                staged_folders.push(path.clone());
                continue;
            }
            let Some(original) = snapshot.entry(id) else {
                continue;
            };
            let mut entry = original.clone();
            entry.name.display = path.to_string();
            staged.push(entry);
        }
        for (path, input) in &edits.files().added {
            check_cancel(cancel)?;
            if input.directory {
                staged_folders.push(path.clone());
            } else {
                staged.push(staged_disk_row(path, input.size));
            }
        }
        staged.sort_unstable_by(|a, b| a.name.display.cmp(&b.name.display));
        for entry in &staged {
            check_cancel(cancel)?;
            search_keys.push(entry.name.display.to_lowercase());
            totals.add(staged_totals(entry))?;
        }
        // A save writes a directory record for each staged new folder and
        // copied or added folder; the parents of staged items stay implied.
        let written_folders = edits.new_folders().len() + staged_folders.len();
        totals.add(FolderTotals {
            entries: u64::try_from(written_folders).unwrap_or(u64::MAX),
            ..FolderTotals::default()
        })?;
        // Staged new folders, copied folders and the parents of staged items
        // have rows even when empty.
        let staged_paths = staged
            .iter()
            .map(|entry| entry.name.display.as_str())
            .map(|path| &path[..path.rfind('/').map_or(0, |end| end + 1)])
            .filter(|parent| !parent.is_empty())
            .collect::<Vec<_>>();
        for folder in edits
            .new_folders()
            .iter()
            .map(|folder| &**folder)
            .chain(staged_folders.iter().map(|folder| &**folder))
            .chain(staged_paths)
        {
            folders.add_staged(folder, cancel)?;
        }
        let folders = folders.finish();
        // One accumulator per folder, rather than storing a descendant list
        // or walking every ancestor per file.
        let mut folder_totals = vec![FolderTotals::default(); folders.len()];
        for entry in &snapshot.entries {
            check_cancel(cancel)?;
            if !edits.removed.contains(&entry.id)
                && !entry.is_directory
                && let Some(folder) = nearest_folder(&folders, &entry.name.display, cancel)?
            {
                folder_totals[folder].add(FolderTotals {
                    entries: 1,
                    ..displayed_sizes(&edits, entry)
                })?;
            }
        }
        for entry in &staged {
            check_cancel(cancel)?;
            if let Some(folder) = nearest_folder(&folders, &entry.name.display, cancel)? {
                folder_totals[folder].add(staged_totals(entry))?;
            }
        }
        // Lexically sorted parents precede their children. Propagate each
        // accumulated subtree once, including implicitly represented folders.
        for index in (0..folders.len()).rev() {
            check_cancel(cancel)?;
            if let Some(parent) = nearest_folder(
                &folders,
                &folders[index][..folders[index].len() - 1],
                cancel,
            )? {
                let subtree = folder_totals[index];
                folder_totals[parent].add(subtree)?;
            }
        }
        progress.report_now(finalizing_sample(1, snapshot.entries.len()));
        let mut outline_depth = 0;
        let mut depth_of = |name: &str| {
            let depth = name.bytes().filter(|byte| *byte == b'/').count();
            outline_depth = outline_depth.max(depth);
            depth
        };
        let mut outline: Vec<_> = folders
            .iter()
            .enumerate()
            .map(|(index, folder)| ViewRow {
                column: None,
                entry: None,
                folder: Some(index),
                depth: depth_of(folder.trim_end_matches('/')),
                enclosed: 0,
            })
            .collect();
        for (index, entry) in snapshot.entries.iter().enumerate() {
            check_cancel(cancel)?;
            if edits.removed.contains(&entry.id) || entry.is_top_folder() {
                continue;
            }
            // Some formats, such as RAR, name a folder without the trailing
            // slash; its record still belongs to the folder's row.
            if entry.is_directory
                && let Ok(folder) =
                    folders.binary_search(&format!("{}/", entry.name.display.trim_end_matches('/')))
                && outline[folder].entry.is_none()
            {
                outline[folder].entry = Some(index);
                continue;
            }
            outline.push(ViewRow {
                column: None,
                entry: Some(index),
                folder: None,
                depth: depth_of(entry.name.display.trim_end_matches('/')),
                enclosed: 0,
            });
        }
        let base = snapshot.entries.len();
        for (offset, entry) in staged.iter().enumerate() {
            outline.push(ViewRow {
                column: None,
                entry: Some(base + offset),
                folder: None,
                depth: depth_of(&entry.name.display),
                enclosed: 0,
            });
        }
        // Stop asks the sort to end: each comparison then costs nothing,
        // and the result is discarded below.
        outline.sort_by(|left, right| {
            if cancel.is_cancelled() {
                return std::cmp::Ordering::Equal;
            }
            let path = |row: &ViewRow| match row.folder {
                Some(folder) => &folders[folder],
                None => {
                    let index = row.entry.expect("entry row");
                    snapshot
                        .entries
                        .get(index)
                        .unwrap_or_else(|| &staged[index - base])
                        .name
                        .display
                        .as_str()
                }
            };
            path(left)
                .cmp(path(right))
                .then_with(|| right.folder.is_some().cmp(&left.folder.is_some()))
        });
        check_cancel(cancel)?;
        progress.report_now(finalizing_sample(2, snapshot.entries.len()));
        let properties = archive_properties(&snapshot, &edits.removed, &BTreeSet::new(), cancel)?;
        let changes =
            super::changes::Changes::compute(&source, &snapshot, &edits, &staged, cancel)?;
        let mut document = Self {
            properties,
            direct_mode: source.direct_mode(),
            changes,
            source,
            snapshot,
            edits,
            renamed_count,
            unresolved_names,
            filename_preferences: super::filename_review::PreferenceState::default(),
            totals,
            folders,
            folder_totals,
            staged,
            search_keys,
            outline,
            outline_depth,
            metadata_samples: MetadataSamples::default(),
            agreed_memory: AtomicU64::new(0),
            grants: OnceLock::new(),
            remember_source,
            #[cfg(target_os = "macos")]
            hide_progress_names,
            #[cfg(target_os = "macos")]
            share_file,
            recent_archive_bookmark: OnceLock::new(),
        };
        if document.outline.len() > AUTO_SIZE_SAMPLE_ROWS {
            document.metadata_samples =
                MetadataSamples::for_rows(&document, &document.outline, cancel)?;
        }
        Ok(document)
    }

    /// Let this document's decoders take up to `bytes`, after the user
    /// agreed to the amount a refusal named. A larger amount agreed
    /// before stays.
    pub fn agree_memory(&self, bytes: Option<u64>) {
        if let Some(bytes) = bytes {
            self.agreed_memory.fetch_max(bytes, Ordering::Relaxed);
        }
    }

    /// The memory the user agreed this document's decoders may take.
    pub fn agreed_memory(&self) -> Option<u64> {
        Some(self.agreed_memory.load(Ordering::Relaxed)).filter(|&bytes| bytes > 0)
    }

    /// What decoders of work the user starts on this document may take:
    /// what is available, and what the user agreed to for it.
    pub fn decoder_memory(&self) -> DecoderMemory {
        self.agreed_memory()
            .map_or(DecoderMemory::Available, DecoderMemory::Agreed)
    }

    /// The entry a row shows: an archive entry, or a staged copy.
    pub fn row_entry(&self, index: usize) -> &ArchiveEntry {
        self.snapshot
            .entries
            .get(index)
            .unwrap_or_else(|| &self.staged[index - self.snapshot.entries.len()])
    }

    /// The path of a staged copy's row, or `None` for an archive entry.
    pub fn staged_path(&self, index: usize) -> Option<&str> {
        index
            .checked_sub(self.snapshot.entries.len())
            .map(|offset| self.staged[offset].name.display.as_str())
    }

    /// Sum visible selections from the document's precomputed folder totals.
    /// A folder covers all its descendants. Equal file names can still refer
    /// to different archive records, so individual files stay keyed by ID.
    pub(super) fn selected_totals(
        &self,
        ids: &BTreeSet<EntryId>,
        folders: &BTreeSet<String>,
        staged: &BTreeSet<String>,
    ) -> Option<FolderTotals> {
        // Keep per-frame work bounded for Select All. The extraction worker
        // handles large selections and any output-specific transformations.
        if ids.len() + folders.len() + staged.len() > 256 {
            return None;
        }
        let mut roots = folders.clone();
        for entry in ids.iter().filter_map(|&id| self.entry(id)) {
            if entry.is_directory {
                roots.insert(format!("{}/", entry.name.display.trim_end_matches('/')));
            }
        }
        let mut total = FolderTotals::default();
        let mut previous: Option<&str> = None;
        for folder in &roots {
            if previous.is_some_and(|parent| folder.starts_with(parent)) {
                continue;
            }
            previous = Some(folder);
            let index = self.folders.binary_search(folder).ok()?;
            total.add(self.folder_totals[index]).ok()?;
        }
        let covered = |path: &str| {
            !roots.is_empty()
                && path
                    .match_indices('/')
                    .any(|(i, _)| roots.contains(&path[..=i]))
        };
        for &id in ids {
            let entry = self.entry(id)?;
            if !entry.is_directory && !covered(&entry.name.display) {
                total
                    .add(FolderTotals {
                        entries: 1,
                        ..displayed_sizes(&self.edits, entry)
                    })
                    .ok()?;
            }
        }
        for path in staged {
            if !covered(path) {
                let index = self
                    .staged
                    .binary_search_by(|entry| entry.name.display.cmp(path))
                    .ok()?;
                total.add(staged_totals(&self.staged[index])).ok()?;
            }
        }
        Some(total)
    }

    /// The staged files that a deletion of `ids`, `folders` and the staged
    /// rows `paths` keeps: a staged item inside a deleted folder goes with it.
    pub(super) fn files_outside(
        &self,
        ids: &BTreeSet<EntryId>,
        folders: &BTreeSet<String>,
        paths: &BTreeSet<String>,
    ) -> StagedFiles {
        let mut deleted = folders.clone();
        deleted.extend(
            ids.iter()
                .filter_map(|id| self.entry(*id))
                .filter(|entry| entry.is_directory)
                .map(|entry| format!("{}/", entry.name.display.trim_end_matches('/'))),
        );
        let kept = |path: &str| {
            !paths.contains(path)
                && !path
                    .match_indices('/')
                    .any(|(offset, _)| deleted.contains(&path[..=offset]))
        };
        let mut files = self.edits.files().clone();
        files.copied.retain(|path, _| kept(path));
        files.added.retain(|path, _| kept(path));
        files
    }

    /// Lists can select a directory record by ID. Extraction expands
    /// that record in the same way as a folder selected in the outline.
    #[cfg(target_os = "macos")]
    pub(super) fn extraction_folder(&self, id: EntryId) -> Option<&str> {
        let entry = self.entry(id)?;
        if !entry.is_directory {
            return None;
        }
        let name = &entry.name.display;
        let normalized;
        let path = if name.ends_with('/') && !name.ends_with("//") {
            name
        } else {
            normalized = format!("{}/", name.trim_end_matches('/'));
            &normalized
        };
        let index = self.folders.binary_search(path).ok()?;
        Some(&self.folders[index])
    }

    #[cfg(target_os = "macos")]
    pub(super) fn only_folders(&self) -> bool {
        let totals = &self.properties.archive;
        totals.records > 0 && totals.records == totals.directories
    }

    pub fn entry(&self, id: EntryId) -> Option<&ArchiveEntry> {
        if self.edits.removed.contains(&id) {
            return None;
        }
        self.snapshot.entry(id)
    }

    pub fn progress_entry(&self, id: EntryId) -> Option<&ArchiveEntry> {
        #[cfg(target_os = "macos")]
        if self.hide_progress_names {
            return None;
        }
        self.entry(id)
    }

    pub fn filter(
        &self,
        query: &str,
        folder: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Vec<usize>, ArchiveError> {
        let query = query.to_lowercase();
        let mut rows = Vec::new();
        for (index, entry) in self.snapshot.entries.iter().enumerate() {
            check_cancel(cancel)?;
            if !self.edits.removed.contains(&entry.id)
                && !entry.is_top_folder()
                && folder.is_none_or(|prefix| entry.name.display.starts_with(prefix))
                && self.search_keys[index].contains(&query)
            {
                rows.push(index);
            }
        }
        let base = self.snapshot.entries.len();
        for (offset, entry) in self.staged.iter().enumerate() {
            check_cancel(cancel)?;
            if folder.is_none_or(|prefix| entry.name.display.starts_with(prefix))
                && self.search_keys[base + offset].contains(&query)
            {
                rows.push(base + offset);
            }
        }
        Ok(rows)
    }

    pub(super) fn expand_selection(
        &self,
        mut ids: BTreeSet<EntryId>,
        mut folders: BTreeSet<String>,
        cancel: &CancellationToken,
    ) -> Result<BTreeSet<EntryId>, ArchiveError> {
        for &id in &ids {
            check_cancel(cancel)?;
            let entry = self.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
            if entry.is_directory {
                folders.insert(format!("{}/", entry.name.display.trim_end_matches('/')));
            }
        }
        if !folders.is_empty() {
            for entry in &self.snapshot.entries {
                check_cancel(cancel)?;
                if !self.edits.removed.contains(&entry.id)
                    && entry
                        .name
                        .display
                        .match_indices('/')
                        .any(|(offset, _)| folders.contains(&entry.name.display[..=offset]))
                {
                    ids.insert(entry.id);
                }
            }
        }
        Ok(ids)
    }

    /// The staged new folders that a deletion of `ids` and `folders` keeps:
    /// a new folder inside, or equal to, a deleted folder goes with it.
    pub(super) fn new_folders_outside(
        &self,
        ids: &BTreeSet<EntryId>,
        folders: &BTreeSet<String>,
    ) -> NewFolders {
        let mut deleted = folders.clone();
        deleted.extend(
            ids.iter()
                .filter_map(|id| self.entry(*id))
                .filter(|entry| entry.is_directory)
                .map(|entry| format!("{}/", entry.name.display.trim_end_matches('/'))),
        );
        self.edits
            .new_folders()
            .iter()
            .filter(|folder| {
                !folder
                    .match_indices('/')
                    .any(|(offset, _)| deleted.contains(&folder[..=offset]))
            })
            .cloned()
            .collect()
    }

    #[cfg(test)]
    pub fn view_rows(
        &self,
        query: &str,
        folder: Option<&str>,
        mode: ViewMode,
        expanded: &BTreeSet<String>,
        cancel: &CancellationToken,
    ) -> Result<Vec<ViewRow>, ArchiveError> {
        self.view_rows_with(
            query,
            folder,
            mode,
            expanded,
            super::columns::Order::default().filter(false),
            cancel,
        )
    }

    /// Whether any row shows a staged change: a rename, move, copy or new
    /// folder.
    pub fn has_row_changes(&self) -> bool {
        !self.changes.entries.is_empty()
            || !self.changes.folders.is_empty()
            || !self.edits.new_folders().is_empty()
            || !self.edits.files().is_empty()
    }

    /// Whether the next save changes this row's item: a staged copy, or an
    /// entry the user renamed or moved.
    pub fn row_changed(&self, index: usize) -> bool {
        self.snapshot.entries.get(index).is_none_or(|entry| {
            self.changes.entries.contains_key(&entry.id)
                || self.edits.files().replaced.contains_key(&entry.id)
        })
    }

    /// The rows for a query and folder. With `changed_only`, only rows the
    /// next save changes and the folders above them, all expanded.
    pub fn view_rows_with(
        &self,
        query: &str,
        folder: Option<&str>,
        mode: ViewMode,
        expanded: &BTreeSet<String>,
        filter: super::columns::RowFilter,
        cancel: &CancellationToken,
    ) -> Result<Vec<ViewRow>, ArchiveError> {
        #[cfg(target_os = "macos")]
        let filter = filter.for_document(self);
        let changed_only = filter.changed_only;
        if mode == ViewMode::Columns && query.is_empty() && !changed_only {
            return self.column_rows(folder, filter, cancel);
        }
        let mut matches = self.filter(query, folder, cancel)?;
        // Exclude hidden matches before building the visible ancestor tree.
        // A search for a hidden file must not return an empty parent.
        #[cfg(target_os = "macos")]
        {
            matches.retain(|&index| {
                !cancel.is_cancelled() && filter.includes(&self.row_entry(index).name.display)
            });
            check_cancel(cancel)?;
        }
        if changed_only {
            matches.retain(|&index| self.row_changed(index));
        }
        // Staged directory records and their parents still appear in the list.
        // The changes filter also shows moved and renamed folders. One folder
        // can qualify through both its staged record and a move.
        let lowered = query.to_lowercase();
        let mut new_folders = Vec::new();
        let mut seen_folders = BTreeSet::new();
        let copied_folders = self
            .edits
            .files()
            .copied
            .keys()
            .filter(|path| path.ends_with('/'))
            .map(|path| &**path);
        let added_folders = self
            .edits
            .files()
            .added
            .iter()
            .filter(|(_, input)| input.directory)
            .map(|(path, _)| &**path);
        let moved_folders = self
            .changes
            .folders
            .keys()
            .filter(|_| changed_only)
            .map(String::as_str);
        for new_folder in self
            .edits
            .new_folders()
            .iter()
            .map(|path| &**path)
            .chain(copied_folders)
            .chain(added_folders)
            .chain(moved_folders)
        {
            check_cancel(cancel)?;
            if filter.includes(new_folder)
                && folder
                    .is_none_or(|prefix| new_folder.starts_with(prefix) && new_folder != prefix)
                && new_folder.to_lowercase().contains(&lowered)
                && let Ok(index) = self.folders.binary_search(new_folder)
                && seen_folders.insert(index)
            {
                new_folders.push((new_folder, index));
            }
        }
        if matches!(mode, ViewMode::List | ViewMode::FlatList) {
            return Ok(matches
                .into_iter()
                .map(|entry| ViewRow {
                    column: None,
                    entry: Some(entry),
                    folder: None,
                    depth: 0,
                    enclosed: 0,
                })
                .chain(new_folders.into_iter().map(|(_, index)| ViewRow {
                    column: None,
                    entry: None,
                    folder: Some(index),
                    depth: 0,
                    enclosed: 0,
                }))
                .collect());
        }
        let mut entries = vec![false; self.snapshot.entries.len() + self.staged.len()];
        let mut folders = vec![false; self.folders.len()];
        for (new_folder, _) in new_folders {
            for (offset, _) in new_folder.match_indices('/') {
                if let Ok(index) = self.folders.binary_search(&new_folder[..=offset]) {
                    folders[index] = true;
                }
            }
        }
        for index in matches {
            entries[index] = true;
            let name = &self.row_entry(index).name.display;
            for (offset, character) in name.char_indices() {
                if character == '/'
                    && let Ok(folder) = self.folders.binary_search(&name[..=offset])
                {
                    folders[folder] = true;
                }
            }
        }
        let base_depth = folder.map_or(0, |path| path.bytes().filter(|byte| *byte == b'/').count());
        let mut visible: Vec<ViewRow> = Vec::new();
        // The folder rows around the next row, from the outside in.
        let mut around: Vec<usize> = Vec::new();
        for row in &self.outline {
            check_cancel(cancel)?;
            let path = match row.folder {
                Some(index) if folders[index] => &self.folders[index],
                Some(_) => continue,
                None if row.entry.is_some_and(|entry| entries[entry]) => self
                    .row_entry(row.entry.expect("entry row"))
                    .name
                    .display
                    .as_str(),
                None => continue,
            };
            if folder.is_some_and(|prefix| !path.starts_with(prefix) || path == prefix) {
                continue;
            }
            let collapsed = mode != ViewMode::Icons
                && query.is_empty()
                && !changed_only
                && path.char_indices().any(|(offset, character)| {
                    if character != '/' || offset + 1 == path.len() {
                        return false;
                    }
                    let prefix = &path[..=offset];
                    if folder.is_some_and(|base| prefix.len() <= base.len()) {
                        return false;
                    }
                    self.folders.binary_search(prefix).is_ok() && !expanded.contains(prefix)
                });
            let depth = row.depth.saturating_sub(base_depth);
            let visible_in_grid =
                mode != ViewMode::Icons || !query.is_empty() || changed_only || depth == 0;
            if !collapsed && visible_in_grid {
                while around
                    .last()
                    .is_some_and(|&row| visible[row].depth >= depth)
                {
                    around.pop();
                }
                if let Some(&folder) = around.last() {
                    visible[folder].enclosed += 1;
                }
                if row.folder.is_some() {
                    around.push(visible.len());
                }
                visible.push(ViewRow { depth, ..*row });
            }
        }
        Ok(visible)
    }

    fn column_rows(
        &self,
        folder: Option<&str>,
        filter: super::columns::RowFilter,
        cancel: &CancellationToken,
    ) -> Result<Vec<ViewRow>, ArchiveError> {
        let lanes = archive_columns(folder);
        let mut rows = vec![Vec::new(); lanes.len()];
        for row in &self.outline {
            check_cancel(cancel)?;
            let path = row.folder.map_or_else(
                || {
                    self.row_entry(row.entry.expect("prepared entry row"))
                        .name
                        .display
                        .as_str()
                },
                |index| &self.folders[index],
            );
            let parent = path
                .trim_end_matches('/')
                .rfind('/')
                .map_or("", |position| &path[..=position]);
            if filter.includes(path)
                && let Ok(column) = lanes.binary_search(&parent)
            {
                rows[column].push(ViewRow {
                    column: Some(column),
                    depth: 0,
                    ..*row
                });
            }
        }
        Ok(rows.into_iter().flatten().collect())
    }
}

/// Keep the current folder and its nearest ancestors available even in a
/// deep archive. Older ancestors are reachable through the archive path bar.
pub(super) fn archive_columns(folder: Option<&str>) -> Vec<&str> {
    let path = folder.unwrap_or_default();
    let mut lanes: Vec<_> = path
        .rmatch_indices('/')
        .take(31)
        .map(|(index, _)| &path[..=index])
        .collect();
    lanes.push("");
    lanes.reverse();
    lanes
}

/// Rows as core targets, with the folders among them.
fn targets<'a>(
    document: &'a PreparedDocument,
    keys: &'a [RowKey],
) -> Result<(Vec<RenameTarget<'a>>, Vec<&'a str>), ArchiveError> {
    let mut folders = Vec::new();
    let targets = keys
        .iter()
        .map(|key| match key {
            RowKey::Entry(id) => {
                let entry = document
                    .entry(*id)
                    .ok_or(ArchiveError::EntryNotFound(*id))?;
                if entry.is_directory {
                    folders.push(entry.name.display.as_str());
                }
                Ok(RenameTarget::Entry(*id))
            }
            RowKey::Folder(path) => {
                folders.push(path.as_str());
                Ok(RenameTarget::Folder(path))
            }
            RowKey::Staged(path) => Ok(RenameTarget::Staged(path)),
        })
        .collect::<Result<Vec<_>, ArchiveError>>()?;
    Ok((targets, folders))
}

fn nearest_folder(
    folders: &FolderList,
    name: &str,
    cancel: &CancellationToken,
) -> Result<Option<usize>, ArchiveError> {
    for (offset, _) in name.rmatch_indices('/') {
        check_cancel(cancel)?;
        if let Ok(index) = folders.binary_search(&name[..=offset]) {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

pub(super) fn check_cancel(cancel: &CancellationToken) -> Result<(), ArchiveError> {
    if cancel.is_cancelled() {
        Err(ArchiveError::Cancelled)
    } else {
        Ok(())
    }
}

const TEXT_ROW_COLUMNS: usize = 200;
const TEXT_ROW_CHECKPOINT: usize = 256;

/// Byte offsets into the verified UTF-8 payload. Seeking to any visible row
/// scans at most one checkpoint interval, even for files with many short lines.
pub(super) struct PreviewText {
    checkpoints: Vec<usize>,
    rows: usize,
}

impl PreviewText {
    fn new(text: &str, cancel: &CancellationToken) -> Result<Self, ArchiveError> {
        let mut rows = 0;
        let mut checkpoints = Vec::new();
        let mut scan = TextRows(Some(text.as_bytes()));
        while let Some(remaining) = scan.0 {
            if rows % TEXT_ROW_CHECKPOINT == 0 {
                check_cancel(cancel)?;
                checkpoints.push(text.len() - remaining.len());
            }
            scan.next();
            rows += 1;
        }
        Ok(Self { checkpoints, rows })
    }

    pub fn len(&self) -> usize {
        self.rows
    }

    pub fn range<'a>(&self, text: &'a [u8], range: Range<usize>) -> impl Iterator<Item = &'a str> {
        let offset = self.checkpoints.get(range.start / TEXT_ROW_CHECKPOINT);
        TextRows(offset.map(|&offset| &text[offset..]))
            .skip(range.start % TEXT_ROW_CHECKPOINT)
            .take(range.len())
    }
}

/// Each slice ends at a newline or the next UTF-8 character after a full row.
struct TextRows<'a>(Option<&'a [u8]>);

impl<'a> Iterator for TextRows<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        let remaining = self.0.take()?;
        let mut columns = 0;
        for (index, &byte) in remaining.iter().enumerate() {
            if byte == b'\n' || (byte & 0b1100_0000 != 0b1000_0000 && columns == TEXT_ROW_COLUMNS) {
                self.0 = Some(&remaining[index + usize::from(byte == b'\n')..]);
                return std::str::from_utf8(&remaining[..index]).ok();
            }
            columns += usize::from(byte & 0b1100_0000 != 0b1000_0000);
        }
        std::str::from_utf8(remaining).ok()
    }
}

pub(super) struct PreparedPreview {
    pub preview: EntryPreviewPayload,
    pub text_rows: Option<PreviewText>,
    pub syntax_rows: Vec<Vec<super::preview_syntax::Span>>,
    /// The Rendered view of an HTML or Markdown entry (#330).
    pub formatted: Option<Arc<arcforge_core::formatted::FormattedDocument>>,
    pub image: Option<Arc<egui::ColorImage>>,
    #[cfg(target_os = "macos")]
    pub image_dimensions: Option<[u32; 2]>,
    pub pdf: bool,
    #[cfg(target_os = "macos")]
    pub rich_text: bool,
    pub image_error: Option<String>,
    /// What the image does not show, because the file is damaged.
    pub image_note: Option<String>,
}

impl PreparedPreview {
    pub(super) fn new(
        preview: EntryPreviewPayload,
        name: Option<&str>,
        image_decoder: Option<super::PreviewImageDecoder>,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        check_cancel(cancel)?;
        let pdf = super::preview_pdf::recognizes(&preview.bytes);
        #[cfg(target_os = "macos")]
        let rich_text = preview.crc32_verified
            && name
                .is_some_and(|name| super::quick_look::recognizes_rich_text(name, &preview.bytes));
        let decoded = super::preview_image::decode(&preview.bytes, name, image_decoder, cancel);
        let (image, image_note, image_error) = match decoded {
            Some(Ok(decoded)) => (Some(decoded.image), decoded.note, None),
            Some(Err(error)) => (None, None, Some(error)),
            None => (None, None, None),
        };
        // Some image decoders may finish their bounded work before we discard the result.
        check_cancel(cancel)?;
        #[cfg(target_os = "macos")]
        let image_dimensions = image
            .as_ref()
            .and_then(|_| super::preview_image::recorded_dimensions(&preview.bytes, name, cancel));
        let text = preview.text();
        let text_rows = text
            .map(|text| PreviewText::new(text, cancel))
            .transpose()?;
        let syntax_rows = match (name, text) {
            (Some(name), Some(text)) => super::preview_syntax::highlight(
                name,
                text,
                TextRows(Some(text.as_bytes())),
                cancel,
            ),
            _ => Vec::new(),
        };
        check_cancel(cancel)?;
        // The Rendered view reads the same bytes as the Text view. A byte
        // order mark is not part of the document.
        let formatted = match (name.and_then(FormattedKind::for_name), text) {
            (Some(kind), Some(text)) => Some(Arc::new(arcforge_core::formatted::parse(
                kind,
                text.strip_prefix('\u{feff}').unwrap_or(text),
                cancel,
            )?)),
            _ => None,
        };
        Ok(Self {
            preview,
            text_rows,
            syntax_rows,
            formatted,
            image,
            #[cfg(target_os = "macos")]
            image_dimensions,
            pdf,
            #[cfg(target_os = "macos")]
            rich_text,
            image_error,
            image_note,
        })
    }

    pub fn hex_row_count(&self) -> usize {
        self.preview.bytes.len().div_ceil(16)
    }

    pub fn hex_row(&self, index: usize) -> String {
        let mut row = String::with_capacity(75);
        if let Some(bytes) = self.preview.bytes.chunks(16).nth(index) {
            write_hex_row(&mut row, index, bytes);
        }
        row
    }
}

pub(super) fn format_preview_hex(
    bytes: &[u8],
    cancel: &CancellationToken,
) -> Result<String, ArchiveError> {
    let mut result = String::with_capacity(bytes.len().div_ceil(16) * 76);
    for (index, row) in bytes.chunks(16).enumerate() {
        if index % 256 == 0 {
            check_cancel(cancel)?;
        }
        if index != 0 {
            result.push('\n');
        }
        write_hex_row(&mut result, index, row);
    }
    check_cancel(cancel)?;
    Ok(result)
}

pub(super) fn write_hex_row(output: &mut String, index: usize, bytes: &[u8]) {
    write_hex_row_at(output, index as u64 * 16, bytes);
}

pub(super) fn write_hex_row_at(output: &mut String, offset: u64, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    write!(output, "{offset:08x}  ").expect("writing to a String");
    for &byte in bytes {
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 15)]));
        output.push(' ');
    }
    output.extend(std::iter::repeat_n(' ', 3 * (16 - bytes.len()) + 1));
    output.extend(bytes.iter().map(|byte| {
        if (0x20..=0x7e).contains(byte) {
            char::from(*byte)
        } else {
            '.'
        }
    }));
}

/// Where a background save publishes the verified archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum SaveDestination {
    /// Save over the opened archive.
    ReplaceSource,
    /// A name returned by the native Save panel. A replacement still needs
    /// approval for the actual target after the stage has been verified.
    Chosen(PathBuf),
    /// A name that must not exist yet. Only tests and the capture harness
    /// request it; the desktop always goes through the Save panel.
    #[cfg_attr(not(any(test, feature = "native-capture")), allow(dead_code))]
    NewFile(PathBuf),
}

pub(super) enum Task {
    #[cfg(target_os = "macos")]
    CheckRecent(PathBuf),
    ReviewConversion(super::conversion::Request),
    ConvertArchive(super::conversion::Request),
    PlanCleanup {
        document: Arc<PreparedDocument>,
    },
    PlanCreation {
        sources: Vec<PathBuf>,
        /// Plan Separate Outputs of this type rather than one output.
        separate: Option<arcforge_core::archive::BatchOutput>,
        /// Plan for a RAR archive or a stream, which has no write limits,
        /// rather than for a ZIP.
        unlimited: bool,
        /// What the format can hold: a ZIP or TAR has links, and some formats
        /// refuse a name or an empty folder.
        stored: StoredItems,
        /// Which of the files go in, with what Git ignores left out or not.
        filter: Option<arcforge_core::archive::FilterRules>,
        gitignore: bool,
        /// Decorates the names of separate outputs.
        name_pattern: Option<arcforge_core::archive::preset::NamePattern>,
        /// Files that an archive could not read. Each is tried again.
        unread: Vec<PathBuf>,
    },
    CheckCreation {
        inputs: CreationPlan,
        options: CreateOptions,
        /// Whether the archive will be written with a password.
        encrypted: bool,
        /// Where it goes.
        place: Option<Box<super::new_archive::PlaceCheck>>,
    },
    Create {
        inputs: CreationPlan,
        destination: PathBuf,
        options: CreateOptions,
        /// The password for a new RAR archive, shared with New Archive.
        /// The answers and the password together: the job refuses when one
        /// asks for more than the other has.
        protection: super::new_archive::Protection,
        mode: ViewMode,
        /// What follows once it is written (#64).
        after: Option<FollowUp>,
    },
    Filenames(super::filename_review::FilenameTask),
    PlanInputs {
        document: Arc<PreparedDocument>,
        target: super::add_inputs::AddTarget,
        sources: Vec<PathBuf>,
        check_archive_drop: bool,
        /// The clipboard key of rows another ArcForge window named on the
        /// clipboard; they replace `sources` once that window prepared
        /// them (#55).
        named: Option<String>,
    },
    /// Extract the rows of a Cut or Copy into their transfer folder, for
    /// other windows and applications (#55).
    PrepareTransfer {
        document: Arc<PreparedDocument>,
        selection: ExtractionSelection,
        folders: BTreeSet<String>,
        outgoing: Arc<arcforge_core::archive::temporary::Outgoing>,
        /// The archive paths the clipboard names.
        items: Vec<String>,
    },
    ListingDetails {
        document: Arc<PreparedDocument>,
        rows: Vec<ViewRow>,
        selected: BTreeSet<EntryId>,
        folders: BTreeSet<String>,
        filter: String,
        folder: Option<String>,
    },
    /// Find the messages in the selected entries and folders (#1043).
    PrepareMessages {
        document: Arc<PreparedDocument>,
        selected: BTreeSet<EntryId>,
        folders: BTreeSet<String>,
    },
    ExportMessages {
        document: Arc<PreparedDocument>,
        files: Arc<arcforge_core::archive::MessageFiles>,
        target: super::message_export::Target,
    },
    ExportListing {
        document: Arc<PreparedDocument>,
        request: ListingRequest,
        format: ListingFormat,
        destination: PathBuf,
    },
    Open {
        path: PathBuf,
        policy: FilenamePolicy,
        preferences: Option<PathBuf>,
        how: OpenAs,
        /// The view the first rows are built for.
        mode: ViewMode,
        /// The password for a file whose list of entries is encrypted, or
        /// the session's own for Revert.
        password: Option<ArchivePassword>,
        /// The interpretation the user chose in the alert about a file
        /// that can be read in more than one way (#53), by its ID.
        open_as: Option<String>,
        /// Files the user chose in an open panel for names the archive
        /// needs beside it, such as a volume of a set (#84), by the name
        /// as the file system has it.
        sidecars: Vec<(std::ffi::OsString, PathBuf)>,
        /// The memory the user agreed the decoders may take, after an
        /// open of the same file stopped and named it. The document that
        /// opens keeps the agreement; no other file has it.
        memory: Option<u64>,
    },
    /// Open an entry of `parent` as an archive in the same window (#54):
    /// a private copy of the entry, detected and opened as a file is.
    OpenNested {
        parent: Arc<PreparedDocument>,
        entry: arcforge_core::archive::nesting::NestedEntry,
        preferences: Option<PathBuf>,
        mode: ViewMode,
        /// The folder of the child to show first: where Forward left it.
        folder: Option<String>,
        /// A password typed for the child; otherwise the parent's is tried.
        password: Option<ArchivePassword>,
        /// The memory the user agreed the child's decoders may take, after
        /// its open stopped and named it. The copy takes what the user
        /// agreed to for the parent.
        child_memory: Option<u64>,
        /// A copy of the entry that was made for another program. The child
        /// is read from it, and the entry is not decoded again (#1057).
        copied: Option<super::open_choice::HeldCopy>,
    },
    /// Give the document's session a password. Checking it derives a key,
    /// which takes a noticeable moment, so it runs here.
    Unlock {
        document: Arc<PreparedDocument>,
        password: ArchivePassword,
        entry: Option<EntryId>,
        before_extraction: bool,
    },
    Reinterpret {
        document: Arc<PreparedDocument>,
        policy: FilenamePolicy,
        query: String,
        mode: ViewMode,
    },
    Filter {
        document: Arc<PreparedDocument>,
        query: String,
        folder: Option<String>,
        mode: ViewMode,
        expanded: BTreeSet<String>,
        /// Show only the rows the next save changes.
        changed_only: bool,
        /// Find the rows of what a filter takes (#47).
        select: Option<Arc<super::filter_preview::Preview>>,
    },
    Preview {
        document: Arc<PreparedDocument>,
        entry: EntryId,
        load: PreviewLoad,
        image_decoder: Option<super::PreviewImageDecoder>,
    },
    PreviewPage {
        document: Arc<PreparedDocument>,
        entry: EntryId,
        source: Option<Arc<arcforge_core::archive::EntryPreviewRange>>,
        offset: u64,
    },
    PreviewImage {
        document: Arc<PreparedDocument>,
        source: Arc<arcforge_core::archive::EntryPreviewRange>,
        raster: uturis_picture::Format,
    },
    #[cfg(target_os = "macos")]
    PreviewSystemPdf {
        document: Arc<PreparedDocument>,
        source: Arc<arcforge_core::archive::EntryPreviewRange>,
        title: String,
        allows_preview: fn(&Path, usize) -> bool,
    },
    OpenFile {
        document: Arc<PreparedDocument>,
        entry: EntryId,
        /// Shared with the window, which repeats the job with it after a
        /// question about memory.
        handoff: Arc<super::open_file::Handoff>,
        confirm_decrypted: bool,
        session: Arc<arcforge_core::archive::temporary::Session>,
        origin: arcforge_core::archive::temporary::CopyOrigin,
    },
    /// Give a copy that was looked at to the program the user chose (#1057).
    HandOver {
        copy: super::open_choice::HeldCopy,
        handoff: Arc<super::open_file::Handoff>,
    },
    Edit {
        document: Arc<PreparedDocument>,
        action: EditAction,
        query: String,
        folder: Option<String>,
        mode: ViewMode,
        expanded: BTreeSet<String>,
        changed_only: bool,
    },
    Save {
        document: Arc<PreparedDocument>,
        destination: SaveDestination,
        enclosing: Option<Box<super::nested::NestedSaveParent>>,
        /// A comment typed in the inspector but not yet staged; the save
        /// writes it so pressing Save does not lose the text.
        comment: Option<String>,
        /// The view the saved copy's rows are built for.
        mode: ViewMode,
        /// A shorter review deadline for the native capture fixture.
        review_timeout: Option<std::time::Duration>,
        /// The user has not been told yet what a change can do to the app
        /// that the archive belongs to.
        warn_of_change: bool,
    },
    Extract {
        document: Arc<PreparedDocument>,
        selection: ExtractionSelection,
        folders: BTreeSet<String>,
        destination: PathBuf,
        options: ExtractionOptions,
        /// Ask what to do with the macOS metadata once some is found,
        /// instead of the choice in `options` (#1108).
        ask_mac_metadata: bool,
        /// Of the selection only what this takes.
        filter: Option<super::ExtractionFilter>,
        /// What follows once everything is extracted (#64).
        after: Option<FollowUp>,
    },
    /// Test the saved archive, or compute SHA-256 for one saved member.
    Integrity {
        document: Arc<PreparedDocument>,
        hash_entry: Option<EntryId>,
    },
    #[cfg(target_os = "macos")]
    CheckTestSelection {
        document: Arc<PreparedDocument>,
        entries: Arc<[EntryId]>,
    },
    /// Open and test an archive no window has open: one dropped on Test in
    /// the Drop Bar (#103). Nothing is written, and an archive that needs a
    /// password ends with that error rather than a question.
    TestFile {
        path: PathBuf,
    },
    /// Check or rebuild a RAR volume set from its recovery volumes, or
    /// repair a RAR from its recovery record (#83).
    Recovery(super::recovery::RecoveryTask),
    /// Check an existing folder for the outputs of an extraction without
    /// writing, to list the items that need a choice.
    PreviewExtraction {
        document: Arc<PreparedDocument>,
        selection: ExtractionSelection,
        folders: BTreeSet<String>,
        destination: PathBuf,
        options: ExtractionOptions,
        ask_mac_metadata: bool,
        filter: Option<super::ExtractionFilter>,
        after: Option<FollowUp>,
        #[cfg(feature = "native-capture")]
        capture_checkpoint: Option<Arc<super::native_capture::DestinationCheck>>,
    },
}

impl Task {
    /// Whether the job opens an archive and writes nothing the user keeps:
    /// a canceled one can end by itself while the next one runs.
    fn opens(&self) -> bool {
        matches!(self, Self::Open { .. } | Self::OpenNested { .. })
    }

    fn reads_paged_preview(&self) -> bool {
        match self {
            Self::PreviewPage { .. } | Self::PreviewImage { .. } => true,
            #[cfg(target_os = "macos")]
            Self::PreviewSystemPdf { .. } => true,
            _ => false,
        }
    }

    /// The files and folders outside the archive that the job reads or
    /// writes, for the access it holds while it runs. An open document has
    /// its own.
    fn paths(&self) -> Vec<&Path> {
        fn inputs(plan: &InputPlan) -> impl Iterator<Item = &Path> {
            plan.items.iter().filter_map(|item| item.source.as_deref())
        }
        let mut paths: Vec<&Path> = Vec::new();
        match self {
            Self::ReviewConversion(request) | Self::ConvertArchive(request) => {
                paths.push(&request.destination);
            }
            Self::PlanCreation { sources, .. } | Self::PlanInputs { sources, .. } => {
                paths.extend(sources.iter().map(PathBuf::as_path));
            }
            Self::CheckCreation { inputs: plan, .. } => plan.for_each(&mut |plan| {
                paths.extend(inputs(plan));
            }),
            Self::Create {
                inputs: plan,
                destination,
                after,
                ..
            } => {
                paths.push(destination);
                plan.for_each(&mut |plan| paths.extend(inputs(plan)));
                paths.extend(after.iter().flat_map(FollowUp::paths));
            }
            Self::ExportListing { destination, .. } => paths.push(destination),
            #[cfg(target_os = "macos")]
            Self::CheckRecent(path) => paths.push(path),
            Self::ExportMessages { target, .. } => paths.push(target.path()),
            Self::Open { path, sidecars, .. } => {
                paths.push(path);
                paths.extend(sidecars.iter().map(|(_, path)| path.as_path()));
            }
            Self::Save {
                document,
                destination,
                ..
            } => {
                let files = document.edits.files();
                paths.push(match destination {
                    SaveDestination::ReplaceSource => document.source.path(),
                    SaveDestination::Chosen(path) | SaveDestination::NewFile(path) => path,
                });
                paths.extend(
                    (files.added.values().chain(files.replaced.values()))
                        .map(|input| input.source.as_path()),
                );
            }
            Self::Extract {
                destination, after, ..
            }
            | Self::PreviewExtraction {
                destination, after, ..
            } => {
                paths.push(destination);
                paths.extend(after.iter().flat_map(FollowUp::paths));
            }
            Self::Recovery(task) => paths.extend(task.paths()),
            Self::TestFile { path } => paths.push(path),
            // Their files are the document's, or in ArcForge's own folders.
            Self::PlanCleanup { .. }
            | Self::Filenames(_)
            | Self::ListingDetails { .. }
            | Self::PrepareMessages { .. }
            | Self::OpenNested { .. }
            | Self::Unlock { .. }
            | Self::Reinterpret { .. }
            | Self::Filter { .. }
            | Self::Preview { .. }
            | Self::PreviewPage { .. }
            | Self::PreviewImage { .. }
            | Self::OpenFile { .. }
            | Self::HandOver { .. }
            | Self::Edit { .. }
            | Self::PrepareTransfer { .. }
            | Self::Integrity { .. } => {}
            #[cfg(target_os = "macos")]
            Self::PreviewSystemPdf { .. } | Self::CheckTestSelection { .. } => {}
        }
        paths
    }
}

pub(super) struct Request {
    pub ticket: Ticket,
    /// The edition of the app that asks, which limits what the job may do and which
    /// files it opens. The job keeps it when the level changes meanwhile.
    pub edition: Edition,
    pub order: super::columns::Order,
    pub cancel: CancellationToken,
    pub task: Task,
    pub zip_write_profile: arcforge_core::settings::ZipWriteProfile,
}

/// What a `Task::Open` is for, which decides how a failure is reported.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum OpenAs {
    /// A file the user opened: a failure says why, from its content.
    Document,
    /// Revert to Saved or choose a missing input. Failure keeps the document and edits.
    Reload,
    /// Scan for Entries: read the entries from their local headers.
    Scan,
}

pub(super) enum Completed {
    Conversion(Box<super::conversion::Completed>),
    CleanupPlanned(arcforge_core::archive::PortableCleanupPlan),
    CreationPlanned(CreationPlan, PlanSummary, Box<Contents>),
    CreationChecked(super::new_archive::PlaceFindings),
    CreatedBatch(CreatedArchiveBatch),
    Created {
        report: CreateReport,
        /// The file that opens the archive.
        path: PathBuf,
        mode: ViewMode,
        /// Or why the archive, which is there, is not open.
        view: Result<(Arc<PreparedDocument>, Vec<ViewRow>), NotOpened>,
    },
    /// The file did not open; why, found from its content.
    OpenFailed(Box<super::open_failure::OpenFailed>),
    /// An entry opened as an archive inside its parent (#54).
    NestedOpened {
        document: Arc<PreparedDocument>,
        rows: Vec<ViewRow>,
        entry: arcforge_core::archive::nesting::NestedEntry,
        folder: Option<String>,
        mode: ViewMode,
    },
    /// The session took the password.
    Unlocked,
    Filenames(super::filename_review::FilenameCompleted),
    DroppedArchive(PathBuf),
    #[cfg(target_os = "macos")]
    CheckedRecent {
        path: PathBuf,
        missing: bool,
    },
    InputsPlanned {
        plan: InputPlan,
        summary: PlanSummary,
        sync_source: Option<PathBuf>,
        write_profile: arcforge_core::settings::ZipWriteProfile,
        /// Items of other windows' transfers among the inputs (#55).
        transfer: Option<super::file_transfer::TransferIn>,
    },
    /// The clipboard named nothing a paste can take.
    NothingToPaste,
    /// The rows of a transfer, extracted.
    TransferPrepared(TransferItems),
    ListingDetails(Box<super::listing::PreparedListing>),
    ListingExported(ListingReport),
    MessagesPrepared(Arc<arcforge_core::archive::MessageFiles>),
    MessagesExported(Box<arcforge_core::archive::MessageExportReport>),
    Document {
        document: Arc<PreparedDocument>,
        rows: Vec<ViewRow>,
        query: String,
        mode: ViewMode,
    },
    Filter {
        rows: Vec<ViewRow>,
        query: String,
        folder: Option<String>,
        mode: ViewMode,
        expanded: BTreeSet<String>,
        changed_only: bool,
        marked: Option<super::filter_preview::Marked>,
    },
    Preview(PreparedPreview),
    PreviewPage(super::range_preview::Page),
    PreviewImage {
        source: Arc<arcforge_core::archive::EntryPreviewRange>,
        image: Result<super::preview_image::Decoded, String>,
    },
    #[cfg(target_os = "macos")]
    PreviewSystemPdf {
        source: Arc<arcforge_core::archive::EntryPreviewRange>,
        file: super::QuickLookFile,
    },
    /// The editor copy was saved again before the approved version was pinned.
    EditorFileChanged,
    /// The copy, and the application it went to (see `Handoff::run`).
    OpenedFile(
        arcforge_core::archive::temporary::TemporaryCopy,
        super::open_file::OpenedIn,
    ),
    /// A file that no program gets without a choice (#1057), with the copy
    /// that its contents were read from. No copy when the archive has them
    /// where they can be read.
    LookedAt {
        entry: EntryId,
        copy: Option<arcforge_core::archive::temporary::TemporaryCopy>,
        found: super::open_choice::Found,
    },
    Extraction(Box<ExtractionReport>),
    ExtractionPreview(Box<ExtractionPreview>),
    Tested(Box<arcforge_core::archive::TestReport>),
    #[cfg(target_os = "macos")]
    TestSelection(Arc<[EntryId]>),
    Recovery(super::recovery::RecoveryCompleted),
    Edited {
        document: Arc<PreparedDocument>,
        rows: Vec<ViewRow>,
        folder: Option<String>,
        expanded: BTreeSet<String>,
        relocation: Option<FolderRelocation>,
        /// The folder a New Folder step added, to select and name.
        created: Option<String>,
        /// The rows a paste or drop of copies added, to select.
        copies: Vec<RowKey>,
        /// New paths of staged rows that the edit moved or renamed.
        staged_moves: Vec<(String, String)>,
        /// Whether the rows show only changes; off once nothing is left.
        changed_only: bool,
    },
    Saved {
        report: EditReport,
        nested: bool,
        /// Retain native units even if preparing the saved document fails.
        path: PathBuf,
        view: Result<(Arc<PreparedDocument>, Vec<ViewRow>), ArchiveError>,
    },
}

impl Completed {
    /// The document the job opened or changed.
    fn document(&self) -> Option<&Arc<PreparedDocument>> {
        use super::filename_review::FilenameCompleted;
        match self {
            Self::Document { document, .. }
            | Self::NestedOpened { document, .. }
            | Self::Edited { document, .. }
            | Self::Filenames(
                FilenameCompleted::Applied { document, .. } | FilenameCompleted::Forgot(document),
            )
            | Self::Created {
                view: Ok((document, _)),
                ..
            }
            | Self::Saved {
                view: Ok((document, _)),
                ..
            } => Some(document),
            _ => None,
        }
    }
}

fn sort_completed(
    completed: &mut Completed,
    task: &Task,
    order: super::columns::Order,
    cancel: &CancellationToken,
) {
    use super::filename_review::FilenameCompleted;
    let (document, rows) = match completed {
        Completed::Document { document, rows, .. }
        | Completed::NestedOpened { document, rows, .. }
        | Completed::Edited { document, rows, .. }
        | Completed::Filenames(FilenameCompleted::Applied { document, rows, .. }) => {
            (document, rows)
        }
        Completed::Created {
            view: Ok((document, rows)),
            ..
        }
        | Completed::Saved {
            view: Ok((document, rows)),
            nested: false,
            ..
        } => {
            // These operations have already published their filesystem
            // result. A late cancellation must still deliver its sorted view.
            super::columns::sort_rows(document, rows, order, &CancellationToken::new());
            return;
        }
        Completed::Filter { rows, .. } => {
            let Task::Filter { document, .. } = task else {
                return;
            };
            super::columns::sort_rows(document, rows, order, cancel);
            return;
        }
        _ => return,
    };
    super::columns::sort_rows(document, rows, order, cancel);
}

pub(super) struct Reply {
    pub ticket: Ticket,
    pub result: Result<Completed, ArchiveError>,
}

pub(super) struct ProgressReply {
    pub ticket: Ticket,
    pub progress: JobProgress,
}

pub(super) struct OpeningRows {
    pub snapshot: Weak<ArchiveSnapshot>,
    pub indexed: usize,
}

pub(super) enum JobProgress {
    Conversion(arcforge_core::archive::ConversionProgress),
    Extraction(ExtractionProgress),
    Creation(CreateProgress),
    CreationBatch(CreateBatchProgress),
    SaveReview(Box<super::save_review::Request>),
    /// An extraction holds its decoder open until this review is answered.
    ExtractionReview(Box<super::held_extraction::Request>),
    /// How far opening or reopening an archive has come.
    Open(OpenProgress, Option<OpeningRows>),
    /// Bytes read for an explicit preview, including decoder work to reach it.
    Preview(OpenProgress),
    /// How far user-started work over the opened archive has come, such
    /// as a filename review or a listing export. `action` names it for
    /// the status line, as in "Exporting the listing".
    Work {
        action: &'static str,
        progress: WorkProgress,
    },
    /// How far a check, rebuild or repair with RAR recovery data has come,
    /// in MiB.
    Recovery(WorkProgress),
}

/// Where a job reports progress. A reader that a library keeps may hold it,
/// so it is shared and thread-safe.
pub(super) type ReportProgress = Arc<dyn Fn(JobProgress) + Send + Sync>;

/// A sink for an open's progress that reports through the job's channel.
pub(super) fn open_progress(progress: &ReportProgress) -> OpenProgressSink {
    open_progress_of(progress, None, None)
}

pub(super) fn preparation_sample(done: usize, total: usize) -> OpenProgress {
    OpenProgress::entries(OpenPhase::Preparing, done as u64, Some(total as u64))
}

const PREPARATION_REPORT_STRIDE: usize = 1024;

/// The steps of a view after its entries are indexed: the folders' totals,
/// the outline, and the properties with the changes. The rows are the last,
/// and the document follows them.
const FINALIZING_STEPS: u64 = 4;

fn finalizing_sample(done: u64, total: usize) -> OpenProgress {
    OpenProgress {
        steps: done,
        total_steps: Some(FINALIZING_STEPS),
        ..preparation_sample(total, total)
    }
}

/// The same for the open of `path`, which a capture may hold.
fn open_progress_of(
    progress: &ReportProgress,
    path: Option<&Path>,
    opening_snapshot: Option<Arc<OnceLock<Weak<ArchiveSnapshot>>>>,
) -> OpenProgressSink {
    let progress = Arc::clone(progress);
    #[cfg(any(test, feature = "native-capture"))]
    let hold = path.and_then(open_hold::armed);
    #[cfg(not(any(test, feature = "native-capture")))]
    let _ = path;
    OpenProgressSink::new(move |sample| {
        // Every report carries the entire available prefix. The latest-report
        // slot can skip an intermediate count without losing any rows.
        let rows = opening_snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.get())
            .filter(|_| {
                sample.phase == OpenPhase::Preparing
                    && sample.entries != 0
                    && sample
                        .total_entries
                        .is_some_and(|total| total > PREPARATION_REPORT_STRIDE as u64)
            })
            .map(|snapshot| OpeningRows {
                indexed: usize::try_from(sample.entries).unwrap_or(usize::MAX),
                snapshot: snapshot.clone(),
            });
        progress(JobProgress::Open(sample, rows));
        #[cfg(any(test, feature = "native-capture"))]
        if let Some(hold) = &hold {
            hold.after(&sample);
        }
    })
}

/// Maintainer captures and tests only: pause an open after an intermediate
/// report from its search, its list preparation or the copy of an archive
/// inside another. The window shows the worker's own progress while the
/// capture runs. A test also holds an open at its first report, where it
/// stays through a cancellation, as in a read that does not return.
#[cfg(any(test, feature = "native-capture"))]
#[allow(dead_code, reason = "captures and tests hold different phases")]
pub(crate) mod open_hold {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Condvar, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use arcforge_core::archive::{OpenPhase, OpenProgress};

    /// The longest an open waits for its capture, so a failed run ends.
    const LONGEST: Duration = Duration::from_secs(120);

    /// The holds the next opens of these files take.
    static ARMED: Mutex<Vec<(PathBuf, Arc<Hold>)>> = Mutex::new(Vec::new());

    #[derive(Default)]
    pub(crate) struct Hold {
        state: Mutex<State>,
        changed: Condvar,
        phase: Phase,
    }

    /// The phase whose intermediate report a hold waits after.
    #[derive(Clone, Copy, Default, Eq, PartialEq)]
    enum Phase {
        #[default]
        Search,
        Preparation,
        Copy,
        Decoded,
        First,
    }

    #[derive(Default)]
    struct State {
        held: Option<OpenProgress>,
        released: bool,
    }

    /// Hold the next open of `path` after its first report of the search
    /// with some bytes scanned.
    pub(crate) fn arm(path: &Path) -> Arc<Hold> {
        arm_for(path, Phase::Search)
    }

    /// Hold the next open of `path` at its first report.
    pub(crate) fn arm_first(path: &Path) -> Arc<Hold> {
        arm_for(path, Phase::First)
    }

    /// Hold the next open of the compressed archive at `path` after a report
    /// with some bytes decoded (#564).
    pub(crate) fn arm_decoded(path: &Path) -> Arc<Hold> {
        arm_for(path, Phase::Decoded)
    }

    /// Hold a real intermediate entry count during list preparation.
    pub(crate) fn arm_preparation(path: &Path) -> Arc<Hold> {
        arm_for(path, Phase::Preparation)
    }

    /// Hold the next open of the entry `name` of the file at `path` as an
    /// archive (#54) after the copy's first report with some bytes copied.
    pub(crate) fn arm_copy(path: &Path, name: &str) -> Arc<Hold> {
        arm_for(&entry_key(path, name), Phase::Copy)
    }

    /// The key a hold on the entry `name` of the file at `path` takes.
    pub(super) fn entry_key(path: &Path, name: &str) -> PathBuf {
        path.join(name)
    }

    fn arm_for(path: &Path, phase: Phase) -> Arc<Hold> {
        let hold = Arc::new(Hold {
            phase,
            ..Hold::default()
        });
        let mut armed = ARMED.lock().unwrap_or_else(PoisonError::into_inner);
        armed.retain(|(armed, _)| armed != path);
        armed.push((path.to_path_buf(), Arc::clone(&hold)));
        hold
    }

    pub(super) fn armed(path: &Path) -> Option<Arc<Hold>> {
        let mut armed = ARMED.lock().unwrap_or_else(PoisonError::into_inner);
        let index = armed.iter().position(|(armed, _)| armed == path)?;
        Some(armed.swap_remove(index).1)
    }

    impl Hold {
        /// The report the open waits after, once it waits.
        pub(crate) fn held(&self) -> Option<OpenProgress> {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .held
        }

        /// Let the open go on, now and for every later report.
        pub(crate) fn release(&self) {
            self.state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .released = true;
            self.changed.notify_all();
        }

        pub(super) fn after(&self, sample: &OpenProgress) {
            if self.phase == Phase::First {
                self.wait(sample);
                return;
            }
            let preparation = self.phase == Phase::Preparation;
            let (done, total) = match (sample.phase, self.phase) {
                (OpenPhase::Preparing, Phase::Preparation) => {
                    (sample.entries, sample.total_entries)
                }
                (OpenPhase::Detecting, Phase::Search) | (OpenPhase::Copying, Phase::Copy) => {
                    (sample.bytes, sample.total_bytes)
                }
                (OpenPhase::Reading, Phase::Decoded) if sample.decoded_bytes != 0 => {
                    (sample.bytes, sample.total_bytes)
                }
                (OpenPhase::Reading, Phase::Decoded) => (0, sample.total_bytes),
                _ => return,
            };
            if done == 0 && !preparation {
                let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                if state.released || state.held.is_some() {
                    return;
                }
                // The next report passes the sink's 100 ms pace, so the one
                // held shows bytes scanned or copied rather than none.
                drop(state);
                std::thread::sleep(Duration::from_millis(150));
                return;
            }
            if (1..total.unwrap_or(0)).contains(&done) {
                self.wait(sample);
            }
        }

        fn wait(&self, sample: &OpenProgress) {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.released || state.held.is_some() {
                return;
            }
            state.held = Some(*sample);
            let until = Instant::now() + LONGEST;
            while !state.released {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                state = self
                    .changed
                    .wait_timeout(state, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
    }
}

/// A sink for the progress of user-started work named `action`, which
/// reports through the job's channel.
pub(super) fn work_progress(progress: &ReportProgress, action: &'static str) -> WorkProgressSink {
    let progress = Arc::clone(progress);
    WorkProgressSink::new(move |sample| {
        progress(JobProgress::Work {
            action,
            progress: sample,
        })
    })
}

/// Status-line actions of the user-started work that reports progress.
/// Each matches the status the job starts with.
pub(super) const CLEANUP_ACTION: &str = "Checking metadata artifacts";
pub(super) const EXPORT_ACTION: &str = "Exporting archive listing";
/// A save names its steps after this: checking, writing and verifying.
pub(super) const SAVE_ACTION: &str = "Saving the archive";

/// Allow two canceled opens or one canceled paged preview alongside the
/// current request, with independent limits for the two sets of reads.
const MAX_OPEN_READS: usize = 3;
const MAX_PREVIEW_READS: usize = 2;

/// A test opens this name to see what a panic in a job does.
#[cfg(test)]
const PANICS: &str = "panics.test";

#[cfg(test)]
fn asked_to_panic(request: &Request) -> bool {
    request
        .task
        .paths()
        .iter()
        .any(|path| path.ends_with(PANICS))
}

/// These reads have no user-visible output until their reply is accepted.
/// Each can keep a decoder and a private copy if a system call stalls.
struct ReadJobs {
    context: egui::Context,
    access: Access,
    outcome: SyncSender<Reply>,
    replies: Receiver<Reply>,
    thread_name: &'static str,
    limit: usize,
    running: Arc<AtomicUsize>,
    waiting: Option<Request>,
}

impl ReadJobs {
    fn new(
        context: egui::Context,
        access: Access,
        thread_name: &'static str,
        limit: usize,
    ) -> Self {
        let (outcome, replies) = mpsc::sync_channel(1);
        Self {
            context,
            access,
            outcome,
            replies,
            thread_name,
            limit,
            running: Arc::default(),
            waiting: None,
        }
    }

    fn running(&self) -> usize {
        self.running.load(Ordering::Acquire)
    }

    /// The caller canceled the previous request. Keep the newest request
    /// until a slot is free if the canceled workers are still ending.
    fn start(
        &mut self,
        request: Request,
        progress: &Arc<Mutex<Option<ProgressReply>>>,
    ) -> Result<(), ArchiveError> {
        if self.running() >= self.limit {
            self.waiting = Some(request);
            return Ok(());
        }
        let report = reporter(&request, progress, &self.context);
        let (context, outcome) = (self.context.clone(), self.outcome.clone());
        let access = self.access.clone();
        let running = Arc::clone(&self.running);
        running.fetch_add(1, Ordering::AcqRel);
        let started = std::thread::Builder::new()
            .name(self.thread_name.into())
            .spawn(move || {
                let ticket = request.ticket;
                // The window waits for the reply, so a panic sends one too.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    #[cfg(test)]
                    assert!(!asked_to_panic(&request), "a test asked for it");
                    complete(&request, &report, &access)
                }))
                .unwrap_or_else(|_| Err(ArchiveError::Io(super::queue::LOST.into())));
                drop(request);
                // A worker waiting to deliver a result still uses a slot.
                let _ = outcome.send(Reply { ticket, result });
                running.fetch_sub(1, Ordering::AcqRel);
                context.request_repaint();
            });
        if let Err(error) = started {
            self.running.fetch_sub(1, Ordering::AcqRel);
            return Err(error.into());
        }
        Ok(())
    }
}

fn preview_progress(report: &ReportProgress, _path: Option<&Path>) -> OpenProgressSink {
    let report = Arc::clone(report);
    #[cfg(test)]
    let hold = _path.and_then(open_hold::armed);
    OpenProgressSink::new(move |sample| {
        report(JobProgress::Preview(sample));
        #[cfg(test)]
        if let Some(hold) = &hold {
            hold.after(&sample);
        }
    })
}

/// Where the job of `request` reports its progress: the slot that holds the
/// latest report. A canceled open may report until it ends, beside the one
/// that replaced it, so its reports are dropped.
pub(super) fn reporter(
    request: &Request,
    progress: &Arc<Mutex<Option<ProgressReply>>>,
    context: &egui::Context,
) -> ReportProgress {
    let (progress, context) = (Arc::clone(progress), context.clone());
    let ticket = request.ticket;
    let preview =
        matches!(request.task, Task::Preview { .. }) || request.task.reads_paged_preview();
    let discard_on_cancel = (request.task.opens() || preview).then(|| request.cancel.clone());
    Arc::new(move |sample| {
        if let Ok(mut latest) = progress.lock() {
            if discard_on_cancel
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
            {
                return;
            }
            *latest = Some(ProgressReply {
                ticket,
                progress: sample,
            });
        }
        context.request_repaint();
    })
}

/// Run a job, sort the rows it built and find those of a filter in them.
/// The job holds access to its files through cleanup. A document it opens
/// holds its own access to the archive.
pub(super) fn complete(
    request: &Request,
    report: &ReportProgress,
    access: &Access,
) -> Result<Completed, ArchiveError> {
    let _recent = match &request.task {
        Task::Open { path, .. } => access.hold_recent_archive(path),
        #[cfg(target_os = "macos")]
        Task::CheckRecent(path) => access.hold_recent_archive(path),
        _ => None,
    };
    let _held = if access.is_sandboxed() {
        access.hold(request.task.paths())
    } else {
        Vec::new()
    };
    let opened_file = match &request.task {
        Task::Open {
            path,
            how: OpenAs::Document,
            ..
        } if access.is_sandboxed() => {
            arcforge_core::archive::source::HostFile::open_selected(path).ok()
        }
        _ => None,
    };
    let mut result = execute(request, report);
    if access.is_sandboxed()
        && let Ok(completed) = &mut result
    {
        if let Some(document) = completed.document() {
            let mut grants = access.hold([document.source.path()]);
            if document.remember_source {
                let bookmark = match (&*completed, &request.task) {
                    (
                        Completed::Saved { nested: false, .. },
                        Task::Save {
                            destination,
                            document: original,
                            ..
                        },
                    ) => {
                        let selected = match destination {
                            SaveDestination::ReplaceSource => original.source.path(),
                            SaveDestination::Chosen(path) | SaveDestination::NewFile(path) => path,
                        };
                        let selected = if super::preferences::remember_recent_path(selected) {
                            selected
                        } else {
                            document.source.path()
                        };
                        access
                            .renew_recent_archive_after_save(&document.source, selected)
                            .map(|(path, bookmark, grant)| {
                                grants.push(grant);
                                (path, bookmark)
                            })
                    }
                    _ => opened_file
                        .as_ref()
                        .and_then(|file| access.make_recent_archive_bookmark(file))
                        .map(|bookmark| (document.snapshot.path().to_owned(), bookmark)),
                };
                if let Some(bookmark) = bookmark {
                    let _ = document.recent_archive_bookmark.set(bookmark);
                }
            }
            let _ = document.grants.set(grants);
        }
        if let Completed::OpenFailed(failed) = completed {
            failed.find_refused(access);
        }
    }
    if let Ok(completed) = &mut result
        && request.order.active()
    {
        sort_completed(completed, &request.task, request.order, &request.cancel);
    }
    // The first row to select is known once the rows are in order.
    if let Ok(Completed::Filter { rows, marked, .. }) = &mut result
        && let Task::Filter {
            select: Some(taken),
            ..
        } = &request.task
    {
        *marked = taken.mark(rows, &request.cancel);
    }
    result
}

pub(super) struct Worker {
    requests: SyncSender<Request>,
    replies: Receiver<Reply>,
    /// Tests without threads receive both kinds as shared-worker requests.
    opener: Option<ReadJobs>,
    previews: Option<ReadJobs>,
    pending: Option<Request>,
    cancellation: Option<CancellationToken>,
    // Filesystem outcomes must be delivered even when cancellation is requested.
    exclusive: Option<Ticket>,
    progress: Arc<Mutex<Option<ProgressReply>>>,
}

impl Worker {
    #[cfg(test)]
    pub(super) fn test_channels() -> (Self, Receiver<Request>, SyncSender<Reply>) {
        let (requests, incoming) = mpsc::sync_channel(1);
        let (outgoing, replies) = mpsc::sync_channel(1);
        (
            Self {
                requests,
                replies,
                opener: None,
                previews: None,
                pending: None,
                cancellation: None,
                exclusive: None,
                progress: Arc::default(),
            },
            incoming,
            outgoing,
        )
    }

    pub fn new(context: egui::Context, access: Access) -> std::io::Result<Self> {
        let (requests, incoming) = mpsc::sync_channel::<Request>(1);
        let (outgoing, replies) = mpsc::sync_channel(1);
        let progress = Arc::<Mutex<Option<ProgressReply>>>::default();
        let worker_progress = progress.clone();
        let opener = ReadJobs::new(
            context.clone(),
            access.clone(),
            "arcforge-open",
            MAX_OPEN_READS,
        );
        let previews = ReadJobs::new(
            context.clone(),
            access.clone(),
            "arcforge-paged-preview",
            MAX_PREVIEW_READS,
        );
        let thread = std::thread::Builder::new()
            .name("arcforge-archive".into())
            .spawn(move || {
                while let Ok(request) = incoming.recv() {
                    let report = reporter(&request, &worker_progress, &context);
                    // A panic ends this thread. The window sees that the channel
                    // is closed, says it, and starts another worker.
                    #[cfg(test)]
                    assert!(!asked_to_panic(&request), "a test asked for it");
                    let result = complete(&request, &report, &access);
                    if outgoing
                        .send(Reply {
                            ticket: request.ticket,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                    context.request_repaint();
                }
            })?;
        // Closing the channels and cancelling stops the worker without blocking a UI frame.
        drop(thread);
        Ok(Self {
            requests,
            replies,
            opener: Some(opener),
            previews: Some(previews),
            pending: None,
            cancellation: None,
            exclusive: None,
            progress,
        })
    }

    pub fn submit(&mut self, request: Request) -> Result<(), ArchiveError> {
        if self.exclusive.is_some() {
            return Err(ArchiveError::Unsupported(
                "wait for the current file operation before starting another operation".into(),
            ));
        }
        self.cancel();
        if matches!(
            &request.task,
            Task::Extract { .. }
                | Task::PreviewExtraction { .. }
                | Task::Save { .. }
                | Task::Create { .. }
                | Task::ReviewConversion(_)
                | Task::ConvertArchive(_)
                | Task::OpenFile { .. }
                | Task::HandOver { .. }
                | Task::Integrity { .. }
                | Task::TestFile { .. }
                | Task::Recovery(_)
                | Task::ExportMessages { .. }
        ) || matches!(
            &request.task,
            Task::Filenames(task) if task.exclusive()
        ) {
            self.exclusive = Some(request.ticket);
        }
        self.cancellation = Some(request.cancel.clone());
        if request.task.opens()
            && let Some(opener) = &mut self.opener
        {
            return opener.start(request, &self.progress);
        }
        if request.task.reads_paged_preview()
            && let Some(previews) = &mut self.previews
        {
            return previews.start(request, &self.progress);
        }
        self.submit_shared(request)
    }

    fn submit_shared(&mut self, request: Request) -> Result<(), ArchiveError> {
        // Keep the shared worker's ordering for exclusive operations.
        if self.exclusive == Some(request.ticket)
            && let Some(previews) = &self.previews
        {
            if previews.running() != 0 {
                self.pending = Some(request);
                return Ok(());
            }
            // Every preview is canceled before starting exclusive work.
            // Drop old reply leases before the shared worker can begin.
            previews.replies.try_iter().for_each(drop);
        }
        match self.requests.try_send(request) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(request)) => {
                self.pending = Some(request);
                Ok(())
            }
            Err(TrySendError::Disconnected(_)) => {
                self.exclusive = None;
                Err(ArchiveError::Io("archive worker stopped".into()))
            }
        }
    }

    pub fn poll(&mut self) -> Result<Vec<Reply>, ArchiveError> {
        let mut replies = Vec::new();
        loop {
            match self.replies.try_recv() {
                Ok(reply) => {
                    if self.exclusive == Some(reply.ticket) {
                        self.exclusive = None;
                    }
                    replies.push(reply);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    return Err(ArchiveError::Io("archive worker stopped".into()));
                }
            }
        }
        for (jobs, accept_replies) in [
            (&mut self.opener, true),
            (&mut self.previews, self.exclusive.is_none()),
        ] {
            if let Some(jobs) = jobs {
                replies.extend(jobs.replies.try_iter().filter(|_| accept_replies));
                if let Some(request) = jobs.waiting.take() {
                    jobs.start(request, &self.progress)?;
                }
            }
        }
        if let Some(request) = self.pending.take() {
            self.submit_shared(request)?;
        }
        Ok(replies)
    }

    pub fn cancel(&mut self) {
        if let Some(cancel) = self.cancellation.take() {
            cancel.cancel();
        }
        if let Some(pending) = &self.pending {
            pending.cancel.cancel();
        }
        for jobs in [&mut self.opener, &mut self.previews].into_iter().flatten() {
            jobs.waiting = None;
        }
        // A cancelled file operation still needs its terminal result.
        if self.exclusive.is_none() {
            self.pending = None;
        }
    }

    #[cfg(test)]
    pub fn opens_running(&self) -> usize {
        self.opener.as_ref().map_or(0, ReadJobs::running)
    }

    /// Whether the current open waits for canceled ones to end.
    pub fn open_waits(&self) -> bool {
        self.opener
            .as_ref()
            .is_some_and(|opener| opener.waiting.is_some())
    }

    #[cfg(test)]
    pub fn preview_waits(&self) -> bool {
        self.previews
            .as_ref()
            .is_some_and(|jobs| jobs.waiting.is_some())
    }

    pub fn take_progress(&self) -> Option<ProgressReply> {
        self.progress.try_lock().ok()?.take()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// What a nested open needs from its task.
struct NestedOpen<'a> {
    filter: super::columns::RowFilter,
    level: Level,
    parent: &'a Arc<PreparedDocument>,
    entry: &'a arcforge_core::archive::nesting::NestedEntry,
    preferences: Option<&'a std::path::Path>,
    mode: ViewMode,
    folder: Option<&'a str>,
    password: Option<&'a ArchivePassword>,
    child_memory: Option<u64>,
    copied: Option<arcforge_core::archive::temporary::TemporaryCopy>,
}

/// Open an entry of the parent as an archive (#54). The user started it
/// and can stop it, so it has no size, read, depth or time limit; it
/// reports the copy and the open as one open's progress. A failure other
/// than a cancellation is a reply of its own, with why the copy did not
/// open, so the parent stays as it was.
fn open_nested(
    open: &NestedOpen<'_>,
    cancel: &CancellationToken,
    progress: &ReportProgress,
) -> Result<Completed, ArchiveError> {
    // The copy reads the entry with the parent's decoders, so the memory
    // the user agreed to for the parent holds for it, as for its
    // extraction. The child's own open is a file's open: it takes only
    // what the user agreed to for the child, and otherwise asks.
    let mut limits = ArchiveLimits::user_started();
    limits.decoder_memory = open
        .child_memory
        .map_or(DecoderMemory::Available, DecoderMemory::Agreed);
    // One traversal for this open, with the chain's cancellation; a retry
    // after a password or a choice is a job of its own, as for a file.
    let budget = arcforge_core::archive::source::TraversalBudget::new(
        arcforge_core::archive::source::TraversalLimits::default(),
        cancel,
    );
    let policy = FilenamePolicy::default();
    #[cfg(any(test, feature = "native-capture"))]
    let held = open_hold::entry_key(open.parent.source.path(), &open.entry.name);
    #[cfg(any(test, feature = "native-capture"))]
    let sink = open_progress_of(progress, Some(&held), None);
    #[cfg(not(any(test, feature = "native-capture")))]
    let sink = open_progress(progress);
    // The password the parent took is tried first, as the CLI does.
    let inherited = open.parent.source.password_for_reopen();
    let mut request = arcforge_core::archive::source::OpenRequest::new(&policy, &limits, &budget);
    request.open_as = open.entry.open_as.as_deref();
    request.level = open.level;
    request.password = open.password.or(inherited.as_ref());
    request.copy_memory = Some(open.parent.decoder_memory());
    request.copied = open.copied.as_ref();
    request.progress = sink.clone();
    let opened = arcforge_core::archive::builtin_registry().open_nested_diagnosed(
        &open.parent.source,
        open.entry.entry_id,
        &request,
    );
    let snapshot = match opened {
        Ok(snapshot) => snapshot,
        // A stopped job, or a parent that changed on disk, is no reason
        // about the entry: the window says so as for any job.
        Err(failure)
            if matches!(
                failure.error,
                ArchiveError::Cancelled | ArchiveError::SourceChanged
            ) =>
        {
            return Err(failure.error);
        }
        Err(failure) => {
            return Ok(Completed::OpenFailed(Box::new(
                super::open_failure::OpenFailed::nested(
                    open.parent,
                    open.entry.clone(),
                    *failure,
                    open.password.map(ArchivePassword::share),
                ),
            )));
        }
    };
    let document = super::filename_review::load_preferences(
        snapshot.for_nested_editing(),
        open.preferences,
        cancel,
        &sink,
        None,
    )?;
    document.agree_memory(open.child_memory);
    let document = Arc::new(document);
    // A folder Forward left that the reopened child no longer has shows
    // its root.
    let folder = open
        .folder
        .filter(|folder| {
            open.filter.includes(folder) && document.folders.binary_search(folder).is_ok()
        })
        .map(str::to_owned);
    sink.report_now(finalizing_sample(3, document.snapshot.entries.len()));
    let rows = document.view_rows_with(
        "",
        folder.as_deref(),
        open.mode,
        &BTreeSet::new(),
        open.filter,
        cancel,
    )?;
    Ok(Completed::NestedOpened {
        document,
        rows,
        entry: open.entry.clone(),
        folder,
        mode: open.mode,
    })
}

pub(super) fn execute(
    request: &Request,
    progress: &ReportProgress,
) -> Result<Completed, ArchiveError> {
    check_cancel(&request.cancel)?;
    super::edition::check(request.edition, &request.task)?;
    let write_limits = request.zip_write_profile.limits();
    let result = match &request.task {
        #[cfg(target_os = "macos")]
        Task::CheckRecent(path) => {
            // Only a missing path is a moved-file question. A refused
            // grant must still go through the ordinary access request.
            let missing = matches!(path.try_exists(), Ok(false));
            check_cancel(&request.cancel)?;
            return Ok(Completed::CheckedRecent {
                path: path.clone(),
                missing,
            });
        }
        Task::ReviewConversion(conversion) => {
            return super::conversion::review(conversion, &write_limits, &request.cancel)
                .map(|report| Completed::Conversion(Box::new(report)));
        }
        Task::ConvertArchive(conversion) => {
            return super::conversion::write(conversion, &write_limits, &request.cancel, progress)
                .map(|report| Completed::Conversion(Box::new(report)));
        }
        // The user asked for the review and can stop it: it has no entry,
        // read or time limit.
        Task::PlanCleanup { document } => plan_portable_cleanup_with_progress(
            &document.source,
            document.edits.changes(),
            &StreamLimits::user_started(),
            &request.cancel,
            &work_progress(progress, CLEANUP_ACTION),
        )
        .map(Completed::CleanupPlanned),
        Task::PlanCreation {
            sources,
            separate,
            unlimited,
            stored,
            filter,
            gitignore,
            name_pattern,
            unread,
        } => {
            let filter = super::preset_use::input_filter(filter.as_ref(), *gitignore)?;
            let filter = filter.as_ref();
            let input_limits = if *unlimited {
                InputLimits::from(&StreamLimits::user_started())
            } else {
                InputLimits::from(&write_limits)
            };
            let unread: BTreeMap<_, _> = unread
                .iter()
                .filter_map(|path| {
                    Some((path.clone(), std::fs::File::open(path).err()?.to_string()))
                })
                .collect();
            let (plan, summary) = if let Some(output) = *separate {
                let batch = plan_create_batch_with_names(
                    sources,
                    output,
                    name_pattern.as_ref(),
                    filter,
                    &input_limits,
                    &request.cancel,
                )?
                .leaving_out(&unread);
                let mut summary = PlanSummary::default();
                for archive in batch.archives() {
                    summary.added += archive.summary.added;
                    summary.skipped += archive.summary.skipped;
                    summary.problems += archive.summary.problems;
                    summary.bytes += archive.summary.bytes;
                }
                (CreationPlan::Separate(Arc::new(batch)), summary)
            } else {
                let inputs =
                    plan_filtered_archive_inputs(sources, filter, &input_limits, &request.cancel)?
                        .for_formats_with(*stored)
                        .leaving_out(&unread);
                let summary = inputs.preview().summary();
                (CreationPlan::Combined(Arc::new(inputs)), summary)
            };
            // Only a ZIP has write limits.
            let contents = Contents::of(&plan, sources, !*unlimited, &request.cancel)?;
            Ok(Completed::CreationPlanned(
                plan,
                summary,
                Box::new(contents),
            ))
        }
        Task::CheckCreation {
            inputs,
            options,
            encrypted,
            place,
        } => {
            // The ZIP write profile covers a ZIP only: another format has no
            // limits here.
            let creation_limits = match options.format {
                CreateFormat::Zip => &write_limits,
                _ => &StreamLimits::user_started(),
            };
            match inputs {
                CreationPlan::Combined(inputs) => check_creation_options(
                    inputs,
                    options,
                    *encrypted,
                    creation_limits,
                    &request.cancel,
                ),
                CreationPlan::Separate(batch) => check_create_batch_options(
                    batch,
                    options,
                    *encrypted,
                    creation_limits,
                    &request.cancel,
                ),
            }?;
            let found = place.as_ref().map(|place| place.run(&request.cancel));
            Ok(Completed::CreationChecked(
                found.transpose()?.unwrap_or_default(),
            ))
        }
        Task::Create {
            inputs,
            destination,
            options,
            protection,
            mode,
            after,
        } => {
            let encryption = protection.encryption()?;
            // The ZIP write profile covers a ZIP only: another format has no
            // limits here.
            let creation_limits = match options.format {
                CreateFormat::Zip => &write_limits,
                _ => &StreamLimits::user_started(),
            };
            let inputs = match inputs {
                CreationPlan::Combined(inputs) => inputs,
                CreationPlan::Separate(batch) => {
                    let after = after
                        .as_ref()
                        .map(|after| after.before_each(batch, destination))
                        .transpose()?;
                    let created = create_archive_batch_encrypted(
                        batch,
                        destination,
                        options,
                        encryption,
                        creation_limits,
                        &request.cancel,
                        &mut |sample| progress(JobProgress::CreationBatch(sample)),
                    )?;
                    if let Some(after) = after {
                        after.wrote_each(&created, options, encryption, &request.cancel);
                    }
                    return Ok(Completed::CreatedBatch(created));
                }
            };
            let after = after
                .as_ref()
                .map(|after| after.before_one(inputs, destination))
                .transpose()?;
            let mut created = arcforge_core::archive::create_and_open_archive(
                inputs,
                destination,
                options,
                encryption,
                creation_limits,
                &request.cancel,
                &mut |sample| progress(JobProgress::Creation(sample)),
            )?;
            let path = created.report.file_to_open(destination).to_path_buf();
            // A published archive stays published even if a late cancel
            // arrives while preparing its first view.
            let view = prepare_created_view(
                &mut created,
                *mode,
                request.order.filter(false),
                &request.cancel,
            );
            if let Some(after) = after {
                after.wrote(&created.report, created.snapshot, destination, encryption);
            }
            return Ok(Completed::Created {
                report: created.report,
                path,
                mode: *mode,
                view,
            });
        }
        Task::Filenames(task) => {
            return task
                .execute(&request.cancel, progress, request.order)
                .map(Completed::Filenames);
        }
        Task::TestFile { path } => {
            let snapshot = arcforge_core::archive::builtin_registry().open_at_level(
                request.edition.level,
                path,
                &FilenamePolicy::default(),
                &ArchiveLimits::user_started(),
                &request.cancel,
                None,
                &open_progress(progress),
            )?;
            let total_bytes = snapshot.uncompressed_size;
            return test_archive(
                &snapshot,
                &std::collections::BTreeSet::new(),
                IntegrityMode::Test,
                &StreamLimits::user_started(),
                &request.cancel,
                &mut |step| {
                    progress(JobProgress::Extraction(ExtractionProgress {
                        phase: ExtractionPhase::Extracting,
                        completed_entries: step.entries_done as u64,
                        total_entries: step.entries_total as u64,
                        bytes_written: step.bytes_done,
                        total_bytes,
                        current_entry: None,
                    }));
                },
            )
            .map(|report| Completed::Tested(Box::new(report)));
        }
        // A rebuild or a repair publishes its files before it answers, so
        // a late cancellation still delivers what it wrote.
        Task::Recovery(task) => {
            return task
                .execute(&request.cancel, progress)
                .map(Completed::Recovery);
        }
        Task::ListingDetails {
            document,
            rows,
            selected,
            folders,
            filter,
            folder,
        } => super::listing::PreparedListing::new(
            document.clone(),
            rows,
            selected.clone(),
            folders.clone(),
            filter.clone(),
            folder.clone(),
            &request.cancel,
        )
        .map(Box::new)
        .map(Completed::ListingDetails),
        Task::PrepareMessages {
            document,
            selected,
            folders,
        } => super::message_export::prepare(
            document,
            selected.clone(),
            folders.clone(),
            &request.cancel,
        )
        .map(Completed::MessagesPrepared),
        Task::ExportMessages {
            document,
            files,
            target,
        } => {
            // What was written stays, however late a cancel arrives.
            return super::message_export::write(
                document,
                files,
                target,
                &request.cancel,
                progress,
            )
            .map(Box::new)
            .map(Completed::MessagesExported);
        }
        Task::ExportListing {
            document,
            request: listing,
            format,
            destination,
        } => {
            // The user asked for the listing and can stop it: it has no
            // entry, size or time limit.
            return export_listing_with_progress(
                &document.snapshot,
                listing,
                *format,
                destination,
                &ListingLimits::user_started(),
                &request.cancel,
                &work_progress(progress, EXPORT_ACTION),
            )
            .map(Completed::ListingExported);
        }
        Task::Open {
            path,
            policy,
            preferences,
            how,
            mode,
            password,
            open_as,
            sidecars,
            memory,
        } => {
            // The user chose the file and can stop the open, so it has no
            // entry, metadata, read or time limit; it reports its progress.
            let mut user_started = ArchiveLimits::user_started();
            if let Some(bytes) = *memory {
                user_started.decoder_memory = DecoderMemory::Agreed(bytes);
            }
            let opening_snapshot = Arc::new(OnceLock::new());
            let open_progress = open_progress_of(
                progress,
                Some(path.as_path()),
                Some(opening_snapshot.clone()),
            );
            let opened = if *how == OpenAs::Scan {
                arcforge_core::archive::scan_entries_with_progress(
                    path,
                    policy,
                    &user_started,
                    &request.cancel,
                    &open_progress,
                )
            } else if open_as.is_some() || !sidecars.is_empty() {
                // Detection and the chosen provider share one budget. An
                // open the user started has no traversal limits, only the
                // memory cap, so a later attempt, after a password, another
                // choice or a chosen file, is a job of its own with its own
                // budget and its own Cancel, and resets no limit.
                let budget = arcforge_core::archive::source::TraversalBudget::new(
                    arcforge_core::archive::source::TraversalLimits::default(),
                    &request.cancel,
                );
                // Plain names beside the file, and the files the user chose.
                let mut chosen = arcforge_core::archive::source::SidecarPolicy::siblings_of(path);
                for (name, file) in sidecars {
                    chosen.approve(
                        &arcforge_core::archive::source::SidecarReference::Derived(name.clone()),
                        file.clone(),
                    );
                }
                let mut open = arcforge_core::archive::source::OpenRequest::new(
                    policy,
                    &user_started,
                    &budget,
                );
                open.open_as = open_as.as_deref();
                open.password = password.as_ref();
                open.progress = open_progress.clone();
                open.sidecars = Some(&chosen);
                open.level = request.edition.level;
                arcforge_core::archive::builtin_registry().open_request(path, &open)
            } else {
                arcforge_core::archive::builtin_registry().open_at_level(
                    request.edition.level,
                    path,
                    policy,
                    &user_started,
                    &request.cancel,
                    password.as_ref(),
                    &open_progress,
                )
            };
            let snapshot = match opened {
                Ok(snapshot) => snapshot,
                Err(error)
                    if *how == OpenAs::Document && !matches!(error, ArchiveError::Cancelled) =>
                {
                    // Reading the file's start and end to say why is
                    // blocking work, so it happens here.
                    let mut failed = super::open_failure::OpenFailed::new(path, &error);
                    failed.open_as.clone_from(open_as);
                    // Open Anyway opens again with the same password.
                    failed.password = password.as_ref().map(ArchivePassword::share);
                    return Ok(Completed::OpenFailed(Box::new(failed)));
                }
                Err(error) => return Err(error),
            };
            let document = super::filename_review::load_preferences(
                snapshot,
                preferences.as_deref(),
                &request.cancel,
                &open_progress,
                Some(&opening_snapshot),
            )?;
            document.agree_memory(*memory);
            let document = Arc::new(document);
            open_progress.report_now(finalizing_sample(3, document.snapshot.entries.len()));
            let rows = document.view_rows_with(
                "",
                None,
                *mode,
                &BTreeSet::new(),
                request.order.filter(false),
                &request.cancel,
            )?;
            Ok(Completed::Document {
                document,
                rows,
                query: String::new(),
                mode: *mode,
            })
        }
        Task::OpenNested {
            parent,
            entry,
            preferences,
            mode,
            folder,
            password,
            child_memory,
            copied,
        } => open_nested(
            &NestedOpen {
                filter: request.order.filter(false),
                level: request.edition.level,
                parent,
                entry,
                preferences: preferences.as_deref(),
                mode: *mode,
                folder: folder.as_deref(),
                password: password.as_ref(),
                child_memory: *child_memory,
                copied: copied.as_ref().and_then(super::open_choice::HeldCopy::take),
            },
            &request.cancel,
            progress,
        ),
        Task::Unlock {
            document,
            password,
            entry,
            before_extraction: true,
        } => document
            .snapshot
            .unlock_for_extraction(
                password,
                *entry,
                &StreamLimits {
                    decoder_memory: document.decoder_memory(),
                    ..StreamLimits::user_started()
                },
                &request.cancel,
            )
            .map(|()| Completed::Unlocked),
        Task::Unlock {
            document,
            password,
            entry,
            before_extraction: false,
        } => document
            .snapshot
            .unlock(password, *entry, &request.cancel)
            .map(|()| Completed::Unlocked),
        Task::Reinterpret {
            document,
            policy,
            query,
            mode,
        } => {
            let snapshot = reinterpret(&document.source, policy, &request.cancel)?;
            prepare(
                Arc::new(snapshot),
                document.edits.clone(),
                query,
                *mode,
                request.order.filter(false),
                &request.cancel,
            )
        }
        Task::Filter {
            document,
            query,
            folder,
            mode,
            expanded,
            changed_only,
            select: _,
        } => {
            let changed_only = *changed_only && document.has_row_changes();
            let rows = document.view_rows_with(
                query,
                folder.as_deref(),
                *mode,
                expanded,
                request.order.filter(changed_only),
                &request.cancel,
            )?;
            Ok(Completed::Filter {
                changed_only,
                rows,
                query: query.clone(),
                folder: folder.clone(),
                mode: *mode,
                expanded: expanded.clone(),
                marked: None,
            })
        }
        Task::Preview {
            document,
            entry,
            load,
            image_decoder,
        } => {
            let mut limits = load.limits();
            let sink = match load {
                PreviewLoad::Automatic => OpenProgressSink::default(),
                PreviewLoad::OnDemand => {
                    limits.decoder_memory = document.decoder_memory();
                    preview_progress(progress, None)
                }
            };
            let preview = preview_entry_payload_with_progress(
                &document.source,
                *entry,
                &limits,
                &request.cancel,
                &sink,
            )?;
            let name = document
                .entry(*entry)
                .map(|entry| entry.name.display.as_str());
            PreparedPreview::new(preview, name, *image_decoder, &request.cancel)
                .map(Completed::Preview)
        }
        Task::PreviewPage {
            document,
            entry,
            source,
            offset,
        } => {
            let limits = ArchiveLimits::user_started();
            let source = if let Some(source) = source {
                Arc::clone(source)
            } else {
                let range = arcforge_core::archive::open_entry_preview_range(
                    &document.source,
                    *entry,
                    &limits,
                    &request.cancel,
                )?;
                Arc::new(match range {
                    Some(range) => range,
                    None => {
                        let limits = StreamLimits {
                            decoder_memory: document.decoder_memory(),
                            ..StreamLimits::user_started()
                        };
                        arcforge_core::archive::prepare_entry_preview_range(
                            &document.source,
                            *entry,
                            &limits,
                            &request.cancel,
                            &preview_progress(progress, Some(document.source.path())),
                        )?
                    }
                })
            };
            let content = source.read_page(*offset, &limits, &request.cancel)?;
            let raster = (*offset == 0)
                .then(|| super::preview_image::format_read_in_parts(&content.window.bytes))
                .flatten();
            Ok(Completed::PreviewPage(super::range_preview::Page {
                #[cfg(target_os = "macos")]
                pdf: *offset == 0 && super::preview_pdf::recognizes(&content.window.bytes),
                source,
                content,
                raster,
                image: None,
                error: None,
            }))
        }
        Task::PreviewImage {
            document,
            source,
            raster,
        } => {
            document
                .snapshot
                .check_entry(EntryAccess::Preview, source.entry_id())?;
            let image = super::preview_image::decode_range(source, *raster, &request.cancel)?;
            Ok(Completed::PreviewImage {
                source: Arc::clone(source),
                image,
            })
        }
        #[cfg(target_os = "macos")]
        Task::PreviewSystemPdf {
            document,
            source,
            title,
            allows_preview,
        } => {
            let limits = StreamLimits {
                decoder_memory: document.decoder_memory(),
                ..StreamLimits::user_started()
            };
            let file = arcforge_core::archive::prepare_verified_pdf_file(
                &document.source,
                source,
                &limits,
                &request.cancel,
                &preview_progress(progress, None),
            )?;
            check_cancel(&request.cancel)?;
            if !allows_preview(file.path(), super::preview_pdf::MAX_PAGES) {
                return Err(ArchiveError::Unsupported(
                    "Quick Look needs an unencrypted PDF with a supported page count.".into(),
                ));
            }
            check_cancel(&request.cancel)?;
            Ok(Completed::PreviewSystemPdf {
                source: Arc::clone(source),
                file: super::QuickLookFile::verified_pdf(file, title.clone())?,
            })
        }
        Task::OpenFile {
            document,
            entry,
            handoff,
            confirm_decrypted,
            session,
            origin,
        } => {
            return super::open_file::FileOpen {
                document,
                entry: *entry,
                handoff,
                confirm_decrypted: *confirm_decrypted,
                session,
                origin: *origin,
            }
            .run(&request.cancel);
        }
        Task::HandOver { copy, handoff } => {
            let mut copy = copy.take().ok_or(ArchiveError::Cancelled)?;
            let application = handoff.open_copy(&copy, &request.cancel)?;
            copy.mark_handed_off();
            return Ok(Completed::OpenedFile(copy, application));
        }
        Task::PlanInputs {
            document,
            target,
            sources,
            check_archive_drop,
            named,
        } => {
            if *check_archive_drop
                && let [path] = sources.as_slice()
                && super::disk_drop::looks_like_archive(path, &request.cancel)
            {
                check_cancel(&request.cancel)?;
                return Ok(Completed::DroppedArchive(path.clone()));
            }
            let Some((sources, imported)) = transfer_sources(sources, named.as_deref(), request)?
            else {
                return Ok(Completed::NothingToPaste);
            };
            let no_names = InputNames::new();
            let mut plan = plan_named_inputs(
                &document.source,
                document.edits.changes(),
                &InputRequest {
                    sources: &sources,
                    destination: &target.destination,
                    mode: target.mode,
                    filter: None,
                },
                imported
                    .as_ref()
                    .map_or(&no_names, |imported| &imported.names),
                &InputLimits::from(&write_limits),
                &request.cancel,
            )
            .map_err(|error| match error {
                ArchiveError::LimitExceeded(reason) => ArchiveError::LimitExceeded(format!(
                    "{reason}. Review {} or choose fewer inputs.",
                    super::preferences::zip_write_limits_command()
                )),
                error => error,
            })?;
            if let Some(imported) = &imported {
                #[cfg(target_os = "macos")]
                imported.bind_plan(&mut plan)?;
                plan.keep_folder(&imported.folder);
            }
            let sync_source = plan.scope.as_ref().and_then(|_| sources.first()).cloned();
            let summary = plan.summary();
            Ok(Completed::InputsPlanned {
                plan,
                summary,
                sync_source,
                write_profile: request.zip_write_profile,
                transfer: imported.map(|imported| super::file_transfer::TransferIn {
                    folder: imported.folder,
                    tickets: imported.tickets,
                }),
            })
        }
        Task::PrepareTransfer {
            document,
            selection,
            folders,
            outgoing,
            items,
        } => {
            return prepare_transfer(
                document, selection, folders, outgoing, items, request, progress,
            );
        }
        Task::Edit {
            document,
            action,
            query,
            folder,
            mode,
            expanded,
            changed_only,
        } => {
            let mut edits = document.edits.clone();
            let mut source = document.source.clone();
            let mut created = None;
            let mut copies = Vec::new();
            let mut staged_moves = Vec::new();
            let relocation = match action {
                EditAction::Delete {
                    ids,
                    folders,
                    staged,
                } => {
                    let removed =
                        document.expand_selection(ids.clone(), folders.clone(), &request.cancel)?;
                    document.snapshot.check_deletion(&removed)?;
                    let kept = document.new_folders_outside(ids, folders);
                    let files = document.files_outside(ids, folders, staged);
                    edits.delete(
                        removed,
                        kept,
                        files,
                        #[cfg(target_os = "macos")]
                        action,
                    );
                    None
                }
                EditAction::Rename { key, name } => {
                    let (target, folder) = match key {
                        RowKey::Entry(id) => {
                            let entry = document
                                .entry(*id)
                                .ok_or(ArchiveError::EntryNotFound(*id))?;
                            (
                                RenameTarget::Entry(*id),
                                entry.is_directory.then_some(entry.name.display.as_str()),
                            )
                        }
                        RowKey::Folder(path) => (RenameTarget::Folder(path), Some(path.as_str())),
                        RowKey::Staged(path) => {
                            let parent = &path[..path.rfind('/').map_or(0, |end| end + 1)];
                            staged_moves.push((path.clone(), format!("{parent}{name}")));
                            (RenameTarget::Staged(path), None)
                        }
                    };
                    let plan = plan_rename_with_edits(
                        &document.snapshot,
                        edits.changes(),
                        target,
                        name,
                        &request.cancel,
                    )?;
                    let folder = folder.map(|path| FolderRelocation::new(path, name));
                    edits.rename(plan, &document.source, folder)?
                }
                EditAction::Move { keys, destination } => {
                    let (targets, folders) = targets(document, keys)?;
                    for key in keys {
                        if let RowKey::Staged(path) = key {
                            let name = path
                                .rsplit_once('/')
                                .map_or(path.as_str(), |(_, name)| name);
                            let moved = if destination.is_empty() {
                                name.to_owned()
                            } else {
                                format!("{}/{name}", destination.trim_end_matches('/'))
                            };
                            staged_moves.push((path.clone(), moved));
                        }
                    }
                    let plan = plan_move(
                        &document.snapshot,
                        edits.changes(),
                        &targets,
                        destination,
                        &request.cancel,
                    )?;
                    let folders = FolderRelocation::moved(folders, destination);
                    edits.rename(plan, &document.source, Some(folders))?
                }
                EditAction::Copy { keys, destination } => {
                    let (targets, _) = targets(document, keys)?;
                    let plan = plan_copy(
                        &document.snapshot,
                        edits.changes(),
                        &targets,
                        destination,
                        &request.cancel,
                    )?;
                    copies = plan
                        .top
                        .iter()
                        .map(|path| match path.strip_suffix('/') {
                            Some(_) => RowKey::Folder(path.to_string()),
                            None => RowKey::Staged(path.to_string()),
                        })
                        .collect();
                    edits.copy(plan)?;
                    None
                }
                EditAction::NewFolder { parent, name } => {
                    let folder = plan_new_folder(
                        &document.snapshot,
                        edits.changes(),
                        parent,
                        name,
                        &request.cancel,
                    )?;
                    edits.add_folder(folder.clone());
                    created = Some(folder.to_string());
                    None
                }
                EditAction::NameNewFolder { folder, name } => {
                    if !edits.take_back_folder(folder) {
                        return Err(ArchiveError::Unsupported(
                            "only a folder that was just added can be named".into(),
                        ));
                    }
                    let path = folder.trim_end_matches('/');
                    let named = plan_new_folder(
                        &document.snapshot,
                        edits.changes(),
                        &path[..path.rfind('/').map_or(0, |end| end + 1)],
                        name,
                        &request.cancel,
                    )?;
                    edits.add_folder(named);
                    Some(FolderRelocation::new(folder, name))
                }
                EditAction::AddInputs(plan) => {
                    edits.add_inputs(plan)?;
                    check_staged_files(&document.source, edits.changes(), &request.cancel)?;
                    None
                }
                EditAction::EditorReplacement(replacement) => {
                    replacement.check(document)?;
                    replacement.check_reopened_source()?;
                    let checked = revalidate_archive_with_progress(
                        &document.source,
                        &ArchiveLimits::user_started(),
                        &request.cancel,
                        &open_progress(progress),
                    )?;
                    let pin_progress = work_progress(progress, "Staging the edited file");
                    let Some(input) = replacement.pin(&request.cancel, &mut |bytes| {
                        pin_progress.report(WorkProgress::step(WorkPhase::Writing, 0, 1, bytes));
                    })?
                    else {
                        return Ok(Completed::EditorFileChanged);
                    };
                    edits.replace_input(replacement.entry(), input);
                    check_staged_files(&checked, edits.changes(), &request.cancel)?;
                    replacement.check_reopened_source()?;
                    source = Arc::new(checked);
                    None
                }
                EditAction::RecoveredReplacement(recovered) => {
                    recovered.check_archive(&document.source)?;
                    let entry = recovered.entry;
                    let changes = edits.changes();
                    if document.entry(entry).is_none()
                        || changes.renamed.contains_key(&entry)
                        || changes.files.replaced.contains_key(&entry)
                    {
                        return Err(ArchiveError::Io(
                            "This entry already has staged changes.".into(),
                        ));
                    }
                    edits.replace_input(entry, recovered.input.clone());
                    check_staged_files(&document.source, edits.changes(), &request.cancel)?;
                    recovered.check_archive(&document.source)?;
                    None
                }
                EditAction::PortableCleanup(approved) => {
                    let plan = plan_portable_cleanup_with_progress(
                        &document.source,
                        edits.changes(),
                        &StreamLimits::user_started(),
                        &request.cancel,
                        &work_progress(progress, CLEANUP_ACTION),
                    )?;
                    if &plan.id != approved {
                        return Err(ArchiveError::SourceChanged);
                    }
                    let mut newly_removed = edits.removed.clone();
                    let mut files = edits.files().clone();
                    plan.stage(&mut newly_removed, &mut files);
                    edits.delete(
                        newly_removed,
                        edits.new_folders().clone(),
                        files,
                        #[cfg(target_os = "macos")]
                        action,
                    );
                    None
                }
                EditAction::Comment(comment) => {
                    validate_archive_comment(&document.snapshot, comment)?;
                    edits.set_archive_comment(
                        comment.clone(),
                        document.properties.comment.text.as_deref(),
                    );
                    None
                }
                EditAction::Password(change) => {
                    document
                        .snapshot
                        .require(ArchiveCapability::ChangePassword)?;
                    let encrypted = document.snapshot.names_encrypted()
                        || document
                            .snapshot
                            .entries
                            .iter()
                            .any(|entry| entry.encrypted && !entry.is_directory);
                    // Removing a password the archive does not have takes
                    // back a staged one.
                    edits.set_password(match change {
                        PasswordChange::Remove if !encrypted => None,
                        change => Some(change.clone()),
                    });
                    None
                }
                EditAction::Undo => edits.undo(),
                EditAction::Redo => edits.redo(),
                EditAction::Revalidate => {
                    // Reopen is a listing the user asked for and waits on.
                    source = Arc::new(revalidate_archive_with_progress(
                        &document.source,
                        &ArchiveLimits::user_started(),
                        &request.cancel,
                        &open_progress(progress),
                    )?);
                    None
                }
            };
            let preparation = open_progress(progress);
            preparation.report_now(preparation_sample(0, source.entries.len()));
            let mut updated = PreparedDocument::with_edits_progress(
                source,
                edits,
                &request.cancel,
                &preparation,
            )?;
            updated.filename_preferences = document.filename_preferences.clone();
            updated.agree_memory(document.agreed_memory());
            let updated = Arc::new(updated);
            let mut folder = folder.clone();
            let mut expanded = expanded.clone();
            if let Some(relocation) = &relocation {
                folder = folder.map(|path| relocation.remap(&path));
                expanded = expanded.iter().map(|path| relocation.remap(path)).collect();
            }
            // Open the parent so the new folder's row is visible.
            if let EditAction::NewFolder { parent, .. } = action
                && !parent.is_empty()
            {
                expanded.insert(parent.clone());
            }
            // Open the destination and its parents, so the copies, which
            // become the selection, are visible.
            if let EditAction::Copy { destination, .. } = action
                && !copies.is_empty()
            {
                let destination = destination.trim_end_matches('/');
                for (end, _) in destination.match_indices('/') {
                    expanded.insert(format!("{}/", &destination[..end]));
                }
                if !destination.is_empty() {
                    expanded.insert(format!("{destination}/"));
                }
            }
            if let EditAction::AddInputs(plan) = action {
                for (end, _) in plan.destination.match_indices('/') {
                    expanded.insert(format!("{}/", &plan.destination[..end]));
                }
                if !plan.destination.is_empty() {
                    expanded.insert(format!("{}/", plan.destination));
                }
            }
            while let Some(current) = &folder {
                if updated.folders.binary_search(current).is_ok() {
                    break;
                }
                folder = current
                    .trim_end_matches('/')
                    .rfind('/')
                    .map(|end| current[..=end].into());
            }
            let changed_only = *changed_only && updated.has_row_changes();
            let rows = updated.view_rows_with(
                query,
                folder.as_deref(),
                *mode,
                &expanded,
                request.order.filter(changed_only),
                &request.cancel,
            )?;
            Ok(Completed::Edited {
                changed_only,
                document: updated,
                rows,
                folder,
                expanded,
                relocation,
                created,
                copies,
                staged_moves,
            })
        }
        Task::Save {
            document,
            destination,
            enclosing,
            comment,
            mode,
            review_timeout,
            warn_of_change,
        } => {
            let target = match destination {
                SaveDestination::ReplaceSource => SaveTarget::ReplaceSource,
                SaveDestination::NewFile(path) => SaveTarget::NewFile(path),
                SaveDestination::Chosen(path) if enclosing.is_some() => SaveTarget::NewFile(path),
                // Recheck existence at the worker boundary. The exact
                // replacement is presented before publication.
                SaveDestination::Chosen(path) => match std::fs::symlink_metadata(path) {
                    Ok(_) => SaveTarget::ReplaceExisting(path),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        SaveTarget::NewFile(path)
                    }
                    Err(error) => return Err(error.into()),
                },
            };
            let mut with_comment;
            let edits = match comment {
                Some(comment) => {
                    validate_archive_comment(&document.snapshot, comment)?;
                    with_comment = document.edits.clone();
                    with_comment.set_archive_comment(
                        comment.clone(),
                        document.properties.comment.text.as_deref(),
                    );
                    with_comment.changes()
                }
                None => document.edits.changes(),
            };
            // A RAR save has no time limit, so neither has its review; a ZIP
            // save and its review share the write profile's deadline.
            let mut save_limits = document.source.save_limits(&write_limits);
            save_limits.decoder_memory = document.decoder_memory();
            let deadline = save_limits.deadline(std::time::Instant::now());
            let review = |review: &arcforge_core::archive::RewriteMetadataPreview| {
                let review_deadline =
                    review_timeout.and_then(|limit| std::time::Instant::now().checked_add(limit));
                let deadline = match (deadline, review_deadline) {
                    (Some(deadline), Some(review)) => Some(deadline.min(review)),
                    (deadline, review) => deadline.or(review),
                };
                super::save_review::request(
                    review,
                    *warn_of_change,
                    &request.cancel,
                    deadline,
                    &mut |sample| progress(sample),
                )
            };
            let sink = work_progress(progress, SAVE_ACTION);
            if let Some(enclosing) = enclosing {
                let SaveTarget::NewFile(path) = target else {
                    return Err(ArchiveError::Unsupported(
                        "Choose a new file for the edited child archive.".into(),
                    ));
                };
                let saved = arcforge_core::archive::nesting::save_nested_archive_copy(
                    Arc::clone(&document.source),
                    edits,
                    path,
                    &save_limits,
                    &request.cancel,
                    &review,
                    &sink,
                )?;
                let view = enclosing.stage(&saved);
                return Ok(Completed::Saved {
                    report: saved.saved().report.clone(),
                    nested: true,
                    path: saved.saved().snapshot.path().to_owned(),
                    view,
                });
            }
            let saved = save_archive_reviewed_with_progress(
                &document.source,
                edits,
                target,
                &save_limits,
                &request.cancel,
                &review,
                &sink,
            )?;
            // Publication won the race against any late cancel. Always report
            // the committed copy, even if preparing its display should fail.
            let path = saved.snapshot.path().to_path_buf();
            let view = prepare_clean_view(
                saved.snapshot,
                *mode,
                request.order.filter(false),
                &CancellationToken::new(),
            );
            return Ok(Completed::Saved {
                report: saved.report,
                nested: false,
                path,
                view,
            });
        }
        Task::Extract {
            document,
            selection,
            folders,
            destination,
            options,
            ask_mac_metadata,
            filter,
            after,
        } => {
            let job = ExtractionJob {
                document,
                selection,
                folders,
                destination,
                options,
                ask_mac_metadata: *ask_mac_metadata,
                filter: filter.as_ref(),
                after: after.as_ref(),
            };
            // Preserve the actual filesystem outcome if cancellation races completion.
            return job.run(ReviewPoint::OnConflicts, request, progress);
        }
        #[cfg(target_os = "macos")]
        Task::CheckTestSelection { document, entries } => {
            document.snapshot.check_test_source(&request.cancel)?;
            Ok(Completed::TestSelection(entries.clone()))
        }
        Task::Integrity {
            document,
            hash_entry,
        } => {
            let snapshot = &document.snapshot;
            let (total_bytes, mode) = match hash_entry {
                Some(id) => (
                    snapshot
                        .entry(*id)
                        .and_then(ArchiveEntry::recorded_size)
                        .unwrap_or(0),
                    IntegrityMode::Sha256,
                ),
                None => (snapshot.uncompressed_size, IntegrityMode::Test),
            };
            let selection = hash_entry.iter().copied().collect();
            return test_archive(
                snapshot,
                &selection,
                mode,
                &StreamLimits {
                    decoder_memory: document.decoder_memory(),
                    ..StreamLimits::user_started()
                },
                &request.cancel,
                &mut |step| {
                    // The progress channel carries extraction progress; a
                    // test fills in its counts.
                    progress(JobProgress::Extraction(ExtractionProgress {
                        phase: ExtractionPhase::Extracting,
                        completed_entries: step.entries_done as u64,
                        total_entries: step.entries_total as u64,
                        bytes_written: step.bytes_done,
                        total_bytes,
                        current_entry: None,
                    }));
                },
            )
            .map(|report| Completed::Tested(Box::new(report)));
        }
        Task::PreviewExtraction {
            document,
            selection,
            folders,
            destination,
            options,
            ask_mac_metadata,
            filter,
            after,
            ..
        } => {
            let job = ExtractionJob {
                document,
                selection,
                folders,
                destination,
                options,
                ask_mac_metadata: *ask_mac_metadata,
                filter: filter.as_ref(),
                after: after.as_ref(),
            };
            // An extraction that ran after the review reports what it
            // wrote, however a cancel raced its end.
            match job.run(ReviewPoint::Always, request, progress) {
                Ok(Completed::Extraction(report)) => return Ok(Completed::Extraction(report)),
                result => result,
            }
        }
    }?;
    check_cancel(&request.cancel)?;
    Ok(result)
}

/// One extraction as the user chose it.
struct ExtractionJob<'a> {
    document: &'a PreparedDocument,
    selection: &'a ExtractionSelection,
    folders: &'a BTreeSet<String>,
    destination: &'a std::path::Path,
    options: &'a ExtractionOptions,
    /// The user chooses what happens to macOS metadata, once some is found.
    ask_mac_metadata: bool,
    filter: Option<&'a super::ExtractionFilter>,
    after: Option<&'a FollowUp>,
}

impl ExtractionJob<'_> {
    /// Whether the entries come from the list by a rule, so that they are
    /// not all when a damaged archive's list lacks some.
    fn takes_by_rule(&self) -> bool {
        self.filter.is_some() || takes_folders(self.document, self.selection, self.folders)
    }

    /// Extract, or review first at `point`. A review that holds the decoder of
    /// a solid archive is answered through the workspace while this job waits.
    fn run(
        &self,
        point: ReviewPoint,
        request: &Request,
        progress: &ReportProgress,
    ) -> Result<Completed, ArchiveError> {
        let Self {
            document,
            destination,
            options,
            after,
            ..
        } = *self;
        let options = &ExtractionOptions {
            #[cfg(target_os = "macos")]
            require_layout_output: options.flatten || options.skip_empty_folders,
            selected_by_rule: options.selected_by_rule || self.takes_by_rule(),
            ..options.clone()
        };
        let selection = exact_selection(document, self.selection, self.folders, &request.cancel)?;
        let (selection, undecided) =
            filtered_selection(document, selection, self.filter, &request.cancel)?;
        let actions = after
            .map(|after| after.before_extracting(&document.snapshot, destination))
            .transpose()?;
        #[cfg(feature = "native-capture")]
        let checkpoint = match &request.task {
            Task::PreviewExtraction {
                capture_checkpoint, ..
            } => capture_checkpoint.as_deref(),
            _ => None,
        };
        let mut choose = |count| {
            super::held_extraction::choose_mac_metadata(count, &request.cancel, &**progress)
        };
        let result = extract_archive_reviewed(
            &document.snapshot,
            &selection,
            destination,
            options,
            &document_limits(document),
            &request.cancel,
            &mut |sample| {
                #[cfg(feature = "native-capture")]
                let checking = sample.phase == ExtractionPhase::Checking;
                progress(JobProgress::Extraction(sample));
                #[cfg(feature = "native-capture")]
                if checking && let Some(checkpoint) = checkpoint {
                    checkpoint.wait_for_cancel(&request.cancel);
                }
            },
            point,
            &mut |preview| super::held_extraction::review(preview, &request.cancel, &**progress),
            self.ask_mac_metadata.then_some(&mut choose),
        );
        #[cfg(feature = "native-capture")]
        if matches!(&result, Err(ArchiveError::Cancelled))
            && let Some(checkpoint) = checkpoint
        {
            checkpoint.record_worker_cancellation();
        }
        result.map(|outcome| match outcome {
            Reviewed::Preview(preview) => Completed::ExtractionPreview(preview),
            Reviewed::Extracted(mut report) => {
                if let (Some(after), Some(actions)) = (after, actions)
                    && report.status == ExtractionStatus::Completed
                {
                    after.leave(actions.after_extraction(&document.snapshot, &report));
                }
                // As the command line says it.
                if undecided != 0 {
                    report.warnings.push(format!(
                        "{} left out: the filter needs a value the archive does not have.",
                        super::filter_selection::many(undecided, "entry was", "entries were")
                    ));
                }
                Completed::Extraction(report)
            }
        })
    }
}

/// The sources a paste plans, and the transfer items among them.
type TransferSources = (
    Vec<PathBuf>,
    Option<arcforge_core::archive::temporary::Imported>,
);

/// The inputs of a paste or drop: the rows another window named on the
/// clipboard by the key `named`, once it prepared them, and the items of
/// ArcForge transfers copied into a transfer folder of this session, so
/// they stay while the staged edits need them. `None` when the key names
/// no transfer.
fn transfer_sources(
    sources: &[PathBuf],
    named: Option<&str>,
    request: &Request,
) -> Result<Option<TransferSources>, ArchiveError> {
    use arcforge_core::archive::temporary::{Ticket, import, in_recovery_root, process_session};
    let session = || process_session().map_err(|error| ArchiveError::Io(error.to_string()));
    let sources = match named {
        Some(key) => {
            let Some(ticket) = Ticket::find_by_key(&session()?, key) else {
                return Ok(None);
            };
            ticket.wait_ready(&request.cancel)?
        }
        None => sources.to_vec(),
    };
    if !sources.iter().any(|source| in_recovery_root(source)) {
        return Ok(Some((sources, None)));
    }
    Ok(Some(
        match import(&session()?, &sources, &request.cancel)? {
            Some(imported) => (imported.sources.clone(), Some(imported)),
            None => (sources, None),
        },
    ))
}

/// Whether a selection takes a folder with all that is in it, or everything.
fn takes_folders(
    document: &PreparedDocument,
    selection: &ExtractionSelection,
    folders: &BTreeSet<String>,
) -> bool {
    let folder = |id: &EntryId| document.entry(*id).is_some_and(|entry| entry.is_directory);
    !folders.is_empty()
        || match selection {
            ExtractionSelection::All => true,
            ExtractionSelection::Entries(ids) | ExtractionSelection::ExactEntries(ids) => {
                ids.iter().any(folder)
            }
        }
}

/// The items of a transfer, extracted for other windows and applications.
pub(super) struct TransferItems {
    /// Their native paths.
    pub paths: Vec<PathBuf>,
    pub names: Vec<ChangedName>,
    /// Some `._` files were macOS metadata, which the default of the system
    /// decided about: a transfer cannot ask.
    pub mac_metadata: bool,
}

/// Extract the rows of a transfer into its folder and record them there,
/// or record why they could not be.
fn prepare_transfer(
    document: &PreparedDocument,
    selection: &ExtractionSelection,
    folders: &BTreeSet<String>,
    outgoing: &arcforge_core::archive::temporary::Outgoing,
    items: &[String],
    request: &Request,
    progress: &ReportProgress,
) -> Result<Completed, ArchiveError> {
    outgoing.retry();
    let selected_by_rule = takes_folders(document, selection, folders);
    let extracted =
        exact_selection(document, selection, folders, &request.cancel).and_then(|selection| {
            // A new folder has nothing in the way. A name that the disk
            // cannot hold is changed, and the target gets the original.
            let options = ExtractionOptions {
                placement: arcforge_core::archive::Placement::NewDirectory,
                preserve_metadata: true,
                access: arcforge_core::archive::OutputAccess::Held,
                files: arcforge_core::archive::ConflictChoice::KeepBoth,
                folders: arcforge_core::archive::ConflictChoice::Merge,
                selected_by_rule,
                ..ExtractionOptions::default()
            };
            arcforge_core::archive::extract_archive_with(
                &document.snapshot,
                &selection,
                &outgoing.items_path(),
                &options,
                &document_limits(document),
                &request.cancel,
                &mut |sample| progress(JobProgress::Extraction(sample)),
            )
        });
    let error = match extracted {
        Ok(report) if report.is_complete() => {
            let written = written_items(document, items, &report.changed_names);
            return match outgoing.publish(&written, &report.changed_names) {
                Ok(paths) => Ok(Completed::TransferPrepared(TransferItems {
                    paths,
                    names: report.changed_names,
                    mac_metadata: !report.apple_double.is_empty(),
                })),
                Err(error) => {
                    let error = ArchiveError::from(error);
                    let _ = outgoing.fail(&error.to_string());
                    Err(error)
                }
            };
        }
        Ok(report) if report.status == ExtractionStatus::Cancelled => ArchiveError::Cancelled,
        // A transfer that lacks a file would look like a whole one.
        Ok(report) => report
            .error
            .clone()
            .or_else(|| report.unread_file())
            .or_else(|| damaged_transfer(&report))
            .or_else(|| incomplete_transfer(&report))
            .unwrap_or_else(|| ArchiveError::Io("the items could not be extracted".into())),
        Err(error) => error,
    };
    let _ = outgoing.fail(&if error == ArchiveError::Cancelled {
        "the source window stopped preparing them".to_owned()
    } else {
        error.to_string()
    });
    Err(error)
}

/// What a transfer would lack, such as a device or a link that leads out of its
/// folder. Rows that were cut would leave the archive with it.
fn incomplete_transfer(report: &ExtractionReport) -> Option<ArchiveError> {
    let missing = report
        .skipped
        .iter()
        .find(|output| output.reason.is_missing())?;
    let others = match report.left_out() {
        1 => String::new(),
        count => format!(
            " and {}",
            super::counted(count - 1, "other item", "other items")
        ),
    };
    Some(ArchiveError::Unsupported(format!(
        "“{}”{others} would be missing: {}. Use Extract to get the rest",
        arcforge_core::archive::escape_display(&missing.path),
        super::activity_log::skip_reason(missing.reason)
    )))
}

/// Why rows of a damaged archive are not passed on, though each of them could
/// be read: nothing beside them in the other application would say it.
fn damaged_transfer(report: &ExtractionReport) -> Option<ArchiveError> {
    report.archive_damage.as_ref()?;
    let problem = if report.contents_in_doubt {
        "files may be wrong. Use Extract to get them all the same"
    } else {
        "files may be missing. Use Extract to get those that can be read"
    };
    Some(ArchiveError::InvalidArchive(format!(
        "it is damaged, so {problem}"
    )))
}

/// The paths on the disk of `items`, archive paths. Two entries can have one
/// path in the archive, and a file and a folder can too.
fn written_items(
    document: &PreparedDocument,
    items: &[String],
    changed: &[ChangedName],
) -> Vec<String> {
    let names = WrittenNames::new(changed);
    if changed.is_empty() {
        return items
            .iter()
            .map(|item| names.of(None, item, true))
            .collect();
    }
    let mut found: BTreeMap<&str, BTreeSet<String>> = items
        .iter()
        .map(|item| (item.as_str(), BTreeSet::new()))
        .collect();
    for entry in &document.snapshot.entries {
        let path = entry.name.display.trim_end_matches('/');
        if let Some(written) = found.get_mut(path) {
            written.insert(names.of(Some(entry.id), path, entry.is_directory));
        }
        // A folder does not need an entry of its own.
        for (slash, _) in path.match_indices('/') {
            if let Some(written) = found.get_mut(&path[..slash]) {
                written.insert(names.of(None, &path[..slash], true));
            }
        }
    }
    items
        .iter()
        .filter_map(|item| found.remove(item.as_str()))
        .flatten()
        .collect()
}

/// Of `selection` what the rules take, and how many entries stay out only
/// because the archive does not have a value the rules need.
pub(super) fn filtered_selection(
    document: &PreparedDocument,
    selection: ExtractionSelection,
    filter: Option<&super::ExtractionFilter>,
    cancel: &CancellationToken,
) -> Result<(ExtractionSelection, usize), ArchiveError> {
    let rules = match filter {
        None => return Ok((selection, 0)),
        #[cfg(target_os = "macos")]
        Some(super::ExtractionFilter::Reviewed { undecided }) => {
            return Ok((selection, *undecided));
        }
        Some(super::ExtractionFilter::Rules(rules)) => rules,
    };
    filtered_by_rules(document, selection, Some(rules), cancel)
}

pub(super) fn filtered_by_rules(
    document: &PreparedDocument,
    selection: ExtractionSelection,
    rules: Option<&arcforge_core::archive::FilterRules>,
    cancel: &CancellationToken,
) -> Result<(ExtractionSelection, usize), ArchiveError> {
    let Some(rules) = rules else {
        return Ok((selection, 0));
    };
    let (entries, undecided) = filter_entries(document, selection, rules, cancel)?;
    if entries.is_empty() {
        return Err(ArchiveError::FilterTakesNothing);
    }
    Ok((ExtractionSelection::ExactEntries(entries), undecided))
}

pub(super) fn filter_entries(
    document: &PreparedDocument,
    selection: ExtractionSelection,
    rules: &arcforge_core::archive::FilterRules,
    cancel: &CancellationToken,
) -> Result<(Vec<EntryId>, usize), ArchiveError> {
    let program = super::preset_use::compile(rules)?;
    let found = arcforge_core::archive::filter_archive(
        &program,
        &document.source,
        document.edits.changes(),
        &arcforge_core::archive::FilterClock::system(),
        0,
        cancel,
    )?;
    let taken = found.entries(&arcforge_core::archive::FilterScope::new(
        &document.source,
        0,
    ))?;
    let chosen: Option<BTreeSet<EntryId>> = match selection {
        ExtractionSelection::All => None,
        ExtractionSelection::Entries(ids) | ExtractionSelection::ExactEntries(ids) => {
            Some(ids.into_iter().collect())
        }
    };
    let is_chosen = |id: &EntryId| chosen.as_ref().is_none_or(|chosen| chosen.contains(id));
    let entries: Vec<EntryId> = taken.into_iter().filter(is_chosen).collect();
    let undecided = found
        .undecided()
        .iter()
        .filter(|left_out| match &left_out.item {
            ArchiveItem::Entry(id) => is_chosen(id),
            _ => false,
        })
        .count();
    Ok((entries, undecided))
}

/// An extraction's limits, with the memory the user agreed `document`'s
/// decoders may take.
pub(super) fn document_limits(document: &PreparedDocument) -> ExtractionLimits {
    let mut limits = ExtractionLimits::default();
    limits.stream.decoder_memory = document.decoder_memory();
    limits
}

fn prepare_created_view(
    created: &mut arcforge_core::archive::CreatedFiles,
    mode: ViewMode,
    filter: super::columns::RowFilter,
    cancel: &CancellationToken,
) -> Result<(Arc<PreparedDocument>, Vec<ViewRow>), NotOpened> {
    let snapshot = created.snapshot.clone()?;
    if cfg!(target_os = "macos") && !created.report.volumes.is_empty() {
        // A set has a separate, cancelable Opening phase. Keep the report
        // of the committed files, but do not give follow-up actions a
        // successful snapshot if the user stopped before seeing its rows.
        let view = prepare_clean_view(snapshot, mode, filter, cancel);
        if cancel.is_cancelled() || matches!(view, Err(ArchiveError::Cancelled)) {
            created.snapshot = Err(NotOpened::Canceled);
            return Err(NotOpened::Canceled);
        }
        return view.map_err(NotOpened::from);
    }
    prepare_clean_view(snapshot, mode, filter, &CancellationToken::new()).map_err(NotOpened::from)
}

fn prepare_clean_view(
    snapshot: ArchiveSnapshot,
    mode: ViewMode,
    filter: super::columns::RowFilter,
    cancel: &CancellationToken,
) -> Result<(Arc<PreparedDocument>, Vec<ViewRow>), ArchiveError> {
    let document = Arc::new(PreparedDocument::new(snapshot, cancel)?);
    let rows = document.view_rows_with("", None, mode, &BTreeSet::new(), filter, cancel)?;
    Ok((document, rows))
}

/// The entries an extraction reads: selected folders expanded to their
/// entries, and entries removed by staged edits left out.
pub(super) fn exact_selection(
    document: &PreparedDocument,
    selection: &ExtractionSelection,
    folders: &BTreeSet<String>,
    cancel: &CancellationToken,
) -> Result<ExtractionSelection, ArchiveError> {
    Ok(match selection {
        ExtractionSelection::Entries(ids) => {
            let expanded = document.expand_selection(
                ids.iter().copied().collect(),
                folders.clone(),
                cancel,
            )?;
            ExtractionSelection::ExactEntries(expanded.into_iter().collect())
        }
        ExtractionSelection::All if document.edits.is_dirty() => {
            let mut retained = Vec::new();
            for entry in &document.snapshot.entries {
                check_cancel(cancel)?;
                if !document.edits.removed.contains(&entry.id) {
                    retained.push(entry.id);
                }
            }
            ExtractionSelection::ExactEntries(retained)
        }
        _ => selection.clone(),
    })
}

fn prepare(
    snapshot: Arc<ArchiveSnapshot>,
    edits: EditHistory,
    query: &str,
    mode: ViewMode,
    filter: super::columns::RowFilter,
    cancel: &CancellationToken,
) -> Result<Completed, ArchiveError> {
    let document = Arc::new(PreparedDocument::with_edits(snapshot, edits, cancel)?);
    let rows = document.view_rows_with(query, None, mode, &BTreeSet::new(), filter, cancel)?;
    Ok(Completed::Document {
        document,
        rows,
        query: query.into(),
        mode,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn stopping_after_reading_a_set_also_suppresses_its_follow_up_actions() {
        use arcforge_core::archive::{
            CreateCompression, VolumeKind, VolumeOptions, create_and_open_archive,
            plan_new_archive_inputs,
        };
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("photo.raw");
        std::fs::write(&file, [42; 100_000]).unwrap();
        let token = CancellationToken::new();
        let inputs =
            plan_new_archive_inputs(std::slice::from_ref(&file), &InputLimits::default(), &token)
                .unwrap();
        let options = CreateOptions {
            compression: CreateCompression::Stored,
            volumes: Some(VolumeOptions {
                size: 65_536,
                kind: VolumeKind::Native,
            }),
            ..CreateOptions::default()
        };
        let mut created = create_and_open_archive(
            &inputs,
            &folder.path().join("Field.zip"),
            &options,
            None,
            &StreamLimits::user_started(),
            &token,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(created.report.volumes.len(), 2);
        assert!(created.snapshot.is_ok());
        let filter = crate::columns::Order::default().filter(false);
        let (_, rows) = prepare_created_view(&mut created, ViewMode::List, filter, &token).unwrap();
        assert_eq!(rows.len(), 1);
        token.cancel();
        assert!(matches!(
            prepare_created_view(&mut created, ViewMode::List, filter, &token),
            Err(NotOpened::Canceled)
        ));
        // FollowUp::wrote receives this value separately from the view.
        assert!(matches!(created.snapshot, Err(NotOpened::Canceled)));
        assert!(created.report.volumes.iter().all(|path| path.is_file()));
        assert_eq!(std::fs::read(file).unwrap(), vec![42; 100_000]);
    }

    fn request(number: u64) -> Request {
        Request {
            ticket: Ticket {
                generation: 1,
                request: number,
            },
            edition: arcforge_core::BuildVariant::Full.into(),
            cancel: CancellationToken::new(),
            zip_write_profile: Default::default(),
            order: super::super::columns::Order::default(),
            task: Task::Open {
                path: "not-opened.zip".into(),
                policy: FilenamePolicy::default(),
                preferences: None,
                how: OpenAs::Document,
                mode: ViewMode::Outline,
                password: None,
                open_as: None,
                sidecars: Vec::new(),
                memory: None,
            },
        }
    }

    fn reply_of(worker: &mut Worker, request: Request) -> Result<Reply, ArchiveError> {
        let ticket = request.ticket;
        worker.submit(request)?;
        for _ in 0..6000 {
            if let Some(reply) = (worker.poll()?.into_iter()).find(|reply| reply.ticket == ticket) {
                return Ok(reply);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the worker gave no answer");
    }

    fn lost<T>(result: &Result<T, ArchiveError>) -> bool {
        matches!(result, Err(ArchiveError::Io(reason)) if reason == super::super::queue::LOST)
    }

    fn open_of(number: u64, file: PathBuf) -> Request {
        let mut request = request(number);
        if let Task::Open { path, .. } = &mut request.task {
            *path = file;
        }
        request
    }

    #[cfg(not(arcforge_variant = "unpacker-free"))]
    #[test]
    fn drop_bar_test_uses_the_level_that_started_the_job() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/outlook/items.pst");
        let mut job = request(1);
        job.edition.level = arcforge_core::Level::Pro;
        job.task = Task::TestFile { path };
        let mut worker = Worker::new(egui::Context::default(), Access::default()).unwrap();
        let reply = reply_of(&mut worker, job).unwrap();
        assert!(matches!(
            reply.result,
            Err(ArchiveError::NeedsLevel {
                level: arcforge_core::Level::Ultimate,
                ..
            })
        ));
    }

    /// A defect in the reader of one format ends the open of that file, and nothing
    /// else.
    #[test]
    fn a_panic_ends_only_its_own_job() {
        let new = || Worker::new(egui::Context::default(), Access::default()).unwrap();
        let mut worker = new();
        let broken = open_of(1, PANICS.into());
        assert!(lost(&reply_of(&mut worker, broken).unwrap().result));
        // The next one is answered as ever.
        assert!(!lost(&reply_of(&mut worker, request(2)).unwrap().result));
        // The worker for the other jobs is gone after a panic. The window is told, and
        // starts a new one.
        let mut broken = request(3);
        broken.task = Task::TestFile {
            path: PANICS.into(),
        };
        assert!(reply_of(&mut worker, broken).is_err());
        assert!(!lost(&reply_of(&mut new(), request(4)).unwrap().result));
    }

    /// The index of these XZ streams has 4 bytes by their footers (#1137).
    #[test]
    fn an_xz_file_with_a_wrong_footer_opens() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("footer.xz");
        let stream = b"\xfd7zXZ\0\0\x04\xe6\xd6\xb4\x46\0\0\0\0\xba\x65\xaf\xb6\0\0\0\0\0\x04YZ";
        std::fs::write(&file, stream.repeat(2)).unwrap();
        let mut worker = Worker::new(egui::Context::default(), Access::default()).unwrap();
        let result = reply_of(&mut worker, open_of(1, file)).unwrap().result;
        assert!(result.is_ok(), "{:?}", result.err());
    }

    #[test]
    fn queue_keeps_only_one_queued_and_one_latest_pending_request() {
        let (requests, incoming) = mpsc::sync_channel(1);
        let (_outgoing, replies) = mpsc::sync_channel(1);
        let mut worker = Worker {
            requests,
            replies,
            opener: None,
            previews: None,
            pending: None,
            cancellation: None,
            exclusive: None,
            progress: Arc::default(),
        };
        let first = request(1);
        let first_cancel = first.cancel.clone();
        worker.submit(first).expect("first request");
        let second = request(2);
        let second_cancel = second.cancel.clone();
        worker.submit(second).expect("pending second request");
        worker.submit(request(3)).expect("replace pending request");
        assert!(first_cancel.is_cancelled());
        assert!(second_cancel.is_cancelled());
        assert_eq!(
            incoming
                .try_recv()
                .expect("one queued request")
                .ticket
                .request,
            1
        );
        assert!(incoming.try_recv().is_err());
        worker.poll().expect("flush latest pending");
        let newest = incoming.try_recv().expect("latest request");
        assert_eq!(newest.ticket.request, 3);
        assert!(!newest.cancel.is_cancelled());
        worker.cancel();
        assert!(newest.cancel.is_cancelled());
        assert!(worker.pending.is_none());
    }

    #[test]
    fn text_preview_reaches_the_last_row_beyond_the_old_cap() {
        let mut bytes = vec![b'\n'; 30_000];
        bytes.extend_from_slice("last café row".as_bytes());
        let preview = EntryPreviewPayload {
            entry_id: 0,
            bytes: Arc::new(bytes),
            crc32_verified: true,
        };
        let cancel = CancellationToken::new();
        let prepared =
            PreparedPreview::new(preview.clone(), None, None, &cancel).expect("prepared preview");
        let rows = prepared.text_rows.as_ref().expect("text rows");
        assert_eq!(rows.len(), 30_001);
        assert_eq!(
            rows.range(&prepared.preview.bytes, 30_000..30_001).next(),
            Some("last café row")
        );
        assert_eq!(prepared.hex_row_count(), preview.bytes.len().div_ceil(16));
        assert_eq!(prepared.preview.bytes, preview.bytes);
        cancel.cancel();
        assert!(matches!(
            PreparedPreview::new(preview, None, None, &cancel),
            Err(ArchiveError::Cancelled)
        ));
    }
}
