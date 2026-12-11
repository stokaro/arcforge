//! What the buttons of Select by Filter do with the entries a filter takes
//! (#47): select them, extract them, or stage their deletion.
//!
//! Every button acts on the list the user saw. A preview of another state of
//! the document is refused, not run again behind the user's back.

use super::edits::EditAction;
use super::filter_preview::Preview;
use super::jobs::ViewMode;
use super::{ArchiveWorkspace, RowKey, WorkspaceCommand, row_key};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FilterAction {
    Select,
    Extract,
    Delete,
}

/// Rows to select once the list shows them.
pub(super) struct Selecting {
    preview: Box<Preview>,
    /// The job that brings the rows.
    request: u64,
    /// Ask where to extract the selection then.
    extract: bool,
}

impl ArchiveWorkspace {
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
        let entries = match preview.entries(generation) {
            Ok(entries) => entries,
            Err(error) => {
                self.error = Some(super::native_path::archive_error(&error));
                return;
            }
        };
        if !self.can_use_filter() {
            return;
        }
        if action == FilterAction::Delete {
            self.edit(
                EditAction::Delete {
                    ids: entries,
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
        self.query.clear();
        if self.folder.take().is_some() {
            self.history.visit(None);
            self.levels.visited();
        }
        self.show_changes = false;
        if matches!(self.view_mode, ViewMode::Columns | ViewMode::Icons) {
            self.view_mode = ViewMode::Outline;
        }
        self.expanded_folders.extend(preview.open().iter().cloned());
        self.clear_selection();
        self.filter(context);
        self.selecting = Some(Selecting {
            preview,
            request: self.request,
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
        let preview = selecting.preview;
        let (staged, folders) = (preview.staged(), preview.folders());
        let Ok(entries) = preview.entries(preview.generation()) else {
            return;
        };
        let taken: Vec<(usize, RowKey)> = self
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| (index, row_key(&document, *row)))
            .filter(|(_, key)| match key {
                RowKey::Entry(id) => entries.contains(id),
                RowKey::Folder(path) => folders.contains(path),
                RowKey::Staged(path) => staged.contains(path),
            })
            .collect();
        match taken.as_slice() {
            [] => {}
            [(index, _)] => self.select_row(*index, egui::Modifiers::NONE),
            [(_, first), ..] => {
                for (_, key) in &taken {
                    self.mark_row(key, true);
                }
                self.selection_anchor = Some(first.clone());
            }
        }
        if !preview.is_shown_by(|key| self.row_selected(key)) {
            self.clear_selection();
            self.error = Some(
                "The list cannot show everything this filter takes, so nothing is selected.".into(),
            );
            return;
        }
        self.reveal_keyboard_row = taken.first().map(|(index, _)| *index);
        self.status = format!("The filter selected {}.", taken_text(&preview.counts()));
        if selecting.extract {
            self.dispatch_command(WorkspaceCommand::ExtractSelected, context);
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
