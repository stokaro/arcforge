//! What the buttons of Select by Filter do with the entries a filter takes
//! (#47): select them, extract them, or stage their deletion.
//!
//! Every button acts on the list the user saw. A preview of another state of
//! the document is refused, not run again behind the user's back.

use std::sync::Arc;

use super::edits::EditAction;
use super::filter_preview::{Marked, Preview};
use super::jobs::ViewMode;
use super::{ArchiveWorkspace, ExtractionScope};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FilterAction {
    Select,
    Extract,
    Delete,
}

/// Rows to select once the list shows them.
pub(super) struct Selecting {
    preview: Arc<Preview>,
    /// The job that brings the rows.
    request: u64,
    /// Which of those rows to select, once they are here.
    pub(super) marked: Option<Marked>,
    /// Ask where to extract the selection then.
    extract: bool,
}

impl ArchiveWorkspace {
    /// Applying Select or Extract replaces the toolbar query even if
    /// AppKit still has a field editor for it in the document window.
    #[cfg(target_os = "macos")]
    pub fn take_filter_search_reset(&mut self) -> bool {
        std::mem::take(&mut self.clear_filter_search) && self.query.is_empty()
    }

    /// Whether the open document can take an operation from the window now.
    pub(super) fn can_use_filter(&self) -> bool {
        self.document.is_some()
            && !self.blocks_selection
            && !self.source_changed
            && !self.extraction.open
            && self.workspace_idle()
    }

    /// Do `action` with what `preview` takes from the document in its state
    /// number `generation`.
    pub(super) fn apply_filter(
        &mut self,
        action: FilterAction,
        preview: Box<Preview>,
        generation: u64,
        context: &egui::Context,
    ) {
        if let Err(error) = preview.check(generation) {
            self.error = Some(super::native_path::archive_error(&error));
            return;
        }
        if !self.can_use_filter() {
            return;
        }
        if action == FilterAction::Delete {
            let Ok(ids) = preview.entries(generation) else {
                return;
            };
            self.edit(
                EditAction::Delete {
                    ids,
                    folders: preview.folders().clone(),
                    staged: preview.staged(),
                },
                context,
            );
            return;
        }
        // The search and the open folder would hide some of what the filter
        // takes, and a selection must be in sight. Columns and Icons show one
        // folder at a time; the view the user prefers stays saved.
        #[cfg(target_os = "macos")]
        if preview.includes_hidden {
            self.reveal_hidden_rows();
        }
        #[cfg(target_os = "macos")]
        {
            self.clear_filter_search = true;
        }
        self.query.clear();
        if self.folder.take().is_some() {
            #[cfg(target_os = "macos")]
            {
                self.positions = super::folder_positions::Positions::default();
            }
            self.history.visit(None);
            self.levels.visited();
        }
        self.show_changes = false;
        if matches!(self.view_mode, ViewMode::Columns | ViewMode::Icons) {
            self.view_mode = ViewMode::Outline;
        }
        self.expanded_folders.extend(preview.open().iter().cloned());
        self.clear_selection();
        let preview: Arc<Preview> = preview.into();
        self.filter_and_select(
            Some(preview.clone()),
            context,
            #[cfg(target_os = "macos")]
            None,
        );
        self.selecting = Some(Selecting {
            preview,
            request: self.request,
            marked: None,
            extract: action == FilterAction::Extract,
        });
    }

    /// Select the rows of a filter after the list that has them arrived.
    pub(super) fn finish_filter_selection(&mut self, context: &egui::Context) {
        if self.selecting.is_none() || self.current.is_some() {
            return;
        }
        // The window that asked may still hold this one.
        if self.forms.holds_archive_window() {
            context.request_repaint();
            return;
        }
        let Some(selecting) = self.selecting.take() else {
            return;
        };
        let Some(document) = self.document.clone() else {
            return;
        };
        // A stopped or failed list, or one that something else replaced.
        if self.request != selecting.request
            || !selecting.preview.is_of(&document)
            || self.error.is_some()
            || !self.can_use_filter()
        {
            return;
        }
        let Some(marked) = selecting.marked else {
            return;
        };
        self.clear_selection();
        if !marked.complete {
            self.error = Some(
                "The list cannot show everything this filter takes, so nothing is selected.".into(),
            );
            return;
        }
        let one = marked.len() == 1;
        if let Some((index, key)) = marked.first {
            if one {
                self.select_row(index, egui::Modifiers::NONE);
            } else {
                self.selected_entries = marked.entries;
                self.selected_folders = marked.folders;
                self.selected_staged = marked.staged;
                self.selection_anchor = Some(key);
            }
            self.reveal_keyboard_row = Some(index);
            // Return the keyboard to the result. Otherwise AppKit resumes
            // editing the old query even though the archive is unfiltered.
            #[cfg(target_os = "macos")]
            self.focus_pane_from_row(super::pane_focus::Pane::Archive, context);
        }
        self.status = format!(
            "The filter selected {}.",
            taken_text(&selecting.preview.counts())
        );
        if selecting.extract {
            // The user saw what is extracted. The default preset gives its
            // other choices: its filter would take some of it away again.
            self.open_extraction_by(
                ExtractionScope::Selected,
                None,
                crate::CommandSource::Workspace,
                |preset| {
                    preset.filter = None;
                },
            );
        }
    }
}

/// "12 files and 3 folders".
pub(super) fn taken_text(counts: &arcforge_core::archive::FilterCounts) -> String {
    let files = many(counts.files, "file", "files");
    let folders = many(counts.folders, "folder", "folders");
    match (counts.files, counts.folders) {
        (_, 0) => files,
        (0, _) => folders,
        _ => format!("{files} and {folders}"),
    }
}

pub(super) fn many(count: usize, one: &str, more: &str) -> String {
    format!(
        "{} {}",
        super::open_failure::group_digits(count as u64),
        if count == 1 { one } else { more }
    )
}
