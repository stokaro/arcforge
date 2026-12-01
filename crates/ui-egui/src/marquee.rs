//! Drag a selection rectangle over the archive's visible rows or icon tiles.

use egui::{Color32, PointerButton, Pos2, Rect, Response, Stroke, StrokeKind, Ui};

use super::{ArchiveWorkspace, RowKey, jobs::PreparedDocument, row_key, selection_color};

pub(super) struct Marquee {
    origin: Pos2,
    generation: u64,
    request: u64,
    selection: Vec<RowKey>,
    extend: bool,
}

impl ArchiveWorkspace {
    /// A drag from empty space selects, while Shift-drag also works from an
    /// item. The ordinary row drag and its platform copy modifier still move
    /// or copy the items.
    pub(super) fn start_marquee(&mut self, response: &Response, empty_space: bool) -> bool {
        if !response.drag_started_by(PointerButton::Primary)
            || self.inline_rename.is_some()
            || self.blocks_selection
            || !self.workspace_idle()
        {
            return false;
        }
        let (origin, modifiers) = response
            .ctx
            .input(|input| (input.pointer.press_origin(), input.modifiers));
        let Some(origin) = origin else {
            return false;
        };
        if (!empty_space && !modifiers.shift) || cfg!(target_os = "macos") && modifiers.ctrl {
            return false;
        }
        self.marquee = Some(Marquee {
            origin,
            generation: self.generation,
            request: self.request,
            selection: self.selected_keys(),
            extend: modifiers.shift || modifiers.command || modifiers.ctrl,
        });
        true
    }

    pub(super) fn cancel_marquee(&mut self) {
        if let Some(drag) = self.marquee.take()
            && drag.generation == self.generation
            && drag.request == self.request
        {
            self.set_marquee_selection(&drag.selection);
        }
    }

    pub(super) fn finish_marquee_frame(&mut self, ui: &Ui, document: &PreparedDocument) {
        let Some(drag) = self.marquee.take() else {
            return;
        };
        if drag.generation != self.generation || drag.request != self.request {
            return;
        }
        let (position, released, down) = ui.input(|input| {
            (
                input.pointer.interact_pos(),
                input.pointer.button_released(PointerButton::Primary),
                input.pointer.button_down(PointerButton::Primary),
            )
        });
        let Some((position, viewport)) = position.zip(self.list_rect) else {
            self.set_marquee_selection(&drag.selection);
            return;
        };
        if !ui.is_enabled()
            || !(released || down)
            || self.blocks_selection
            || !self.workspace_idle()
        {
            self.set_marquee_selection(&drag.selection);
            return;
        }
        let viewport = viewport.intersect(ui.clip_rect());
        let selection = Rect::from_two_pos(drag.origin, position).intersect(viewport);
        let mut keys = if drag.extend {
            drag.selection.clone()
        } else {
            Vec::new()
        };
        if selection.is_positive() {
            keys.extend(
                self.marquee_items
                    .iter()
                    .filter(|(_, bounds)| selection.intersect(*bounds).is_positive())
                    .map(|(index, _)| row_key(document, self.rows[*index])),
            );
        }
        keys.sort_unstable();
        keys.dedup();
        if self.set_marquee_selection(&keys) || released {
            // Marks were updated after painting the rows in this frame.
            ui.ctx().request_repaint();
        }
        if released {
            self.cancel_worker();
            self.clear_preview();
            self.inspector_tab = 0;
            self.selected = None;
            self.selected_folder = None;
            self.selection_anchor = keys.first().cloned();
            if let [key] = keys.as_slice() {
                self.select_row_key(key, egui::Modifiers::NONE, ui.ctx());
            }
        } else {
            let accent = self
                .native_workspace_colors
                .as_ref()
                .map_or_else(selection_color, |colors| colors.selected_background);
            if selection.is_positive() {
                let painter = ui.painter().with_clip_rect(viewport);
                painter.rect_filled(
                    selection,
                    0,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 28),
                );
                painter.rect_stroke(selection, 0, Stroke::new(1.0, accent), StrokeKind::Inside);
            }
            self.marquee = Some(drag);
        }
    }

    fn set_marquee_selection(&mut self, keys: &[RowKey]) -> bool {
        if self.selection_count() == keys.len() && keys.iter().all(|key| self.row_selected(key)) {
            return false;
        }
        self.selected_entries.clear();
        self.selected_folders.clear();
        self.selected_staged.clear();
        for key in keys {
            self.mark_row(key, true);
        }
        true
    }
}
