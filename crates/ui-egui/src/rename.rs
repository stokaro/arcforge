use arcforge_core::archive::{EntryKind, NameState};

use super::{ArchiveWorkspace, RowKey, edits::EditAction, row_key};

pub(super) struct InlineRename {
    pub key: RowKey,
    pub text: String,
    pub reveal: Option<usize>,
    original: String,
    select: Option<usize>,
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
                .id(id)
                .desired_width(rect.width())
                .char_limit(255)
                .return_key(None),
        );
        if submit {
            let rename = self.inline_rename.take().expect("active filename editor");
            release_editor_focus(ui.ctx());
            if rename.text != rename.original {
                self.edit(
                    EditAction::Rename {
                        key: rename.key,
                        name: rename.text,
                    },
                    ui.ctx(),
                );
            }
        } else if response.lost_focus() {
            self.inline_rename = None;
        }
        true
    }
}
