use arcforge_core::EditionFeature;
use arcforge_core::archive::NameState;
use egui::{
    Event, ImeEvent, TextBuffer,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};

use super::{ArchiveWorkspace, RowKey, edits::EditAction, keys, row_key};

pub(super) struct InlineRename {
    pub key: RowKey,
    /// The editor gives the folder New Folder just added its first name.
    pub first_name: bool,
    pub text: String,
    pub reveal: Option<usize>,
    original: String,
    select: Option<usize>,
    #[cfg(target_os = "macos")]
    pub collision: Option<String>,
    preedit_backup: Option<RenameDraft>,
}

struct RenameDraft {
    text: String,
    editor: TextEditState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Composition {
    Inactive,
    Pending,
    Canceled,
}

/// Whether a click elsewhere keeps the typed name. Finder and Explorer
/// stage it, as Return does; GNOME Files closes its rename popover without
/// renaming (#181). Escape cancels everywhere.
pub(super) const CLICK_AWAY_COMMITS: bool = cfg!(any(target_os = "macos", windows));

impl InlineRename {
    #[cfg(target_os = "macos")]
    fn clear_collision(&mut self, error: &mut Option<String>) {
        if let Some(message) = self.collision.take()
            && error.as_ref() == Some(&message)
        {
            *error = None;
        }
    }

    fn remember_draft(&mut self, context: &egui::Context, id: egui::Id) {
        self.preedit_backup.get_or_insert_with(|| {
            let current = egui::TextEdit::load_state(context, id).unwrap_or_default();
            let mut editor = TextEditState::default();
            editor.set_undoer(current.undoer());
            editor.cursor = current.cursor;
            RenameDraft {
                text: self.text.clone(),
                editor,
            }
        });
    }

    fn restore_draft(&mut self, context: &egui::Context, id: egui::Id) {
        if let Some(draft) = self.preedit_backup.take() {
            self.text = draft.text;
            egui::TextEdit::store_state(context, id, draft.editor);
            context.request_repaint();
        }
    }

    /// An IME may confirm one candidate and put the next one in the same
    /// frame. After TextEdit runs, its selection spans the new candidate.
    fn remember_confirmed_text(&mut self, context: &egui::Context, id: egui::Id) {
        if let Some(draft) = &mut self.preedit_backup
            && let Some(range) =
                egui::TextEdit::load_state(context, id).and_then(|state| state.cursor.char_range())
        {
            let range = range.as_sorted_char_range();
            let cursor = CCursor::new(range.start);
            draft.text.clone_from(&self.text);
            draft.text.delete_char_range(range);
            draft
                .editor
                .cursor
                .set_char_range(Some(CCursorRange::one(cursor)));
        }
    }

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

fn release_editor_focus(context: &egui::Context) {
    context.memory_mut(|memory| memory.surrender_focus(editor_id()));
}

impl ArchiveWorkspace {
    pub(super) fn rename_selection_available(&self) -> bool {
        self.inline_rename.is_none()
            && self.selection_count() == 1
            && (self.selected_folders.len() == 1
                || self.selected_staged.len() == 1
                || self.selected_entries.iter().next().is_some_and(|id| {
                    self.document.as_ref().is_some_and(|doc| {
                        doc.entry(*id).is_some_and(|entry| {
                            doc.snapshot.renames_kind(entry.kind)
                                && entry.name.state == NameState::Resolved
                        })
                    })
                }))
    }

    pub(super) fn begin_inline_rename(&mut self, context: &egui::Context) {
        if !self.has(arcforge_core::EditionFeature::Renaming) {
            return;
        }
        if self.toolbar_state().can_rename {
            self.open_name_editor(false, context);
        }
    }

    /// Open the editor on the selected row.
    pub(super) fn open_name_editor(&mut self, first_name: bool, context: &egui::Context) {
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
        egui::TextEdit::store_state(context, editor_id(), TextEditState::default());
        self.error = None;
        self.inline_rename = Some(InlineRename {
            key,
            first_name,
            text: basename.to_owned(),
            reveal: Some(index),
            original: basename.to_owned(),
            select: Some(stem.chars().count()),
            #[cfg(target_os = "macos")]
            collision: None,
            preedit_backup: None,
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
        let selection = rename.select.take();
        if let Some(end) = selection {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(end))));
            egui::TextEdit::store_state(ui.ctx(), id, state);
            ui.memory_mut(|memory| memory.request_focus(id));
        }
        let rect = egui::Rect::from_min_max(
            egui::pos2(
                name_rect.left().min(name_rect.right() - 100.0),
                name_rect.top(),
            ),
            name_rect.max,
        )
        .shrink2(egui::vec2(2.0, 1.0));
        let focused = ui.memory(|memory| memory.owns_ime_events(id));
        // TextEdit puts the pending candidate into `text` so it can draw it.
        // A Return that confirms the candidate belongs to the input method.
        let mut composing_this_frame = rename.preedit_backup.is_some();
        if focused
            && composing_this_frame
            && ui.input(|input| {
                let pointer_edit = input.pointer.any_pressed()
                    && input
                        .pointer
                        .interact_pos()
                        .is_some_and(|pos| rect.contains(pos));
                let ime_input = input.events.iter().any(|e| matches!(e, Event::Ime(_)));
                pointer_edit
                    || (!ime_input
                        && input.events.iter().any(|event| match event {
                            Event::Text(_) | Event::Paste(_) | Event::Cut => true,
                            Event::Key {
                                key, pressed: true, ..
                            } => !matches!(key, egui::Key::Enter | egui::Key::Escape),
                            _ => false,
                        }))
            })
        {
            rename.restore_draft(ui.ctx(), id);
            ui.memory_mut(|memory| memory.interrupt_ime());
        }
        let mut composition = if rename.preedit_backup.is_some() {
            Composition::Pending
        } else {
            Composition::Inactive
        };
        let mut began_preedit = false;
        let mut confirmed = false;
        let mut new_preedit_after_commit = false;
        if focused {
            ui.input(|input| {
                for event in &input.events {
                    match event {
                        Event::Ime(ImeEvent::Preedit { text, .. } | ImeEvent::Commit(text))
                            if text.is_empty() && composition == Composition::Pending =>
                        {
                            composition = Composition::Canceled;
                        }
                        Event::Ime(ImeEvent::Preedit { text, .. })
                            if !matches!(text.as_str(), "" | "\r" | "\n") =>
                        {
                            began_preedit = true;
                            composing_this_frame = true;
                            composition = Composition::Pending;
                            new_preedit_after_commit = confirmed;
                        }
                        Event::Ime(ImeEvent::Commit(text))
                            if !matches!(text.as_str(), "" | "\r" | "\n") =>
                        {
                            composing_this_frame = true;
                            composition = Composition::Inactive;
                            confirmed = true;
                            new_preedit_after_commit = false;
                        }
                        _ => {}
                    }
                }
            });
        }
        if began_preedit {
            rename.remember_draft(ui.ctx(), id);
        }
        let submit = selection.is_none()
            && focused
            && ui.input_mut(|input| keys::consume(input, egui::Modifiers::NONE, egui::Key::Enter))
            && !composing_this_frame;
        // The next row is painted over an editor that is taller than its row.
        let mut cell = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let room = rect.height() - cell.text_style_height(&egui::TextStyle::Body);
        let spacing = cell.spacing_mut();
        spacing.interact_size.y = spacing.interact_size.y.min(rect.height());
        spacing.button_padding.y = spacing.button_padding.y.min(room / 2.0).max(0.0);
        let response = cell.place(
            rect,
            egui::TextEdit::singleline(&mut rename.text)
                .align(egui::Align2::LEFT_CENTER)
                .text_color_opt(super::appearance::editor_color(ui))
                .id(id)
                .desired_width(rect.width())
                .char_limit(255)
                .return_key(None),
        );
        // A click that opened the editor from a menu is outside the new
        // field. Keep the initial focus after egui handles that same click.
        if selection.is_some() && !response.has_focus() {
            response.request_focus();
        }
        ui.ctx()
            .accesskit_node_builder(id, |node| node.set_label("New name"));
        // The row behind the editor has the accent color of a focus border.
        super::appearance::contrast_outline(ui, &response);
        match composition {
            Composition::Pending if new_preedit_after_commit => {
                rename.remember_confirmed_text(ui.ctx(), id);
            }
            Composition::Pending => {}
            Composition::Canceled if !new_preedit_after_commit => {
                // egui removes the preedit range without restoring the selected text.
                rename.restore_draft(ui.ctx(), id);
            }
            _ => rename.preedit_backup = None,
        }
        if !ui.input(|input| input.focused) {
            rename.restore_draft(ui.ctx(), id);
        }
        #[cfg(target_os = "macos")]
        {
            // A marked IME candidate can still be canceled. Keep the
            // explanation until the user actually changes the name.
            if response.changed() && (composition == Composition::Inactive || confirmed) {
                rename.clear_collision(&mut self.error);
            }
            if let Some(message) = &rename.collision {
                ui.ctx()
                    .accesskit_node_builder(id, |node| node.set_description(message.as_str()));
                ui.painter().rect_stroke(
                    response.rect,
                    ui.visuals().widgets.active.corner_radius,
                    egui::Stroke::new(1.5, ui.visuals().error_fg_color),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if submit {
            self.finish_inline_rename(ui.ctx(), true);
        } else if response.lost_focus()
            && !super::desktop_menu::menu_retains_editor(ui.ctx(), id)
            && !self
                .context_menu
                .as_ref()
                .is_some_and(|menu| menu.retains_editor(id))
            && !self
                .drawn_menu
                .as_ref()
                .is_some_and(|menu| menu.retains_editor(id))
        {
            let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
            self.finish_inline_rename(ui.ctx(), CLICK_AWAY_COMMITS && !escape);
        }
        true
    }

    /// Tell the desktop shell that closing the editor canceled a composition.
    pub fn take_inline_rename_ime_discard(&mut self) -> bool {
        std::mem::take(&mut self.inline_rename_ime_discard)
    }

    pub(super) fn take_inline_rename(&mut self) -> Option<InlineRename> {
        #[cfg(target_os = "macos")]
        if let Some(rename) = self.inline_rename.as_mut() {
            rename.clear_collision(&mut self.error);
        }
        let rename = self.inline_rename.take();
        self.inline_rename_ime_discard |= rename
            .as_ref()
            .is_some_and(|rename| rename.preedit_backup.is_some());
        rename
    }

    /// End the editor. With `commit`, stage the typed name as Return does.
    /// If it cannot be staged, the editor comes back with what was typed:
    /// at once when the edit cannot start, or when the worker refuses the
    /// name (see [`Self::reopen_rename`]).
    pub(super) fn finish_inline_rename(&mut self, context: &egui::Context, commit: bool) {
        let Some(rename) = self.take_inline_rename() else {
            return;
        };
        release_editor_focus(context);
        if !commit || rename.preedit_backup.is_some() || rename.text == rename.original {
            return;
        }
        let action = match &rename.key {
            // The folder is not in the archive yet, so this renames nothing
            // and an edition without Rename has it too.
            RowKey::Folder(folder) if rename.first_name && !self.has(EditionFeature::Renaming) => {
                EditAction::NameNewFolder {
                    folder: folder.clone(),
                    name: rename.text.clone(),
                }
            }
            key => EditAction::Rename {
                key: key.clone(),
                name: rename.text.clone(),
            },
        };
        self.edit(action, context);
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
