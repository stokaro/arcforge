use arcforge_core::archive::{EntryKind, NameState};

use super::{ArchiveWorkspace, RowKey, edits::EditAction, row_key};

pub(super) struct InlineRename {
    pub key: RowKey,
    pub text: String,
    pub reveal: Option<usize>,
    original: String,
    select: Option<usize>,
}

/// Whether a click elsewhere keeps the typed name. Finder and Explorer
/// stage it, as Return does; GNOME Files closes its rename popover without
/// renaming (#181). Escape cancels everywhere.
pub(super) const CLICK_AWAY_COMMITS: bool = cfg!(any(target_os = "macos", windows));

impl InlineRename {
    /// The editor again after the archive refused its name, with the typed
    /// text selected.
    fn reopened(mut self, reveal: usize) -> Self {
        self.select = Some(self.text.chars().count());
        self.reveal = Some(reveal);
        self
    }
}

pub(super) fn editor_id() -> egui::Id {
    egui::Id::unique("archive-inline-rename")
}

pub(super) fn release_editor_focus(context: &egui::Context) {
    context.memory_mut(|memory| memory.surrender_focus(editor_id()));
}

impl ArchiveWorkspace {
    pub(super) fn rename_selection_available(&self) -> bool {
        self.inline_rename.is_none()
            && self.selection_count() == 1
            && (self.selected_folders.len() == 1
                || self.selected_staged.len() == 1
                || self.selected_entries.iter().next().is_some_and(|id| {
                    self.document
                        .as_ref()
                        .and_then(|doc| doc.entry(*id))
                        .is_some_and(|entry| {
                            matches!(entry.kind, EntryKind::File | EntryKind::Directory)
                                && entry.name.state == NameState::Resolved
                        })
                }))
    }

    pub(super) fn begin_inline_rename(&mut self, context: &egui::Context) {
        if !self.toolbar_state().can_rename {
            return;
        }
        let Some(document) = self.document.as_ref() else {
            return;
        };
        let (key, path, directory) = if let Some(folder) = self.selected_folders.iter().next() {
            (RowKey::Folder(folder.clone()), folder.as_str(), true)
        } else if let Some(path) = self.selected_staged.iter().next() {
            (RowKey::Staged(path.clone()), path.as_str(), false)
        } else {
            let Some(entry) = self
                .selected_entries
                .iter()
                .next()
                .and_then(|id| document.entry(*id))
            else {
                return;
            };
            (
                RowKey::Entry(entry.id),
                entry.name.display.as_str(),
                entry.is_directory,
            )
        };
        let Some(index) = self
            .rows
            .iter()
            .position(|row| row_key(document, *row) == key)
        else {
            self.error = Some("Reveal the selected item in the archive list to rename it.".into());
            return;
        };
        let path = path.trim_end_matches('/');
        let basename = path.rsplit('/').next().unwrap_or(path);
        let stem = if directory {
            basename
        } else {
            basename
                .rsplit_once('.')
                .filter(|(stem, _)| !stem.is_empty())
                .map_or(basename, |(stem, _)| stem)
        };
        self.error = None;
        self.inline_rename = Some(InlineRename {
            key,
            text: basename.to_owned(),
            reveal: Some(index),
            original: basename.to_owned(),
            select: Some(stem.chars().count()),
        });
        context.request_repaint();
    }

    pub(super) fn rename_cell(
        &mut self,
        ui: &mut egui::Ui,
        key: &RowKey,
        name_rect: egui::Rect,
    ) -> bool {
        let Some(rename) = self
            .inline_rename
            .as_mut()
            .filter(|rename| rename.key == *key)
        else {
            return false;
        };
        let id = editor_id();
        let submit = if let Some(end) = rename.select.take() {
            use egui::text::{CCursor, CCursorRange};
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(end))));
            egui::TextEdit::store_state(ui.ctx(), id, state);
            ui.memory_mut(|memory| memory.request_focus(id));
            false
        } else {
            ui.memory(|memory| memory.has_focus(id))
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        };
        let rect = egui::Rect::from_min_max(
            egui::pos2(
                name_rect.left().min(name_rect.right() - 100.0),
                name_rect.top(),
            ),
            name_rect.max,
        )
        .shrink2(egui::vec2(2.0, 1.0));
        let response = ui.place(
            rect,
            egui::TextEdit::singleline(&mut rename.text)
                .text_color_opt(super::appearance::editor_color(ui))
                .id(id)
                .desired_width(rect.width())
                .char_limit(255)
                .return_key(None),
        );
        super::appearance::editor_outline(ui, &response);
        if submit {
            self.finish_inline_rename(ui.ctx(), true);
        } else if response.lost_focus() {
            let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
            self.finish_inline_rename(ui.ctx(), CLICK_AWAY_COMMITS && !escape);
        }
        true
    }

    /// End the editor. With `commit`, stage the typed name as Return does.
    /// If it cannot be staged, the editor comes back with what was typed:
    /// at once when the edit cannot start, or when the worker refuses the
    /// name (see [`Self::reopen_rename`]).
    pub(super) fn finish_inline_rename(&mut self, context: &egui::Context, commit: bool) {
        let Some(rename) = self.inline_rename.take() else {
            return;
        };
        release_editor_focus(context);
        if !commit || rename.text == rename.original {
            return;
        }
        self.edit(
            EditAction::Rename {
                key: rename.key.clone(),
                name: rename.text.clone(),
            },
            context,
        );
        if self.edit_pending {
            self.rename_in_flight = Some(rename);
        } else {
            self.reopen_rename(rename);
        }
    }

    /// A click elsewhere in the list, or a command from a toolbar or menu,
    /// ended the editor. True while the typed name is being staged: the
    /// list is busy until it is, so the click or command waits.
    pub(super) fn end_inline_rename_elsewhere(&mut self, context: &egui::Context) -> bool {
        self.finish_inline_rename(context, CLICK_AWAY_COMMITS);
        self.edit_pending && self.rename_in_flight.is_some()
    }

    /// Open the editor again on the row the refused name was for.
    pub(super) fn reopen_rename(&mut self, rename: InlineRename) {
        let Some(document) = self.document.as_ref() else {
            return;
        };
        if let Some(index) = self
            .rows
            .iter()
            .position(|row| row_key(document, *row) == rename.key)
        {
            self.inline_rename = Some(rename.reopened(index));
        }
    }
}
