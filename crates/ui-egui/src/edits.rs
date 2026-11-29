use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use arcforge_core::archive::{
    ArchiveEdits, ArchiveError, ArchiveSnapshot, EditReport, EntryId, Renames, Utf8Conversion,
    Utf8Conversions,
};

use super::jobs::{PreparedDocument, SaveDestination, Task, ViewMode, ViewRow};
use super::{ArchiveWorkspace, NativePickerPurpose, RowKey, archive_label};

pub(super) const DISCARD_MODAL_ID: &str = "discard-staged-edits";
const MAX_HISTORY_BYTES: usize = 64 * 1024 * 1024;

pub(super) enum EditAction {
    Delete {
        ids: BTreeSet<EntryId>,
        folders: BTreeSet<String>,
    },
    Rename {
        key: RowKey,
        name: String,
    },
    Undo,
    Redo,
    /// Rebind the staged edits to the file on disk when its metadata revision
    /// is unchanged (only its date or identity changed).
    Revalidate,
}

#[derive(Clone, Default)]
pub(super) struct EditHistory {
    pub removed: BTreeSet<EntryId>,
    renamed: Renames,
    utf8: Utf8Conversions,
    undo: VecDeque<EditBatch>,
    redo: Vec<EditBatch>,
    undo_bytes: usize,
}

#[derive(Clone)]
struct EditBatch {
    change: ChangeBatch,
    bytes: usize,
}

#[derive(Clone)]
enum ChangeBatch {
    Delete(Arc<[EntryId]>),
    Convert(Arc<[ConvertedEntry]>),
    Rename {
        names: Arc<[RenamedEntry]>,
        folder: Option<FolderRelocation>,
    },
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

#[derive(Clone)]
pub(super) struct FolderRelocation {
    from: Arc<str>,
    to: Arc<str>,
}

impl FolderRelocation {
    pub fn new(old: &str, name: &str) -> Self {
        let old = old.trim_end_matches('/');
        let to = old.rsplit_once('/').map_or_else(
            || format!("{name}/"),
            |(parent, _)| format!("{parent}/{name}/"),
        );
        Self {
            from: Arc::from(format!("{old}/")),
            to: Arc::from(to),
        }
    }

    fn reversed(&self) -> Self {
        Self {
            from: self.to.clone(),
            to: self.from.clone(),
        }
    }

    pub fn remap(&self, path: &str) -> String {
        path.strip_prefix(&*self.from)
            .map_or_else(|| path.to_owned(), |suffix| format!("{}{suffix}", self.to))
    }
}

impl EditHistory {
    pub fn changes(&self) -> ArchiveEdits<'_> {
        ArchiveEdits {
            removed: &self.removed,
            renamed: &self.renamed,
            utf8: &self.utf8,
        }
    }

    pub fn is_dirty(&self) -> bool {
        !self.removed.is_empty() || !self.renamed.is_empty() || !self.utf8.is_empty()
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
                .checked_add(size_of::<ConvertedEntry>())
                .and_then(|value| value.checked_add(after.retained_bytes()))
                .and_then(|value| {
                    value.checked_add(before.as_ref().map_or(0, Utf8Conversion::retained_bytes))
                })
                .filter(|value| *value <= MAX_HISTORY_BYTES)
                .ok_or_else(|| {
                    ArchiveError::LimitExceeded(
                        "filename conversion exceeds the undo history limit".into(),
                    )
                })?;
            changes.push(ConvertedEntry { id, before, after });
        }
        if !changes.is_empty() {
            self.record(EditBatch {
                change: ChangeBatch::Convert(changes.into()),
                bytes,
            });
        }
        Ok(())
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn delete(&mut self, ids: BTreeSet<EntryId>) {
        let added: Arc<[EntryId]> = ids
            .difference(&self.removed)
            .copied()
            .collect::<Vec<_>>()
            .into();
        if !added.is_empty() {
            let bytes = added.len() * size_of::<EntryId>();
            self.record(EditBatch {
                change: ChangeBatch::Delete(added),
                bytes,
            });
        }
    }

    pub fn rename(
        &mut self,
        names: Renames,
        source: &ArchiveSnapshot,
        folder: Option<FolderRelocation>,
    ) -> Result<Option<FolderRelocation>, ArchiveError> {
        let mut deltas = Vec::new();
        let mut bytes = 0_usize;
        for (id, name) in names {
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
                bytes += size_of::<RenamedEntry>()
                    + before.as_deref().map_or(0, str::len)
                    + after.as_deref().map_or(0, str::len);
                if bytes > MAX_HISTORY_BYTES {
                    return Err(ArchiveError::LimitExceeded(
                        "this rename exceeds the undo history limit".into(),
                    ));
                }
                deltas.push(RenamedEntry { id, before, after });
            }
        }
        if deltas.is_empty() {
            return Ok(None);
        }
        self.record(EditBatch {
            change: ChangeBatch::Rename {
                names: deltas.into(),
                folder: folder.clone(),
            },
            bytes,
        });
        Ok(folder)
    }

    fn record(&mut self, batch: EditBatch) {
        self.apply(&batch, true);
        self.redo.clear();
        while self.undo_bytes + batch.bytes > MAX_HISTORY_BYTES {
            let oldest = self
                .undo
                .pop_front()
                .expect("new edit fits the history budget");
            self.undo_bytes -= oldest.bytes;
        }
        self.undo_bytes += batch.bytes;
        self.undo.push_back(batch);
    }

    fn apply(&mut self, batch: &EditBatch, forward: bool) -> Option<FolderRelocation> {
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
            ChangeBatch::Delete(ids) => {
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
        (report.entries_renamed, "renamed", "renamed"),
        (report.entries_removed, "removed", "removed"),
    ] {
        if count != 0 {
            let label = if count == 1 { singular } else { plural };
            status.push_str(&format!(" · {count} {label}"));
        }
    }
    status
}

pub(super) enum DiscardAction {
    Open(PathBuf),
    CloseArchive,
    CloseWindow,
}

impl ArchiveWorkspace {
    pub(super) fn has_staged_edits(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|doc| doc.edits.is_dirty())
    }

    pub(super) fn delete_selection(&mut self, context: &egui::Context) {
        if self.toolbar_state().can_delete {
            self.edit(
                EditAction::Delete {
                    ids: self.selected_entries.clone(),
                    folders: self.selected_folders.clone(),
                },
                context,
            );
        }
    }

    pub(super) fn edit(&mut self, action: EditAction, context: &egui::Context) {
        let Some(document) = self.document.clone() else {
            return;
        };
        if !self.next_generation() {
            return;
        }
        self.submit(
            Task::Edit {
                document,
                action,
                query: self.applied_query.clone(),
                folder: self.applied_folder.clone(),
                mode: self.applied_view_mode,
                expanded: self.applied_expanded_folders.clone(),
            },
            true,
            "Updating staged changes…",
            context,
        );
        self.edit_pending = self.current.is_some();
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
            self.selected_folders = self
                .selected_folders
                .iter()
                .map(|path| relocation.remap(path))
                .collect();
            if let Some(path) = &mut self.selected_folder {
                *path = relocation.remap(path);
            }
            if let Some(RowKey::Folder(path)) = &mut self.selection_anchor {
                *path = relocation.remap(path);
            }
            for path in self.navigation.iter_mut().flatten() {
                *path = relocation.remap(path);
            }
        }
        let valid_folder = |path: &String| document.folders.binary_search(path).is_ok();
        self.selected_folders.retain(valid_folder);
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
            })
        {
            self.selection_anchor = None;
        }
        self.navigation
            .retain(|item| item.as_ref().is_none_or(valid_folder));
        if let Some(index) = self.navigation.iter().rposition(|item| *item == folder) {
            self.navigation_index = index;
        } else {
            self.navigation.push(folder.clone());
            self.navigation_index = self.navigation.len() - 1;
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
        if self.toolbar_state().can_save_as {
            self.native_picker_request = Some(NativePickerPurpose::SaveAs);
        }
    }

    /// Save over the opened archive, or ask for a new name when the provider
    /// can only write copies.
    pub(super) fn save(&mut self, context: &egui::Context) {
        let state = self.toolbar_state();
        if state.can_save {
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
        if !self.next_generation() {
            return;
        }
        let status = if destination == SaveDestination::ReplaceSource {
            "Writing, verifying and replacing the archive…"
        } else {
            "Writing and verifying the ZIP…"
        };
        self.submit(
            Task::Save {
                document,
                destination,
            },
            true,
            status,
            context,
        );
        if self.current.is_some() {
            self.saving = Some(false);
        }
    }

    /// Open the current document's file again. Staged edits ask first.
    /// Open the current document's file again. After a source conflict with
    /// staged edits, first try to keep them on a file whose entries and
    /// headers are unchanged. Otherwise opening asks before discarding edits.
    pub(super) fn reopen(&mut self, context: &egui::Context) {
        if self.source_changed
            && self.has_staged_edits()
            && self.discard.is_none()
            && !self.edit_pending
        {
            self.edit(EditAction::Revalidate, context);
            self.revalidating = self.edit_pending;
            if self.revalidating {
                self.status = "Checking whether the archive's contents changed…".into();
            }
        } else if let Some(path) = self
            .document
            .as_ref()
            .map(|document| document.snapshot.path().to_path_buf())
        {
            self.open(path, context);
        }
    }

    /// The revalidation reply: keep the edits, or ask before discarding them.
    pub(super) fn finish_revalidation(&mut self, kept: bool) {
        if kept {
            self.source_changed = false;
            self.error = None;
            self.status = "The archive on disk still has the same entries and headers. Your staged changes still apply.".into();
        } else if let Some(document) = &self.document {
            self.status = "The archive's contents changed on disk.".into();
            self.discard = Some(DiscardAction::Open(document.snapshot.path().to_path_buf()));
        }
    }

    /// True if the viewport must remain open for a result or a user decision.
    pub(super) fn hold_window_close(&mut self) -> bool {
        if self.file_job_active() {
            self.cancel();
            self.extraction.open |= self.extraction_active();
            return true;
        }
        if self.native_picker_pending() {
            return true;
        }
        if self.edit_pending {
            self.cancel();
        }
        if self.has_staged_edits() {
            self.discard = Some(DiscardAction::CloseWindow);
            return true;
        }
        false
    }

    pub(super) fn discard_window(&mut self, context: &egui::Context) {
        if self.discard.is_none() {
            return;
        }
        let name = self.document.as_ref().map_or_else(
            || "the archive".into(),
            |document| archive_label(document.snapshot.path()),
        );
        let decision = egui::Modal::new(egui::Id::unique(DISCARD_MODAL_ID)).show(context, |ui| {
            ui.set_width(330.0);
            ui.heading("Discard unsaved changes?");
            ui.label(format!("Unsaved changes in {name} will be lost."));
            ui.add_space(8.0);
            let mut discard = false;
            let mut cancel = false;
            super::dialog_actions(ui, |ui| {
                discard = ui.button("Discard Changes").clicked();
                cancel = ui.button("Cancel").clicked();
            });
            (discard, cancel)
        });
        if decision.inner.0 {
            match self.discard.take() {
                Some(DiscardAction::Open(path)) => self.open_document(path, context),
                Some(DiscardAction::CloseArchive) => self.close_document(),
                Some(DiscardAction::CloseWindow) => {
                    self.close_document();
                    context.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                None => {}
            }
        } else if decision.inner.1 || decision.should_close() {
            self.discard = None;
        }
    }

    pub(super) fn apply_save(
        &mut self,
        report: EditReport,
        view: Result<(Arc<PreparedDocument>, Vec<ViewRow>), arcforge_core::archive::ArchiveError>,
    ) {
        match view {
            Ok((document, rows)) => {
                let name = archive_label(document.snapshot.path());
                self.selected = None;
                self.selected_entries.clear();
                self.selection_anchor = None;
                self.clear_preview();
                self.extraction = super::ExtractionDialog::default();
                self.install_document(document, rows, String::new(), ViewMode::Outline);
                self.status = saved_status(&name, &report);
                self.error = (!report.post_commit_warnings.is_empty())
                    .then(|| report.post_commit_warnings.join(" "));
            }
            Err(error) => {
                self.status = format!("Saved {}", super::bounded_display(&report.destination));
                self.error = Some(format!("Could not display the saved archive: {error}"));
            }
        }
    }
}
