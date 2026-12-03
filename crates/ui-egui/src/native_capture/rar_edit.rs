//! Scenes 75 to 78: edit the RAR of scene 70 and save it. One file is
//! deleted and another renamed; Save As over an existing RAR asks the
//! native review, which the observer cancels; Save As to a new name writes
//! the edits and opens the saved copy.

use std::path::Path;

use super::super::edits::EditAction;
use super::super::{PreparedDocument, RowKey};
use super::rar::RAR_FIXTURE;
use super::{
    ArchiveWorkspace, EntryId, ReadyInputAlert, ReadyRarEdit, ReadyScene, Scene, ViewMode,
    WorkspaceCommand,
};

/// The folders the scenes expand, so both edits are in view.
const RAR_FOLDERS: [&str; 3] = ["Field Notes/", "Field Notes/Data/", "Field Notes/Journal/"];
const RAR_REMOVED: &str = "Field Notes/Journal/2026-11-28.txt";
const RAR_RENAMED: &str = "Field Notes/README.txt";
const RAR_NEW_NAME: &str = "About.txt";
const RAR_RENAMED_PATH: &str = "Field Notes/About.txt";
/// A copy of rars's `rar50/multifile.rar`, which scene 76 would replace.
pub(super) const RAR_REVIEW_TARGET: &str = "Field Notes copy.rar";
/// The new file scene 78 saves.
pub(super) const RAR_SAVED_COPY: &str = "Field Notes edited.rar";
const CANCELED_STATUS: &str = "Save cancelled. Your changes are still staged.";

impl ArchiveWorkspace {
    pub(crate) fn prepare_rar_edit_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        let source = saved_copy.with_file_name(RAR_FIXTURE);
        match scene {
            Scene::RarStagedEdit => self.prepare_rar_staged_edit(context, &source),
            Scene::RarSaveReview => self.prepare_rar_save_review(
                context,
                &source,
                &saved_copy.with_file_name(RAR_REVIEW_TARGET),
            ),
            Scene::RarSaveCanceled => self.prepare_rar_save_canceled(&source),
            _ => self.prepare_rar_saved_copy(context, &saved_copy.with_file_name(RAR_SAVED_COPY)),
        }
    }

    /// Scene 74's alert closes first. The RAR opens again, both edits are
    /// staged through the ordinary commands, and the renamed file is
    /// selected with its CRC-checked preview.
    fn prepare_rar_staged_edit(
        &mut self,
        context: &egui::Context,
        source: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.open_failure.is_some() {
            return Ok(None);
        }
        // The error scene 74 left stays until the open replaces it.
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == source)
        else {
            if self.capture_rar_edit_open_requested {
                return Err(format!(
                    "{RAR_FIXTURE} did not open again: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            if self.has_unsaved_changes() {
                return Err("the RAR to edit must replace a clean document".into());
            }
            self.capture_rar_edit_open_requested = true;
            self.open(source.to_path_buf(), context);
            return Ok(None);
        };
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", Scene::RarStagedEdit.name()));
        }
        if self.expand_rar_folders(context)? {
            return Ok(None);
        }
        let entry_id = |name: &str| {
            document
                .snapshot
                .entries
                .iter()
                .find(|entry| entry.name.display == name)
                .map(|entry| entry.id)
                .ok_or_else(|| format!("{RAR_FIXTURE} lacks {name}"))
        };
        if document.edits.removed.is_empty() {
            if document.renamed_count != 0 {
                return Err("the RAR rename was staged before the deletion".into());
            }
            if self.selected != Some(entry_id(RAR_REMOVED)?) || self.selection_count() != 1 {
                if !self.capture_select_row_path(RAR_REMOVED) {
                    return Err(format!("{RAR_REMOVED} is not in the Outline rows"));
                }
                return Ok(None);
            }
            if !self.toolbar_state().can_delete {
                return Err(format!("{RAR_REMOVED} cannot be deleted"));
            }
            self.dispatch_command(WorkspaceCommand::DeleteSelected, context);
            return Ok(None);
        }
        if document.renamed_count == 0 {
            self.edit(
                EditAction::Rename {
                    key: RowKey::Entry(entry_id(RAR_RENAMED)?),
                    name: RAR_NEW_NAME.into(),
                },
                context,
            );
            return Ok(None);
        }
        if document.edits.removed.len() != 1 || document.renamed_count != 1 {
            return Err("the RAR capture staged other edits".into());
        }
        // The prepared snapshot carries the staged name.
        if !self.select_rar_renamed(context, entry_id(RAR_RENAMED_PATH)?)? {
            return Ok(None);
        }
        Ok(Some(ReadyScene::RarEdit(
            self.rar_edit_record(&document, None),
        )))
    }

    /// Save As over the existing RAR. The worker writes and verifies the
    /// stage, then asks the native review; the observer cancels it.
    fn prepare_rar_save_review(
        &mut self,
        context: &egui::Context,
        source: &Path,
        target: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("could not show the RAR Save review: {error}"));
        }
        let document = self.staged_rar(source)?;
        if let Some(alert) = self.capture_save_review_alert() {
            return Ok(Some(ReadyScene::RarEdit(
                self.rar_edit_record(&document, Some(alert.into())),
            )));
        }
        if self.current.is_some() {
            return Ok(None);
        }
        if self.capture_rar_review_requested {
            return Err(format!(
                "Save As over {RAR_REVIEW_TARGET} asked no review: {}",
                self.status
            ));
        }
        if !self.toolbar_state().can_save_as {
            return Err("Save As is unavailable for the staged RAR edits".into());
        }
        self.capture_rar_review_requested = true;
        self.start_save_as(target.to_path_buf(), context);
        Ok(None)
    }

    /// The canceled review leaves the edits staged and the source in view.
    fn prepare_rar_save_canceled(&mut self, source: &Path) -> Result<Option<ReadyScene>, String> {
        if self.save_review.is_some() || !self.capture_idle() {
            return Ok(None);
        }
        let document = self.staged_rar(source)?;
        if self.status != CANCELED_STATUS || self.error.is_some() {
            return Err(format!(
                "the RAR Save review was not canceled: {} {:?}",
                self.status, self.error
            ));
        }
        if self.capture_row_center(RAR_RENAMED_PATH).is_none() {
            return Ok(None);
        }
        Ok(Some(ReadyScene::RarEdit(
            self.rar_edit_record(&document, None),
        )))
    }

    /// Save As to a new name writes the edits without a review, since
    /// nothing is replaced; the saved copy opens with the renamed file
    /// selected.
    fn prepare_rar_saved_copy(
        &mut self,
        context: &egui::Context,
        saved: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", Scene::RarSavedCopy.name()));
        }
        if self.save_review.is_some() {
            return Err(format!("Save As to {RAR_SAVED_COPY} asked for a review"));
        }
        if self.current.is_some() {
            return Ok(None);
        }
        let document = self
            .document
            .clone()
            .ok_or("the RAR capture lost its document")?;
        if document.snapshot.path() != saved {
            if self.capture_rar_copy_requested {
                return Err(format!("{RAR_SAVED_COPY} was not saved: {}", self.status));
            }
            if !document.edits.is_dirty() || !self.toolbar_state().can_save_as {
                return Err("the staged RAR edits cannot be saved".into());
            }
            self.capture_rar_copy_requested = true;
            self.start_save_as(saved.to_path_buf(), context);
            return Ok(None);
        }
        if self.capture_rar_saved_status.is_none() {
            self.capture_rar_saved_status = Some(self.status.clone());
        }
        if document.edits.is_dirty() {
            return Err(format!("{RAR_SAVED_COPY} opened with staged edits"));
        }
        if self.expand_rar_folders(context)? {
            return Ok(None);
        }
        let renamed = document
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == RAR_RENAMED_PATH)
            .ok_or_else(|| format!("{RAR_SAVED_COPY} lacks {RAR_RENAMED_PATH}"))?
            .id;
        if !self.select_rar_renamed(context, renamed)? {
            return Ok(None);
        }
        Ok(Some(ReadyScene::RarEdit(
            self.rar_edit_record(&document, None),
        )))
    }

    /// The source RAR, still open with the deletion and rename of scene 75.
    fn staged_rar(&self, source: &Path) -> Result<std::sync::Arc<PreparedDocument>, String> {
        let document = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == source)
            .ok_or_else(|| format!("{RAR_FIXTURE} is no longer open"))?;
        if document.edits.removed.len() != 1 || document.renamed_count != 1 {
            return Err("the RAR lost its staged deletion and rename".into());
        }
        Ok(document)
    }

    /// Expand the archive's folders in the unfiltered Outline. Returns
    /// whether the rows are being rebuilt.
    fn expand_rar_folders(&mut self, context: &egui::Context) -> Result<bool, String> {
        if self.view_mode != ViewMode::Outline || !self.query.is_empty() || self.folder.is_some() {
            return Err("the RAR capture requires the unfiltered Outline".into());
        }
        let mut expanded = false;
        for folder in RAR_FOLDERS {
            expanded |= self.expanded_folders.insert(folder.to_owned());
        }
        if expanded {
            self.filter(context);
        }
        Ok(expanded)
    }

    /// Select the renamed file in the File tab and wait for its CRC-checked
    /// text preview and its drawn row.
    fn select_rar_renamed(&mut self, context: &egui::Context, id: EntryId) -> Result<bool, String> {
        if self.selected != Some(id) || self.selection_count() != 1 {
            if !self.capture_select_row_path(RAR_RENAMED_PATH) {
                return Err(format!("{RAR_RENAMED_PATH} is not in the Outline rows"));
            }
            self.preview_selected(context);
            return Ok(false);
        }
        if !self.show_inspector {
            self.show_inspector = true;
            return Ok(false);
        }
        if self.inspector_tab != 0 {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(0), context);
            return Ok(false);
        }
        let Some(preview) = &self.preview else {
            self.preview_selected(context);
            return Ok(false);
        };
        if preview.preview.entry_id != id
            || !preview.preview.crc32_verified
            || preview.text_rows.is_none()
            || self.preview_hex
        {
            return Err(format!(
                "{RAR_RENAMED_PATH} did not produce a CRC-checked text preview"
            ));
        }
        // The File tab records its layout once the preview is drawn.
        Ok(self.capture_row_center(RAR_RENAMED_PATH).is_some()
            && (!self.uses_inspector_tabs() || self.capture_file_tab.is_some()))
    }

    fn rar_edit_record(
        &self,
        document: &PreparedDocument,
        alert: Option<ReadyInputAlert>,
    ) -> ReadyRarEdit {
        let capabilities = document.snapshot.capabilities();
        let mut marked_rows = Vec::new();
        let rows = self
            .rows
            .iter()
            .map(|row| {
                let path = super::super::row_full_path(document, *row);
                if let Some(mark) =
                    super::super::row_mark(document, *row, self.row_collapsed(document, *row))
                {
                    marked_rows.push(format!("{path} · {}", mark.kind.name()));
                }
                path
            })
            .collect();
        let selected = self
            .selected
            .filter(|_| self.selection_count() == 1)
            .and_then(|id| self.capture_row_path(&RowKey::Entry(id)));
        let preview_bytes = self
            .preview
            .as_ref()
            .filter(|preview| {
                Some(preview.preview.entry_id) == self.selected
                    && preview.preview.crc32_verified
                    && preview.text_rows.is_some()
            })
            .map(|preview| preview.preview.bytes.len());
        ReadyRarEdit {
            archive_name: super::super::archive_label(document.snapshot.path()),
            snapshot_id: document.snapshot.id.clone(),
            metadata_revision: document.snapshot.metadata_revision.clone(),
            provider: capabilities.provider.clone(),
            format: capabilities.format.id.clone(),
            entries: document.snapshot.entries.len(),
            rows,
            marked_rows,
            pending_deletions: document.edits.removed.len(),
            pending_renames: document.renamed_count,
            selected_entry: selected,
            preview_bytes,
            inspector_tab: self.inspector_tab,
            inspector_visible: self.show_inspector,
            inspector_layout: self.capture_file_tab,
            comment: document.properties.comment.text.clone(),
            saved_status: self.capture_rar_saved_status.clone(),
            alert,
            dirty: document.edits.is_dirty(),
            status: self.status.clone(),
            error: self.error.clone(),
        }
    }
}
