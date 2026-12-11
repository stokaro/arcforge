//! New Folder: stage an empty folder, then select it and open its name
//! editor, as file managers do.

use std::collections::BTreeSet;

use super::jobs::PreparedDocument;
use super::{ArchiveWorkspace, RowKey, edits::EditAction, row_key};

/// The platform file manager's name for a new folder, and how it numbers
/// the next one when the name is taken.
#[cfg(target_os = "macos")]
const DEFAULT_NAME: &str = "untitled folder";
#[cfg(target_os = "windows")]
const DEFAULT_NAME: &str = "New folder";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const DEFAULT_NAME: &str = "Untitled Folder";

/// The inspector note for a selected folder that is staged but not saved.
pub(super) const NEW_FOLDER_NOTE: &str = "Not saved yet. Save adds this folder to the archive.";

fn numbered(number: usize) -> String {
    if cfg!(target_os = "windows") {
        format!("{DEFAULT_NAME} ({number})")
    } else {
        format!("{DEFAULT_NAME} {number}")
    }
}

/// The first default name that no file or folder in `parent` uses. The
/// check ignores case; the core repeats it under the full portable rules.
pub(super) fn default_folder_name(document: &PreparedDocument, parent: &str) -> String {
    // Collect the names inside `parent` once, then try the candidates.
    let parent = parent.to_lowercase();
    let mut taken = BTreeSet::new();
    let mut add = |path: &str| {
        let path = path.to_lowercase();
        if let Some(child) = path.strip_prefix(&parent)
            && let Some(name) = child.split('/').next()
            && !name.is_empty()
        {
            taken.insert(name.to_owned());
        }
    };
    for folder in &document.folders {
        add(folder);
    }
    for entry in &document.snapshot.entries {
        if document.entry(entry.id).is_some() {
            add(&entry.name.display);
        }
    }
    std::iter::once(DEFAULT_NAME.to_owned())
        .chain((2..).map(numbered))
        .find(|name| !taken.contains(&name.to_lowercase()))
        .expect("an unused folder name")
}

impl ArchiveWorkspace {
    /// Stage a new folder inside the one selected folder, otherwise in the
    /// open folder, like Paste.
    pub(super) fn new_folder(&mut self, context: &egui::Context) {
        if !self.has(arcforge_core::EditionFeature::Editing) {
            return;
        }
        if !self.toolbar_state().can_new_folder {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        let parent = self
            .selected_folder_path(&document)
            .or_else(|| self.folder.clone())
            .map(|path| format!("{}/", path.trim_end_matches('/')))
            .filter(|path| path != "/")
            .unwrap_or_default();
        let name = default_folder_name(&document, &parent);
        self.edit(EditAction::NewFolder { parent, name }, context);
    }

    /// Select the folder a New Folder step added and open its name editor.
    pub(super) fn name_created_folder(&mut self, folder: &str, context: &egui::Context) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let key = RowKey::Folder(folder.to_owned());
        let index = self
            .rows
            .iter()
            .position(|row| row_key(&document, *row) == key);
        match index {
            Some(index) => {
                self.select_row(index, egui::Modifiers::NONE);
                if self.toolbar_state().can_new_folder && self.rename_selection_available() {
                    self.open_name_editor(true, context);
                }
            }
            // The rows are being rebuilt; try again when they arrive.
            None if self.current.is_some() => self.created_folder = Some(folder.to_owned()),
            // A search hides the new row. Clear it so the row can be named.
            None if !self.query.is_empty() => {
                self.query.clear();
                self.filter(context);
                self.created_folder = Some(folder.to_owned());
            }
            None => {
                self.status = format!(
                    "Added {}. It is not listed because the archive has too many folders to show.",
                    folder.trim_end_matches('/')
                );
            }
        }
    }
}
