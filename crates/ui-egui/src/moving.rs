//! Moving files and folders between folders of the archive. BetterZip uses
//! the navigation bar and folders as drop targets, and has Cut and Paste in
//! the Edit menu. Both stage one undo step through the shared core plan.

use std::collections::BTreeSet;
use std::sync::{Arc, Weak};

use arcforge_core::archive::ArchiveSnapshot;

use super::edits::EditAction;
use super::jobs::{PreparedDocument, ViewRow};
use super::{ArchiveWorkspace, RowKey};

/// What a row drag carries: the dragged rows of one document generation.
pub(super) struct MovePayload {
    generation: u64,
    keys: Vec<RowKey>,
    /// The dragged folders' paths, which cannot receive the drop.
    folders: BTreeSet<String>,
}

impl MovePayload {
    pub(super) fn len(&self) -> usize {
        self.keys.len()
    }
}

/// Rows chosen by Cut, waiting for Paste. They stay valid across edits of
/// the same opened file; entry IDs are stable and folder paths are checked
/// again when pasted.
pub(super) struct CutItems {
    source: Weak<ArchiveSnapshot>,
    keys: Vec<RowKey>,
}

impl ArchiveWorkspace {
    pub(super) fn can_move(&self) -> bool {
        self.toolbar_state().can_move
    }

    /// Something was cut from the opened archive and can be pasted.
    pub(super) fn has_cut_items(&self) -> bool {
        self.cut_items.as_ref().is_some_and(|cut| {
            self.document.as_ref().is_some_and(|document| {
                cut.source
                    .upgrade()
                    .is_some_and(|source| Arc::ptr_eq(&source, &document.source))
            })
        })
    }

    /// The selected rows as move targets.
    pub(super) fn selected_keys(&self) -> Vec<RowKey> {
        self.selected_entries
            .iter()
            .map(|id| RowKey::Entry(*id))
            .chain(
                self.selected_folders
                    .iter()
                    .map(|path| RowKey::Folder(path.clone())),
            )
            .collect()
    }

    /// Start a drag from a row: the selection if the row is selected,
    /// otherwise the row alone, which becomes the selection.
    pub(super) fn drag_payload(&mut self, key: &RowKey, index: usize) -> Option<MovePayload> {
        if !self.can_move() {
            return None;
        }
        if !self.row_selected(key) {
            self.select_row(index, egui::Modifiers::NONE);
        }
        let keys = self.selected_keys();
        let folders = dragged_folders(self.document.as_ref()?, &keys);
        (!keys.is_empty()).then_some(MovePayload {
            generation: self.generation,
            keys,
            folders,
        })
    }

    /// Paint drop feedback on a folder row and return a drop onto it.
    pub(super) fn folder_drop(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        folder: &str,
    ) -> Option<(Arc<MovePayload>, String)> {
        let hovered = response.dnd_hover_payload::<MovePayload>()?;
        // A dragged folder, or a folder inside one, cannot take the drop.
        if hovered.generation != self.generation || inside_any(&hovered.folders, folder) {
            return None;
        }
        #[cfg(feature = "native-capture")]
        {
            self.capture_drop_target = Some(folder.trim_end_matches('/').to_owned());
        }
        ui.painter().rect_stroke(
            response.rect.shrink(1.0),
            4,
            egui::Stroke::new(2.0, super::selection_color()),
            egui::StrokeKind::Inside,
        );
        response
            .dnd_release_payload::<MovePayload>()
            .map(|payload| (payload, folder.trim_end_matches('/').to_owned()))
    }

    /// Show what is being dragged next to the pointer.
    pub(super) fn drag_badge(&self, context: &egui::Context) {
        let Some(payload) = egui::DragAndDrop::payload::<MovePayload>(context) else {
            return;
        };
        let Some(pointer) = context.pointer_interact_pos() else {
            return;
        };
        let text = match payload.len() {
            1 => "Move 1 item".to_owned(),
            count => format!("Move {count} items"),
        };
        egui::Area::new(egui::Id::unique("archive_move_badge"))
            .order(egui::Order::Tooltip)
            .fade_in(false)
            .fixed_pos(pointer + egui::vec2(14.0, 10.0))
            .interactable(false)
            .show(context, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(text);
                });
            });
    }

    /// Move a dropped payload into `destination`.
    pub(super) fn drop_payload(
        &mut self,
        payload: &MovePayload,
        destination: String,
        context: &egui::Context,
    ) {
        if payload.generation == self.generation {
            self.move_items(payload.keys.clone(), destination, context);
        }
    }

    pub(super) fn move_items(
        &mut self,
        keys: Vec<RowKey>,
        destination: String,
        context: &egui::Context,
    ) {
        if self.can_move() && !keys.is_empty() {
            self.edit(EditAction::Move { keys, destination }, context);
        }
    }

    /// Edit > Cut outside a text field: remember the selection for Paste.
    /// The paths also go to the clipboard, as file managers do, so the
    /// platform's Paste shortcut reaches the archive.
    pub(super) fn cut_selection(&mut self, context: &egui::Context) {
        let Some(document) = &self.document else {
            return;
        };
        if !self.can_move() || self.selection_count() == 0 {
            return;
        }
        let keys = self.selected_keys();
        let paths = keys
            .iter()
            .filter_map(|key| key_path(document, key))
            .collect::<Vec<_>>();
        context.copy_text(paths.join("\n"));
        self.status = match keys.len() {
            1 => "Cut 1 item. Select a folder and choose Paste to move it.".into(),
            count => format!("Cut {count} items. Select a folder and choose Paste to move them."),
        };
        self.cut_items = Some(CutItems {
            source: Arc::downgrade(&document.source),
            keys,
        });
    }

    /// Edit > Paste outside a text field: move cut rows into the selected
    /// folder, or into the open folder when no single folder is selected.
    /// Returns false when nothing was cut from this archive.
    pub(super) fn paste_items(&mut self, context: &egui::Context) -> bool {
        let Some(document) = self.document.clone() else {
            return false;
        };
        if !self.has_cut_items() {
            self.cut_items = None;
            return false;
        }
        // Keep the cut items for a later Paste while the archive is busy or
        // changed on disk.
        if !self.can_move() {
            self.status =
                "Paste is not available while the archive is busy or changed on disk.".into();
            return true;
        }
        let Some(cut) = self.cut_items.take() else {
            return false;
        };
        // A cut folder that is still selected is not its own destination.
        let cut_folders = dragged_folders(&document, &cut.keys);
        let destination = self
            .selected_folder_path(&document)
            .filter(|path| !inside_any(&cut_folders, path))
            .or_else(|| self.folder.clone())
            .unwrap_or_default();
        self.move_items(
            cut.keys,
            destination.trim_end_matches('/').to_owned(),
            context,
        );
        true
    }

    /// Keep cut folders pointing at the same folders after a rename, move,
    /// Undo or Redo changed their paths.
    pub(super) fn relocate_cut_items(&mut self, relocation: &super::edits::FolderRelocation) {
        if let Some(cut) = &mut self.cut_items {
            for key in &mut cut.keys {
                if let RowKey::Folder(path) = key {
                    *path = relocation.remap(path);
                }
            }
        }
    }

    /// The one selected folder, as a folder row or a directory entry.
    pub(super) fn selected_folder_path(&self, document: &PreparedDocument) -> Option<String> {
        if self.selection_count() != 1 {
            return None;
        }
        if let Some(folder) = self.selected_folders.first() {
            return Some(folder.clone());
        }
        let entry = document.entry(*self.selected_entries.first()?)?;
        entry.is_directory.then(|| entry.name.display.clone())
    }
}

/// The folder a row stands for, as a drop target.
pub(super) fn row_folder(document: &PreparedDocument, row: ViewRow) -> Option<&str> {
    if let Some(folder) = row.folder {
        return Some(&document.folders[folder]);
    }
    let entry = &document.snapshot.entries[row.entry?];
    entry.is_directory.then_some(entry.name.display.as_str())
}

/// The folder paths among `keys`, each ending in a slash.
fn dragged_folders(document: &PreparedDocument, keys: &[RowKey]) -> BTreeSet<String> {
    keys.iter()
        .filter_map(|key| match key {
            RowKey::Folder(path) => Some(path.clone()),
            RowKey::Entry(id) => document
                .entry(*id)
                .filter(|entry| entry.is_directory)
                .map(|entry| entry.name.display.clone()),
        })
        .map(|path| format!("{}/", path.trim_end_matches('/')))
        .collect()
}

/// True when `folder` is one of `folders` or lies inside one.
fn inside_any(folders: &BTreeSet<String>, folder: &str) -> bool {
    let folder = format!("{}/", folder.trim_end_matches('/'));
    folder
        .match_indices('/')
        .any(|(offset, _)| folders.contains(&folder[..=offset]))
}

fn key_path(document: &PreparedDocument, key: &RowKey) -> Option<String> {
    match key {
        RowKey::Entry(id) => document.entry(*id).map(|entry| entry.name.display.clone()),
        RowKey::Folder(path) => Some(path.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_inside_a_dragged_folder_is_covered() {
        let folders = BTreeSet::from(["Docs/".to_owned(), "a/b/".to_owned()]);
        for folder in ["Docs", "Docs/", "Docs/Images/", "a/b", "a/b/c/d/"] {
            assert!(inside_any(&folders, folder), "{folder}");
        }
        for folder in ["", "Doc", "Docs2/", "a/", "a/bc/"] {
            assert!(!inside_any(&folders, folder), "{folder}");
        }
    }
}
