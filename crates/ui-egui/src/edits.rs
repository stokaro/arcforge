use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arcforge_core::archive::{
    ArchiveEdits, ArchiveError, ArchiveSnapshot, CopyPlan, EditReport, EntryId, InputPlan,
    NewFolders, PasswordChange, PasswordStatus, PathPlan, Renames, StagedFiles, StagedInput,
    Utf8Conversion, Utf8Conversions,
};

use super::file_access::Need;
use super::jobs::{PreparedDocument, SaveDestination, Task, ViewRow};
use super::lifecycle::Transition;
use super::{ArchiveWorkspace, NativePickerPurpose, RowKey, archive_label};

/// The size Undo keeps of earlier steps. A step is never refused for its
/// size: one larger than this stays as the only step that can be undone,
/// since its size grows with the opened listing, which bytes read bound.
const MAX_HISTORY_BYTES: usize = 64 * 1024 * 1024;

pub(super) enum EditAction {
    Delete {
        ids: BTreeSet<EntryId>,
        folders: BTreeSet<String>,
        /// Staged copies to remove, by path.
        staged: BTreeSet<String>,
    },
    Rename {
        key: RowKey,
        name: String,
    },
    /// Move files and folders into `destination` (empty for the root).
    Move {
        keys: Vec<RowKey>,
        destination: String,
    },
    /// Stage copies of files and folders in `destination` (empty for the
    /// root).
    Copy {
        keys: Vec<RowKey>,
        destination: String,
    },
    /// Stage an empty folder `name` inside `parent` (empty for the root,
    /// otherwise ending in a slash).
    NewFolder {
        parent: String,
        name: String,
    },
    /// Give the folder the last step added another name, as the same step.
    NameNewFolder {
        folder: String,
        name: String,
    },
    /// Apply the reviewed disk-input plan as one undo step.
    AddInputs(InputPlan),
    /// Pin the approved editor save and replace its original entry.
    EditorReplacement(Box<super::temporary_copies::EditorReplacement>),
    /// Stage an already pinned copy from a previous session.
    RecoveredReplacement(Box<arcforge_core::archive::temporary::RecoveredEditorEdit>),
    /// Stage only the verified metadata artifacts approved in the review.
    PortableCleanup(String),
    /// Stage a replacement archive comment; an empty string removes it.
    Comment(String),
    /// Stage a new password for every file, or none (#77).
    Password(PasswordChange),
    Undo,
    Redo,
    /// Rebind the staged edits to the file on disk when its metadata revision
    /// is unchanged (only its date or identity changed).
    Revalidate,
}

#[cfg(target_os = "macos")]
impl EditAction {
    fn deleted_member(&self) -> Option<EntryId> {
        match self {
            Self::Delete {
                ids,
                folders,
                staged,
            } if ids.len() == 1 && folders.is_empty() && staged.is_empty() => ids.first().copied(),
            _ => None,
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct EditHistory {
    pub removed: BTreeSet<EntryId>,
    renamed: Renames,
    utf8: Utf8Conversions,
    /// The staged archive comment; `None` keeps the original bytes.
    archive_comment: Option<Arc<str>>,
    /// Empty folders the next save adds, as paths ending in a slash.
    new_folders: NewFolders,
    /// Copies of entries and disk inputs the next save writes.
    files: StagedFiles,
    undo: VecDeque<EditBatch>,
    redo: Vec<EditBatch>,
    undo_bytes: usize,
}

#[derive(Clone)]
struct EditBatch {
    change: ChangeBatch,
    /// The staged new folders this step removes and adds, when it changes
    /// them. Only the difference is kept, so a step's size does not grow
    /// with the number of staged folders.
    folders: Option<FolderChange>,
    /// The staged files this step removes and adds, when it changes them.
    files: Option<Arc<FilesChange>>,
    bytes: usize,
}

#[derive(Clone)]
struct FolderChange {
    removed: Arc<[Arc<str>]>,
    added: Arc<[Arc<str>]>,
}

/// The difference between two sets of staged files.
struct FilesChange {
    copied: MapChange<Arc<str>, EntryId>,
    added: MapChange<Arc<str>, StagedInput>,
    replaced: MapChange<EntryId, StagedInput>,
    cleanup_proofs: MapChange<EntryId, [u8; 32]>,
}

struct MapChange<K, V> {
    removed: Vec<(K, V)>,
    added: Vec<(K, V)>,
}

impl<K: Ord + Clone, V: Clone + Eq> MapChange<K, V> {
    fn between(before: &BTreeMap<K, V>, after: &BTreeMap<K, V>) -> Self {
        let changed = |from: &BTreeMap<K, V>, to: &BTreeMap<K, V>| {
            from.iter()
                .filter(|(key, value)| to.get(key) != Some(value))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect::<Vec<_>>()
        };
        Self {
            removed: changed(before, after),
            added: changed(after, before),
        }
    }

    fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.added.is_empty()
    }

    fn len(&self) -> usize {
        self.removed.len() + self.added.len()
    }

    fn apply(&self, map: &mut BTreeMap<K, V>, forward: bool) {
        let (removed, added) = if forward {
            (&self.removed, &self.added)
        } else {
            (&self.added, &self.removed)
        };
        for (key, _) in removed {
            map.remove(key);
        }
        map.extend(added.iter().cloned());
    }
}

#[derive(Clone)]
enum ChangeBatch {
    Delete {
        ids: Arc<[EntryId]>,
        // A single Delete can also remove an editor replacement. Conversely
        // a sync or cleanup can remove one record without a Delete command.
        #[cfg(target_os = "macos")]
        member: Option<EntryId>,
    },
    Convert(Arc<[ConvertedEntry]>),
    Rename {
        names: Arc<[RenamedEntry]>,
        folder: Option<FolderRelocation>,
    },
    Comment {
        before: Option<Arc<str>>,
        after: Option<Arc<str>>,
    },
    Password {
        before: Option<PasswordChange>,
        after: Option<PasswordChange>,
    },
    /// Only the staged new folders or files change.
    Folders,
}

struct RenamedEntry {
    id: EntryId,
    before: Option<Arc<str>>,
    after: Option<Arc<str>>,
}

struct ConvertedEntry {
    id: EntryId,
    before: Option<Utf8Conversion>,
    after: Utf8Conversion,
}

/// Folder paths that a rename or move changed, each ending in a slash. The
/// open folder, expanded folders and selection follow them.
#[derive(Clone)]
pub(super) struct FolderRelocation {
    /// New path by old path. The core refuses two folders that would land on
    /// one path, so the map also reverses.
    moves: Arc<BTreeMap<Arc<str>, Arc<str>>>,
}

impl FolderRelocation {
    pub fn new(old: &str, name: &str) -> Self {
        let old = old.trim_end_matches('/');
        let to = old.rsplit_once('/').map_or_else(
            || format!("{name}/"),
            |(parent, _)| format!("{parent}/{name}/"),
        );
        Self::from_moves(vec![(format!("{old}/"), to)])
    }

    /// Folders moved into `destination` (empty for the root). Folders inside
    /// another moved folder follow it and need no entry of their own.
    pub fn moved<'a>(folders: impl IntoIterator<Item = &'a str>, destination: &str) -> Self {
        let folders = folders
            .into_iter()
            .map(|folder| format!("{}/", folder.trim_end_matches('/')))
            .collect::<BTreeSet<_>>();
        let inside_other = |folder: &str| {
            folder[..folder.len() - 1]
                .match_indices('/')
                .any(|(offset, _)| folders.contains(&folder[..=offset]))
        };
        let moves = folders
            .iter()
            .filter(|folder| !inside_other(folder))
            .map(|folder| {
                let name = folder
                    .trim_end_matches('/')
                    .rsplit_once('/')
                    .map_or(folder.trim_end_matches('/'), |(_, name)| name);
                let to = if destination.is_empty() {
                    format!("{name}/")
                } else {
                    format!("{}/{name}/", destination.trim_end_matches('/'))
                };
                (folder.clone(), to)
            })
            .collect();
        Self::from_moves(moves)
    }

    fn from_moves(moves: Vec<(String, String)>) -> Self {
        Self {
            moves: Arc::new(
                moves
                    .into_iter()
                    .map(|(from, to)| (Arc::from(from), Arc::from(to)))
                    .collect(),
            ),
        }
    }

    fn reversed(&self) -> Self {
        Self {
            moves: Arc::new(
                self.moves
                    .iter()
                    .map(|(from, to)| (to.clone(), from.clone()))
                    .collect(),
            ),
        }
    }

    /// `path` with its moved ancestor folder, or itself, replaced.
    pub fn remap(&self, path: &str) -> String {
        path.match_indices('/')
            .find_map(|(offset, _)| {
                self.moves
                    .get(&path[..=offset])
                    .map(|to| format!("{to}{}", &path[offset + 1..]))
            })
            .unwrap_or_else(|| path.to_owned())
    }
}

impl EditHistory {
    pub fn changes(&self) -> ArchiveEdits<'_> {
        ArchiveEdits {
            removed: &self.removed,
            renamed: &self.renamed,
            utf8: &self.utf8,
            archive_comment: self.archive_comment.as_deref(),
            new_folders: &self.new_folders,
            files: &self.files,
        }
    }

    /// The staged copies and files from disk.
    pub fn files(&self) -> &StagedFiles {
        &self.files
    }

    pub fn is_dirty(&self) -> bool {
        !self.removed.is_empty()
            || !self.renamed.is_empty()
            || !self.utf8.is_empty()
            || self.archive_comment.is_some()
            || !self.new_folders.is_empty()
            || !self.files.is_empty()
    }

    pub fn new_folders(&self) -> &NewFolders {
        &self.new_folders
    }

    /// Stage one new folder as its own undo step.
    pub fn add_folder(&mut self, folder: Arc<str>) {
        let mut after = self.new_folders.clone();
        if after.insert(folder)
            && let Some((folders, bytes)) = self.folder_change(after)
        {
            self.record(EditBatch {
                change: ChangeBatch::Folders,
                folders: Some(folders),
                files: None,
                bytes,
            });
        }
    }

    /// Take back the last step when it added `folder` and nothing else.
    pub fn take_back_folder(&mut self, folder: &str) -> bool {
        let added = self.undo.back().is_some_and(|batch| {
            matches!(batch.change, ChangeBatch::Folders)
                && batch.files.is_none()
                && batch.folders.as_ref().is_some_and(|change| {
                    change.removed.is_empty()
                        && matches!(&*change.added, [only] if **only == *folder)
                })
        });
        if added {
            self.undo();
            self.redo.pop();
        }
        added
    }

    /// The step that replaces the staged files with `after`, and its
    /// retained size.
    fn files_change(&self, after: &StagedFiles) -> Option<(Arc<FilesChange>, usize)> {
        let change = FilesChange {
            copied: MapChange::between(&self.files.copied, &after.copied),
            added: MapChange::between(&self.files.added, &after.added),
            replaced: MapChange::between(&self.files.replaced, &after.replaced),
            cleanup_proofs: MapChange::between(&self.files.cleanup_proofs, &after.cleanup_proofs),
        };
        if change.copied.is_empty()
            && change.added.is_empty()
            && change.replaced.is_empty()
            && change.cleanup_proofs.is_empty()
        {
            return None;
        }
        fn path_bytes<V>(paths: &[(Arc<str>, V)]) -> usize {
            paths.iter().map(|(path, _)| path.len()).sum()
        }
        let bytes = change.copied.len() * size_of::<(Arc<str>, EntryId)>()
            + change.cleanup_proofs.len() * size_of::<(EntryId, [u8; 32])>()
            + (change.added.len() + change.replaced.len()) * size_of::<(Arc<str>, StagedInput)>()
            + path_bytes(&change.copied.removed)
            + path_bytes(&change.copied.added)
            + path_bytes(&change.added.removed)
            + path_bytes(&change.added.added)
            + change
                .added
                .removed
                .iter()
                .chain(&change.added.added)
                .map(|(_, input)| input.source.as_os_str().len())
                .sum::<usize>()
            + change
                .replaced
                .removed
                .iter()
                .chain(&change.replaced.added)
                .map(|(_, input)| input.source.as_os_str().len())
                .sum::<usize>();
        let payloads = change
            .added
            .removed
            .iter()
            .chain(&change.added.added)
            .map(|(_, input)| input)
            .chain(
                change
                    .replaced
                    .removed
                    .iter()
                    .chain(&change.replaced.added)
                    .map(|(_, input)| input),
            )
            .map(|input| usize::try_from(input.private_payload_bytes()).unwrap_or(usize::MAX))
            .fold(0_usize, usize::saturating_add);
        Some((Arc::new(change), bytes.saturating_add(payloads)))
    }

    /// Stage the copies of one paste or drop as one undo step.
    pub fn copy(&mut self, plan: CopyPlan) -> Result<(), ArchiveError> {
        let mut files = self.files.clone();
        files.copied.extend(plan.copied);
        files.added.extend(plan.added);
        let mut new_folders = self.new_folders.clone();
        new_folders.extend(plan.new_folders);
        let staged = self.files_change(&files);
        let folders = self.folder_change(new_folders);
        let bytes = staged.as_ref().map_or(0, |(_, bytes)| *bytes)
            + folders.as_ref().map_or(0, |(_, bytes)| *bytes);
        if staged.is_some() || folders.is_some() {
            self.record(EditBatch {
                change: ChangeBatch::Folders,
                folders: folders.map(|(folders, _)| folders),
                files: staged.map(|(files, _)| files),
                bytes,
            });
        }
        Ok(())
    }

    /// The step that replaces the staged new folders with `after`, and its
    /// retained size.
    fn folder_change(&self, after: NewFolders) -> Option<(FolderChange, usize)> {
        let removed: Arc<[Arc<str>]> = self.new_folders.difference(&after).cloned().collect();
        let added: Arc<[Arc<str>]> = after.difference(&self.new_folders).cloned().collect();
        if removed.is_empty() && added.is_empty() {
            return None;
        }
        let bytes = removed
            .iter()
            .chain(added.iter())
            .map(|folder| size_of::<Arc<str>>() + folder.len())
            .sum();
        Some((FolderChange { removed, added }, bytes))
    }

    /// The staged archive comment, if it differs from the original.
    pub fn archive_comment(&self) -> Option<&str> {
        self.archive_comment.as_deref()
    }

    /// Stage a comment as one undo step. Text equal to the original decoded
    /// comment clears the staged change instead.
    pub fn set_archive_comment(&mut self, comment: String, original: Option<&str>) {
        let after = (original != Some(comment.as_str())).then(|| Arc::from(comment));
        let before = self.archive_comment.clone();
        if before == after {
            return;
        }
        let bytes = size_of::<ChangeBatch>()
            + before.as_deref().map_or(0, str::len)
            + after.as_deref().map_or(0, str::len);
        self.record(EditBatch {
            change: ChangeBatch::Comment { before, after },
            folders: None,
            files: None,
            bytes,
        });
    }

    /// Stage a password change as one undo step; `None` keeps the
    /// archive's password.
    pub fn set_password(&mut self, after: Option<PasswordChange>) {
        let before = self.files.password.clone();
        if before == after {
            return;
        }
        self.record(EditBatch {
            change: ChangeBatch::Password { before, after },
            folders: None,
            files: None,
            bytes: size_of::<ChangeBatch>(),
        });
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn converted_count(&self) -> usize {
        self.utf8
            .keys()
            .filter(|id| !self.removed.contains(id))
            .count()
    }

    pub fn convert(&mut self, conversions: Utf8Conversions) -> Result<(), ArchiveError> {
        let mut changes = Vec::new();
        let mut bytes = 0usize;
        for (id, after) in conversions {
            let before = self.utf8.get(&id).cloned();
            if before.as_ref() == Some(&after) {
                continue;
            }
            bytes = bytes
                .saturating_add(size_of::<ConvertedEntry>())
                .saturating_add(after.retained_bytes())
                .saturating_add(before.as_ref().map_or(0, Utf8Conversion::retained_bytes));
            changes.push(ConvertedEntry { id, before, after });
        }
        if !changes.is_empty() {
            self.record(EditBatch {
                change: ChangeBatch::Convert(changes.into()),
                folders: None,
                files: None,
                bytes,
            });
        }
        Ok(())
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Stage a reviewed disk-input plan, including any synchronized
    /// deletions, as one undo step.
    pub fn add_inputs(&mut self, plan: &InputPlan) -> Result<(), ArchiveError> {
        let mut removed = self.removed.clone();
        let mut new_folders = self.new_folders.clone();
        let mut files = self.files.clone();
        plan.stage(&mut removed, &mut files, &mut new_folders);
        if let Some(batch) = self.file_edit(&removed, new_folders, &files) {
            self.record(batch);
        }
        Ok(())
    }

    /// Keep the approved replacement in the same history as other inputs.
    pub fn replace_input(&mut self, entry: EntryId, input: StagedInput) {
        let mut files = self.files.clone();
        files.replaced.insert(entry, input);
        if let Some(batch) = self.file_edit(&self.removed, self.new_folders.clone(), &files) {
            self.record(batch);
        }
    }

    /// Delete entries and keep only the given staged folders and files.
    pub fn delete(
        &mut self,
        ids: BTreeSet<EntryId>,
        new_folders: NewFolders,
        mut files: StagedFiles,
        #[cfg(target_os = "macos")] action: &EditAction,
    ) {
        files.replaced.retain(|id, _| !ids.contains(id));
        if let Some(batch) = self.file_edit(&ids, new_folders, &files) {
            #[cfg(target_os = "macos")]
            let batch = {
                let mut batch = batch;
                if let ChangeBatch::Delete { member, .. } = &mut batch.change {
                    *member = action.deleted_member();
                }
                batch
            };
            self.record(batch);
        }
    }

    fn file_edit(
        &self,
        ids: &BTreeSet<EntryId>,
        new_folders: NewFolders,
        files: &StagedFiles,
    ) -> Option<EditBatch> {
        let added: Arc<[EntryId]> = ids.difference(&self.removed).copied().collect();
        let folders = self.folder_change(new_folders);
        let staged = self.files_change(files);
        if added.is_empty() && folders.is_none() && staged.is_none() {
            return None;
        }
        let bytes = added.len() * size_of::<EntryId>()
            + folders.as_ref().map_or(0, |(_, bytes)| *bytes)
            + staged.as_ref().map_or(0, |(_, bytes)| *bytes);
        Some(EditBatch {
            change: ChangeBatch::Delete {
                ids: added,
                #[cfg(target_os = "macos")]
                member: None,
            },
            folders: folders.map(|(folders, _)| folders),
            files: staged.map(|(files, _)| files),
            bytes,
        })
    }

    pub fn rename(
        &mut self,
        plan: PathPlan,
        source: &ArchiveSnapshot,
        folder: Option<FolderRelocation>,
    ) -> Result<Option<FolderRelocation>, ArchiveError> {
        let mut deltas = Vec::new();
        let mut bytes = 0_usize;
        for (id, name) in plan.renamed {
            let original = &source.entries[id as usize].name;
            let before = self.renamed.get(&id).cloned();
            let unchanged = self.utf8.get(&id).map_or_else(
                || {
                    original.display == *name
                        && original.state == arcforge_core::archive::NameState::Resolved
                },
                |conversion| conversion.name() == &*name,
            );
            let after = (!unchanged).then_some(name);
            if before != after {
                bytes = bytes
                    .saturating_add(size_of::<RenamedEntry>())
                    .saturating_add(before.as_deref().map_or(0, str::len))
                    .saturating_add(after.as_deref().map_or(0, str::len));
                deltas.push(RenamedEntry { id, before, after });
            }
        }
        let folders = self.folder_change(plan.new_folders);
        let staged = self.files_change(&plan.files);
        if deltas.is_empty() && folders.is_none() && staged.is_none() {
            return Ok(None);
        }
        bytes = bytes
            .saturating_add(folders.as_ref().map_or(0, |(_, bytes)| *bytes))
            .saturating_add(staged.as_ref().map_or(0, |(_, bytes)| *bytes));
        self.record(EditBatch {
            change: ChangeBatch::Rename {
                names: deltas.into(),
                folder: folder.clone(),
            },
            folders: folders.map(|(folders, _)| folders),
            files: staged.map(|(files, _)| files),
            bytes,
        });
        Ok(folder)
    }

    fn record(&mut self, batch: EditBatch) {
        self.apply(&batch, true);
        self.redo.clear();
        // A single step larger than the budget stays as the only one.
        while self.undo_bytes.saturating_add(batch.bytes) > MAX_HISTORY_BYTES
            && let Some(oldest) = self.undo.pop_front()
        {
            self.undo_bytes -= oldest.bytes;
        }
        self.undo_bytes += batch.bytes;
        self.undo.push_back(batch);
    }

    fn apply(&mut self, batch: &EditBatch, forward: bool) -> Option<FolderRelocation> {
        if let Some(change) = &batch.folders {
            let (removed, added) = if forward {
                (&change.removed, &change.added)
            } else {
                (&change.added, &change.removed)
            };
            for folder in removed.iter() {
                self.new_folders.remove(folder);
            }
            self.new_folders.extend(added.iter().cloned());
        }
        if let Some(change) = &batch.files {
            change.copied.apply(&mut self.files.copied, forward);
            change.added.apply(&mut self.files.added, forward);
            change.replaced.apply(&mut self.files.replaced, forward);
            change
                .cleanup_proofs
                .apply(&mut self.files.cleanup_proofs, forward);
        }
        match &batch.change {
            ChangeBatch::Convert(changes) => {
                for change in changes.iter() {
                    if forward {
                        self.utf8.insert(change.id, change.after.clone());
                    } else if let Some(before) = &change.before {
                        self.utf8.insert(change.id, before.clone());
                    } else {
                        self.utf8.remove(&change.id);
                    }
                }
                None
            }
            ChangeBatch::Delete { ids, .. } => {
                if forward {
                    self.removed.extend(ids.iter().copied());
                } else {
                    for id in ids.iter() {
                        self.removed.remove(id);
                    }
                }
                None
            }
            ChangeBatch::Rename { names, folder } => {
                for change in names.iter() {
                    let target = if forward {
                        &change.after
                    } else {
                        &change.before
                    };
                    if let Some(name) = target {
                        self.renamed.insert(change.id, name.clone());
                    } else {
                        self.renamed.remove(&change.id);
                    }
                }
                folder.as_ref().map(|move_| {
                    if forward {
                        move_.clone()
                    } else {
                        move_.reversed()
                    }
                })
            }
            ChangeBatch::Comment { before, after } => {
                self.archive_comment = if forward { after } else { before }.clone();
                None
            }
            ChangeBatch::Password { before, after } => {
                self.files.password = if forward { after } else { before }.clone();
                None
            }
            ChangeBatch::Folders => None,
        }
    }

    pub fn undo(&mut self) -> Option<FolderRelocation> {
        let batch = self.undo.pop_back()?;
        self.undo_bytes -= batch.bytes;
        let folder = self.apply(&batch, false);
        self.redo.push(batch);
        folder
    }

    pub fn redo(&mut self) -> Option<FolderRelocation> {
        let batch = self.redo.pop()?;
        self.undo_bytes += batch.bytes;
        let folder = self.apply(&batch, true);
        self.undo.push_back(batch);
        folder
    }
}

/// One status line naming every change kind in the committed save.
fn saved_status(name: &str, report: &EditReport) -> String {
    let mut status = format!("Saved {name}");
    if report.source_revalidated {
        status.push_str(" after rechecking it on disk");
    }
    for (count, singular, plural) in [
        (
            report.entries_converted,
            "UTF-8 conversion",
            "UTF-8 conversions",
        ),
        (
            report.entries_renamed,
            "renamed or moved",
            "renamed or moved",
        ),
        (report.entries_removed, "removed", "removed"),
        (report.folders_created, "new folder", "new folders"),
        (report.entries_copied, "copy", "copies"),
        (report.files_added, "file added", "files added"),
        (report.files_replaced, "file replaced", "files replaced"),
        (report.folders_added, "folder added", "folders added"),
    ] {
        if count != 0 {
            let label = if count == 1 { singular } else { plural };
            status.push_str(&format!(" · {count} {label}"));
        }
    }
    if report.retained_unverified != 0 {
        let count = report.retained_unverified;
        let files = if count == 1 { "file" } else { "files" };
        status.push_str(&format!(" · {count} kept {files} copied unchecked"));
    }
    if report.archive_comment_changed {
        status.push_str(" · archive comment changed");
    }
    if let Some(encryption) = &report.encryption {
        status.push_str(&format!(" · {}", encryption.summary()));
    }
    status
}

impl ArchiveWorkspace {
    /// Resolve the neighbor before rebuilding the list. A sorted or filtered
    /// view can put consecutive physical records arbitrarily far apart.
    #[cfg(target_os = "macos")]
    fn after_member_delete(
        &self,
        document: &PreparedDocument,
        action: &EditAction,
    ) -> Option<RowKey> {
        if self.direct_mode {
            return None;
        }
        let single_deleted = |batch: &EditBatch| match &batch.change {
            ChangeBatch::Delete { member, .. } => *member,
            _ => None,
        };
        let id = match action {
            EditAction::Undo => {
                return single_deleted(document.edits.undo.back()?).map(RowKey::Entry);
            }
            EditAction::Redo => single_deleted(document.edits.redo.last()?)?,
            _ => action.deleted_member()?,
        };
        if self.selection_count() != 1 || !self.selected_entries.contains(&id) {
            return None;
        }
        let index = self
            .rows
            .iter()
            .position(|row| super::row_is(document, *row, &RowKey::Entry(id)))?;
        let neighbor = self
            .rows
            .get(index + 1)
            .or_else(|| self.rows.get(index.checked_sub(1)?))?;
        Some(super::row_key(document, *neighbor))
    }

    pub(super) fn has_staged_edits(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|doc| doc.edits.is_dirty())
    }

    /// Staged edits, or a comment typed but not yet staged. Save writes
    /// both, and leaving the document asks first.
    /// Closing the document now would ask about unsaved changes.
    pub fn has_unsaved_changes(&self) -> bool {
        self.has_staged_edits() || self.pending_comment_draft().is_some()
    }

    /// What a canceled or failed review says about the document.
    pub(super) fn unchanged_status(&self) -> &'static str {
        if self.has_staged_edits() {
            "Your staged changes are unchanged."
        } else if self.pending_comment_draft().is_some() {
            "Your unsaved comment is unchanged."
        } else {
            "The archive is unchanged."
        }
    }

    pub(super) fn delete_selection(&mut self, context: &egui::Context) {
        // Delete takes collected items out of the collection (#103).
        if self.collecting() {
            self.remove_from_collection();
            return;
        }
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        if self.toolbar_state().can_delete {
            self.edit(
                EditAction::Delete {
                    ids: self.selected_entries.clone(),
                    folders: self.selected_folders.clone(),
                    staged: self.selected_staged.clone(),
                },
                context,
            );
        }
    }

    pub(super) fn edit(&mut self, action: EditAction, context: &egui::Context) {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        if !self.next_generation() {
            return;
        }
        #[cfg(target_os = "macos")]
        let next = self.after_member_delete(&document, &action);
        #[cfg(target_os = "macos")]
        let moving_to = match &action {
            EditAction::Move { destination, .. } => Some(destination.clone()),
            _ => None,
        };
        self.submit(
            Task::Edit {
                document,
                action,
                query: self.applied_query.clone(),
                folder: self.applied_folder.clone(),
                mode: self.applied_view_mode,
                expanded: self.applied_expanded_folders.clone(),
                changed_only: self.applied_show_changes,
            },
            true,
            "Updating staged changes…",
            context,
        );
        self.edit_pending = self.current.is_some();
        #[cfg(target_os = "macos")]
        {
            self.moving_to = self.current.zip(moving_to);
            self.after_delete = self
                .current
                .zip(next)
                .map(|(ticket, key)| (ticket, key, context.clone()));
        }
    }

    pub(super) fn apply_edit(
        &mut self,
        document: Arc<PreparedDocument>,
        rows: Vec<ViewRow>,
        folder: Option<String>,
        expanded: BTreeSet<String>,
        relocation: Option<FolderRelocation>,
    ) {
        if self.selected.is_some_and(|id| document.entry(id).is_none()) {
            self.selected = None;
            self.clear_preview();
        }
        self.selected_entries
            .retain(|id| document.entry(*id).is_some());
        if let Some(relocation) = relocation {
            self.relocate_cut_items(&relocation);
            self.selected_folders = self
                .selected_folders
                .iter()
                .map(|path| relocation.remap(path))
                .collect();
            self.selected_staged = self
                .selected_staged
                .iter()
                .map(|path| relocation.remap(path))
                .collect();
            if let Some(path) = &mut self.selected_folder {
                *path = relocation.remap(path);
            }
            if let Some(RowKey::Folder(path)) = &mut self.selection_anchor {
                *path = relocation.remap(path);
            }
            // A click inside the renamed folder waits for this edit.
            if let Some((RowKey::Folder(path) | RowKey::Staged(path), _)) =
                &mut self.select_after_rename
            {
                *path = relocation.remap(path);
            }
            self.history.rename(|path| *path = relocation.remap(path));
        }
        let valid_folder = |path: &String| document.folders.binary_search(path).is_ok();
        self.selected_folders.retain(valid_folder);
        let staged = |path: &String| {
            let files = document.edits.files();
            files.copied.contains_key(path.as_str()) || files.added.contains_key(path.as_str())
        };
        self.selected_staged.retain(staged);
        if self
            .selected_folder
            .as_ref()
            .is_some_and(|path| !valid_folder(path))
        {
            self.selected_folder = None;
        }
        if self
            .selection_anchor
            .as_ref()
            .is_some_and(|anchor| match anchor {
                RowKey::Entry(id) => document.entry(*id).is_none(),
                RowKey::Folder(path) => !valid_folder(path),
                RowKey::Staged(path) => !staged(path),
            })
        {
            self.selection_anchor = None;
        }
        self.history
            .retain(|path| document.folders.binary_search(path).is_ok());
        self.history.settle(&folder);
        #[cfg(target_os = "macos")]
        {
            self.positions = super::folder_positions::Positions::default();
        }
        self.folder = folder.clone();
        self.applied_folder = folder;
        self.expanded_folders = expanded.clone();
        self.applied_expanded_folders = expanded;
        self.status = super::view_status(
            rows.len(),
            document.totals.entries as usize,
            !self.query.is_empty(),
        );
        self.rows = rows;
        self.document = Some(document);
        self.error = None;
    }

    pub(super) fn request_save_as(&mut self) {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        if self.toolbar_state().can_save_as {
            self.native_picker_request = Some(NativePickerPurpose::SaveAs);
        }
    }

    /// Save over the opened archive, or ask for a new name when the provider
    /// can only write copies.
    pub(super) fn save(&mut self, context: &egui::Context) {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        let state = self.toolbar_state();
        if state.can_save && self.windows_workspace && self.direct_mode {
            self.start_direct_save(context);
        } else if state.can_save {
            self.start_save(SaveDestination::ReplaceSource, context);
        } else if state.can_save_as {
            self.request_save_as();
        }
    }

    /// Start Save As with a path returned by the native Save panel.
    pub(super) fn start_save_as(&mut self, destination: PathBuf, context: &egui::Context) {
        self.start_save(SaveDestination::Chosen(destination), context);
    }

    pub(super) fn start_save(&mut self, destination: SaveDestination, context: &egui::Context) {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        self.start_save_with_review_timeout(destination, context, None);
    }

    pub(super) fn start_save_with_review_timeout(
        &mut self,
        destination: SaveDestination,
        context: &egui::Context,
        review_timeout: Option<std::time::Duration>,
    ) {
        let need = match (&destination, &self.document) {
            (SaveDestination::Chosen(path) | SaveDestination::NewFile(path), _) => Need::save(path),
            (SaveDestination::ReplaceSource, Some(document)) => {
                Need::replace_archive(document.snapshot.path())
            }
            (SaveDestination::ReplaceSource, None) => return,
        };
        self.with_access([need], context, move |workspace, allowed, context| {
            if allowed {
                workspace.start_allowed_save(destination, context, review_timeout);
            }
        });
    }

    pub(super) fn start_allowed_save(
        &mut self,
        destination: SaveDestination,
        context: &egui::Context,
        review_timeout: Option<std::time::Duration>,
    ) {
        let state = self.toolbar_state();
        let allowed = match destination {
            SaveDestination::ReplaceSource => state.can_save,
            SaveDestination::Chosen(_) | SaveDestination::NewFile(_) => state.can_save_as,
        };
        if !allowed {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        // An operation that reads the file a save would replace keeps it
        // (#46): the save waits for the user to let it end or stop it.
        let written = match &destination {
            SaveDestination::ReplaceSource => document.source.path().to_owned(),
            SaveDestination::Chosen(path) | SaveDestination::NewFile(path) => path.clone(),
        };
        if !self
            .operations
            .conflicting(&arcforge_core::jobs::Claims::default().write(&written))
            .is_empty()
        {
            self.error = Some(format!(
                "An operation still reads “{}”. Save again after it ends, or stop it.",
                archive_label(&written)
            ));
            return;
        }
        // A save writes encrypted files and comments again with the
        // session's password, so it asks for one first, as extracting does,
        // and saves once the session has it (#507).
        if document.snapshot.password_status() == PasswordStatus::Missing {
            self.ask_password(
                super::password_prompt::Purpose::Unlock {
                    document,
                    entry: None,
                    resume: super::password_prompt::Resume::Save {
                        destination,
                        review_timeout,
                    },
                },
                None,
            );
            return;
        }
        if self.ask_before_change(&destination, review_timeout, context) {
            return;
        }
        let comment = self.pending_comment_draft();
        if !self.next_generation() {
            return;
        }
        // A failed save keeps the typed comment for another attempt.
        if comment.is_some() {
            self.keep_comment_draft();
        }
        let status = if destination == SaveDestination::ReplaceSource {
            "Writing, verifying and replacing the archive…"
        } else {
            "Writing and verifying the archive…"
        };
        let enclosing = self.nested_save_parent().map(Box::new);
        self.submit(
            Task::Save {
                document,
                destination: destination.clone(),
                enclosing,
                comment,
                mode: self.view_mode,
                review_timeout,
                warn_of_change: self.change_warning_due(),
            },
            true,
            status,
            context,
        );
        if let Some(ticket) = self.current {
            self.saving = Some(false);
            self.save_request = Some((ticket, destination, review_timeout));
        }
    }

    /// Revert to Saved, or Reopen after a source conflict. With staged edits
    /// after a conflict, first try to keep them on a file whose entries and
    /// headers are unchanged. Otherwise Revert asks before discarding edits.
    /// Read the archive again. False if this window cannot do it now.
    pub(super) fn reopen(&mut self, context: &egui::Context) -> bool {
        if self.edit_pending
            || self.transition.is_some()
            || self.document.is_none()
            || self.reject_during_file_job()
        {
            return false;
        }
        if self.source_changed && self.has_staged_edits() && !self.levels.is_nested() {
            self.edit(EditAction::Revalidate, context);
            if self.edit_pending {
                self.revalidating = self.current;
                self.status = "Checking whether the archive's contents changed…".into();
            }
        } else {
            self.request_transition(Transition::Revert, context);
        }
        self.edit_pending || self.transition.is_some() || self.reloading.is_some()
    }

    /// The revalidation reply: keep the edits, or ask before discarding them.
    pub(super) fn finish_revalidation(&mut self, kept: bool) {
        if kept {
            self.source_changed = false;
            self.error = None;
            self.status = "The archive on disk still has the same entries and headers. Your staged changes still apply.".into();
        } else if self.document.is_some() {
            self.status = "The archive's contents changed on disk.".into();
            self.ask_transition(Transition::Revert);
        }
    }

    /// Clear a document once the desktop's native close checks succeeded.
    pub fn release_closed_document(&mut self) {
        self.close_document();
        // This window can be used again.
        #[cfg(target_os = "macos")]
        self.archive_folders.forget_quit();
        self.resume_after_closed_window();
    }

    /// Display a desktop open request that could not be routed.
    pub fn report_window_open_failure(&mut self, reason: &str) {
        self.error = Some(arcforge_core::archive::escape_display(reason));
    }

    /// True if the viewport must remain open for a result or a user decision.
    pub fn hold_window_close(&mut self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.stop_replacement();
            if self.drag_file_urls.withdraw() {
                if let Some(context) = &self.repaint {
                    context.request_repaint_after(std::time::Duration::from_millis(16));
                }
                return true;
            }
            // A completed handoff may have arrived after the last frame.
            self.update_archive_drag();
        }
        if self.session_ending {
            // It stops without the question that may be on the screen.
            self.stop_writing = None;
        }
        // A decision, or the save it chose, is pending. Repeated close events
        // and Quit wait for it instead of asking again or cancelling the save.
        if self.transition.is_some() || self.native_alert_pending() {
            return true;
        }
        if self.hold_for_new_archive() || self.hold_for_writing() {
            return true;
        }
        self.cancel_add_review();
        self.cancel_cleanup_review();
        // A job that holds its decoder and staged files for the review ends
        // as Cancel there ends it, and the window waits for it, as for a
        // running extraction, so that it removes its stage.
        if self.extraction.held.is_some() {
            self.close_extraction_sheet();
            self.release_held_extraction();
            return true;
        }
        // A nested open stops at once and leaves nothing to wait for, as a
        // file's open does.
        self.cancel_nested_open();
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        self.cancel_pending_archive_drags();
        #[cfg(target_os = "macos")]
        if self.finder_drop_review_pending() {
            return true;
        }
        if self.file_job_active() {
            self.cancel();
            self.extraction.open |= self.extraction_active();
            return true;
        }
        // Both stop now, and the window waits for both.
        let post_actions = self.hold_for_post_actions();
        if self.hold_for_operations() || post_actions {
            return true;
        }
        if self.native_picker_pending() {
            return true;
        }
        if self.new_archive.is_some() {
            self.cancel_worker();
        }
        if self.edit_pending {
            self.cancel();
        }
        // First, because "Don't Save" would be final and this can cancel.
        #[cfg(target_os = "macos")]
        if self.hold_quit_for_folders() {
            return true;
        }
        // The user already confirmed Revert, which discards the staged edits.
        if matches!(
            &self.reloading,
            Some((_, super::lifecycle::Reload::Revert(_)))
        ) {
            return false;
        }
        if self.has_unsaved_changes() {
            self.ask_transition(Transition::CloseWindow);
            return true;
        }
        // Copies for other apps are released first; a changed one is
        // asked about before ArcForge quits.
        self.hold_exit()
    }

    /// Whether a window that [`Self::hold_window_close`] keeps open has
    /// something to ask or to say. Otherwise it only ends its work.
    #[must_use]
    pub fn close_needs_answer(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.finder_drop_review_pending() {
            return true;
        }
        self.modal_archive_alert_pending()
            || self.native_picker_pending()
            || self.new_archive_asks()
            || self.post_actions.has_failed()
            || self.temporary.asks()
    }

    pub(super) fn apply_save(
        &mut self,
        report: EditReport,
        path: &Path,
        view: Result<(Arc<PreparedDocument>, Vec<ViewRow>), arcforge_core::archive::ArchiveError>,
    ) {
        // The save wrote any typed comment; the editor was disabled meanwhile.
        self.comment_draft = None;
        match view {
            Ok((document, rows)) => {
                let name = archive_label(document.snapshot.path());
                self.selected = None;
                self.selected_entries.clear();
                self.selection_anchor = None;
                self.clear_preview();
                self.extraction = super::ExtractionDialog::default();
                // The rows were built for the view the save started in.
                let mode = self.view_mode;
                self.install_document(document, rows, String::new(), mode);
                self.status = saved_status(&name, &report);
                self.error = (!report.post_commit_warnings.is_empty())
                    .then(|| super::escape_display(&report.post_commit_warnings.join(" ")));
            }
            Err(error) => {
                self.status = format!("Saved {}", super::native_path::bounded(path));
                self.error = Some(format!(
                    "Could not display the saved archive: {}",
                    super::native_path::archive_error(&error)
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FolderRelocation;

    #[test]
    fn relocation_remaps_the_moved_folder_and_everything_inside_it() {
        let moved = FolderRelocation::moved(["a/b", "a/b/c/", "x/"], "dest");
        assert_eq!(moved.remap("a/b/"), "dest/b/");
        assert_eq!(moved.remap("a/b/c/d/"), "dest/b/c/d/");
        assert_eq!(moved.remap("x/y/"), "dest/x/y/");
        assert_eq!(moved.remap("a/"), "a/");
        assert_eq!(moved.remap("a/bc/"), "a/bc/");
        let back = moved.reversed();
        assert_eq!(back.remap("dest/b/c/"), "a/b/c/");
        assert_eq!(back.remap("dest/x/"), "x/");
    }
}
