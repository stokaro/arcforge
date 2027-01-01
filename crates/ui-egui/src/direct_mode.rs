//! Direct Mode (#102): each edit of the open archive is saved over its file
//! at once, by the same verified save as Save. The mode belongs to the open
//! archive: it is off when an archive opens, and only an archive the core
//! offers it for can turn it on (`ArchiveSnapshot::direct_mode`, which
//! `afc info` reports too). Undo is off while it is on. Staged
//! changes are saved or discarded through an alert before the mode turns on
//! or off; the mode never writes them by itself.

use std::collections::HashMap;

use super::jobs::SaveDestination;
use super::lifecycle::{PendingTransition, Prompt, Stage, Transition};
use super::{ArchiveWorkspace, RowKey};

/// What the window says while Direct Mode is on: the macOS subtitle, and
/// the status bar elsewhere.
pub(super) const ACTIVE: &str = "Direct Mode: each change is saved at once";

/// The longer explanation for tooltips and the status line.
pub(super) const EXPLANATION: &str =
    "Each change is saved to the archive on disk at once. Undo is not available.";

const ON: &str = "Direct Mode is on. Each change is saved to the archive on disk at once, and Undo is not available.";
const OFF: &str = "Direct Mode is off. Changes are staged until you save them.";

/// The end of a failed save's status in Direct Mode: what happened to the
/// archive and to the change.
pub(super) const NOT_SAVED: &str = "Direct Mode did not save the change. The archive on disk is unchanged, and the change is still staged: Save to try again, or Revert to Saved to drop it.";

impl ArchiveWorkspace {
    /// Whether Direct Mode can turn on or off now: never while something
    /// runs, and on only for an archive it is offered for that has not
    /// changed on disk.
    pub(super) fn can_toggle_direct_mode(&self) -> bool {
        self.has(arcforge_core::EditionFeature::Editing)
            && self.transition.is_none()
            && self.workspace_idle()
            && self.document.as_ref().is_some_and(|document| {
                self.direct_mode || (document.direct_mode.available && !self.source_changed)
            })
    }

    /// Why Direct Mode cannot turn on for the open archive, if it cannot.
    pub(super) fn direct_mode_unavailable(&self) -> Option<&str> {
        self.document
            .as_ref()
            .and_then(|document| document.direct_mode.reason.as_deref())
    }

    /// File > Direct Mode: ask before turning it on, and about staged
    /// changes either way.
    pub(super) fn toggle_direct_mode(&mut self, context: &egui::Context) {
        if !self.can_toggle_direct_mode() {
            return;
        }
        let on = !self.direct_mode;
        if self.has_unsaved_changes() {
            self.ask_transition(Transition::DirectMode(on));
        } else if on && self.alert_unavailable.take() == Some(self.generation) {
            // The alert could not be shown, and the user chose the mode
            // again after being told what it does.
            self.set_direct_mode(true, context);
        } else if on {
            self.transition = Some(PendingTransition {
                transition: Transition::DirectMode(true),
                stage: Stage::Ask(Prompt::EnterDirectMode),
            });
        } else {
            self.set_direct_mode(false, context);
        }
    }

    /// Turn Direct Mode on or off once the user decided. Changes still
    /// staged here are the ones the user chose not to save: they are
    /// dropped as Revert to Saved drops them.
    pub(super) fn set_direct_mode(&mut self, on: bool, context: &egui::Context) {
        self.direct_mode = on;
        self.direct_save_due = false;
        self.status = (if on { ON } else { OFF }).into();
        if self.has_unsaved_changes() {
            self.reload_document(None, context);
        }
    }

    /// The archive was closed or another one opened: Direct Mode ends.
    pub(super) fn end_direct_mode(&mut self) {
        self.direct_mode = false;
        self.direct_save_due = false;
        self.direct_reselect.clear();
        self.direct_view = None;
        self.direct_refilter = false;
    }

    /// The paths of the selected items as the list shows them, staged
    /// names included; removed items have none.
    fn selected_paths(&self) -> Vec<String> {
        let Some(document) = &self.document else {
            return Vec::new();
        };
        self.selected_entries
            .iter()
            .filter_map(|id| document.entry(*id))
            .map(|entry| entry.name.display.clone())
            .chain(self.selected_folders.iter().cloned())
            .chain(self.selected_staged.iter().cloned())
            .collect()
    }

    /// Select again, in the archive a Direct Mode save wrote, the items that
    /// were selected when it started, as a file manager keeps a renamed
    /// item selected. A normal Save starts with no selection. One item is
    /// selected, shown and previewed on the next frame, as a reveal is.
    /// A save lists the archive it wrote from the top with every folder
    /// closed; in Direct Mode, which saves after each change, the list
    /// shows the folder the user was in again, with the same folders open.
    pub(super) fn reselect_after_direct_save(&mut self) {
        let view = self.direct_view.take();
        // An archive can hold several entries with one path; as many are
        // selected again as were selected.
        let mut paths: HashMap<String, usize> = HashMap::new();
        for path in std::mem::take(&mut self.direct_reselect) {
            *paths.entry(path).or_default() += 1;
        }
        if !self.direct_mode {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        if let Some((folder, expanded)) = view {
            let folder =
                folder.filter(|folder| document.folders.iter().any(|known| known == folder));
            if folder.is_some() || !expanded.is_empty() {
                self.folder = folder;
                self.expanded_folders = expanded;
                self.direct_refilter = true;
            }
        }
        if paths.is_empty() {
            return;
        }
        // Folders are listed by path, files by entry.
        let mut keys: Vec<RowKey> = document
            .folders
            .iter()
            .filter(|folder| paths.contains_key(*folder))
            .map(|folder| RowKey::Folder(folder.to_owned()))
            .collect();
        for entry in &document.snapshot.entries {
            if entry.is_directory {
                continue;
            }
            if let Some(left) = paths.get_mut(&entry.name.display)
                && *left > 0
            {
                *left -= 1;
                keys.push(RowKey::Entry(entry.id));
            }
        }
        match keys.as_slice() {
            [] => {}
            [key] => self.reveal_after_filter = Some(key.clone()),
            [first, ..] => {
                for key in &keys {
                    self.mark_row(key, true);
                }
                self.selection_anchor = Some(first.clone());
            }
        }
    }

    /// Save the change Direct Mode waits to write, once nothing else runs
    /// and no new name is being typed. Called once per frame.
    pub(super) fn service_direct_save(&mut self, context: &egui::Context) {
        if !self.direct_mode {
            return;
        }
        let Some(document) = &self.document else {
            self.end_direct_mode();
            return;
        };
        // Revert can open a file Direct Mode is not offered for.
        if !document.direct_mode.available {
            let reason = document.direct_mode.reason.clone().unwrap_or_default();
            self.end_direct_mode();
            self.status = format!("Direct Mode is off. {reason}");
            return;
        }
        if !self.direct_save_due {
            return;
        }
        if !self.has_staged_edits() {
            self.direct_save_due = false;
            return;
        }
        // A new folder keeps its name, and a name being typed is part of
        // the same change.
        if self.inline_rename.is_some()
            || self.created_folder.is_some()
            || self.transition.is_some()
            || self.edit_pending
        {
            return;
        }
        // Another program changed the file: the change stays staged, and
        // the banner offers Reopen.
        if self.source_changed {
            self.direct_save_due = false;
            self.status = NOT_SAVED.into();
            return;
        }
        if !self.toolbar_state().can_save {
            return;
        }
        self.start_direct_save(context);
    }

    /// Take a fresh view for each attempt. A failed replacement leaves the
    /// edit staged and the user may change the selection before retrying.
    pub(super) fn start_direct_save(&mut self, context: &egui::Context) {
        self.direct_save_due = false;
        self.direct_reselect = self.selected_paths();
        self.direct_view = Some((
            self.applied_folder.clone(),
            self.applied_expanded_folders.clone(),
        ));
        self.start_save(SaveDestination::ReplaceSource, context);
    }
}
