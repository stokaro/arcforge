//! Selection geometry for the virtualized archive rows and icon grid.

use std::ops::Range;

use egui::{Color32, Id, PointerButton, Pos2, Rect, Response, Stroke, StrokeKind, Ui, Vec2, vec2};

use super::{ArchiveWorkspace, RowKey, jobs::PreparedDocument, moving, row_key, selection_color};

pub(super) struct Marquee {
    press: Pos2,
    pointer: Pos2,
    anchor: Option<(Id, Vec2)>,
    generation: u64,
    request: u64,
    selection: Vec<RowKey>,
    extend: bool,
    /// The selection that the last frame drew, and the one before it, which
    /// the path bar shows.
    #[cfg(target_os = "macos")]
    painted_selection: Option<(usize, Option<String>)>,
    #[cfg(target_os = "macos")]
    pub(super) path_bar_selection: Option<(usize, Option<String>)>,
}

/// The geometry of every item in one scroll area, including unpainted rows.
/// `origin` is the current screen position of the first row in this lane.
pub(super) struct Lane {
    id: Id,
    pub(super) viewport: Rect,
    origin: Pos2,
    entries: Range<usize>,
    cell: Vec2,
    pitch: f32,
    columns: usize,
}

pub(super) fn file_grip(ui: &Ui, icon: Rect, label: Rect, name: &str, centered: bool) -> [Rect; 2] {
    let text = ui.painter().layout_no_wrap(
        name.to_owned(),
        super::typography::regular(super::METRICS.body),
        Color32::PLACEHOLDER,
    );
    let width = (text.size().x + 8.0).min(label.width()).max(0.0);
    let bounds = if centered {
        Rect::from_center_size(label.center(), vec2(width, label.height()))
    } else {
        Rect::from_min_size(label.min, vec2(width, label.height()))
    };
    [icon.expand(2.0), bounds.expand(2.0)]
}

impl Lane {
    pub(super) fn new(
        ui: &Ui,
        id: Id,
        first_row: usize,
        entries: Range<usize>,
        cell: Vec2,
        columns: usize,
    ) -> Self {
        let pitch = cell.y + ui.spacing().item_spacing.y;
        let origin = ui.max_rect().left_top() - vec2(0.0, first_row as f32 * pitch);
        let viewport = ui.clip_rect().intersect(Rect::from_x_y_ranges(
            origin.x..=origin.x + cell.x * columns as f32,
            ui.clip_rect().y_range(),
        ));
        Self {
            id,
            viewport,
            origin,
            entries,
            cell,
            pitch,
            columns,
        }
    }

    /// The last painted viewport accounts for density, font scale and icon grids.
    pub(super) fn page_step(&self, index: usize) -> Option<usize> {
        self.entries.contains(&index).then(|| {
            let rows = (self.viewport.height() / self.pitch).floor() as usize;
            rows.saturating_sub(1).max(1) * self.columns
        })
    }

    fn rows(&self) -> usize {
        self.entries.len().div_ceil(self.columns)
    }

    pub(super) fn footprint(&self) -> Rect {
        let height = (self.rows() as f32 * self.pitch - (self.pitch - self.cell.y)).max(0.0);
        Rect::from_min_size(self.origin, vec2(self.cell.x * self.columns as f32, height))
    }

    fn hit_indices(&self, selection: Rect) -> impl Iterator<Item = usize> + '_ {
        let first = ((selection.top() - self.origin.y) / self.pitch).floor() as usize;
        let end = ((selection.bottom() - self.origin.y) / self.pitch).ceil() as usize;
        (first..end.min(self.rows())).flat_map(move |row| {
            let start = self.entries.start + row * self.columns;
            (start..(start + self.columns).min(self.entries.end)).filter(move |index| {
                let offset = vec2(
                    (*index - start) as f32 * self.cell.x,
                    row as f32 * self.pitch,
                );
                selection
                    .intersect(Rect::from_min_size(self.origin + offset, self.cell))
                    .is_positive()
            })
        })
    }
}

impl ArchiveWorkspace {
    /// A drag on an item's icon or name moves it. The rest of the row starts
    /// a rectangle, as does Shift-drag anywhere on the item.
    pub(super) fn start_marquee(
        &mut self,
        response: &Response,
        file_grip: Option<[Rect; 2]>,
    ) -> bool {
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
        let Some(press) = origin else { return false };
        if (file_grip.is_some_and(|grip| grip.iter().any(|rect| rect.contains(press)))
            && !modifiers.shift)
            || cfg!(target_os = "macos") && modifiers.ctrl
        {
            return false;
        }
        self.marquee = Some(Marquee {
            press,
            pointer: press,
            anchor: None,
            generation: self.generation,
            request: self.request,
            selection: self.selected_keys(),
            extend: modifiers.shift || modifiers.command || modifiers.ctrl,
            #[cfg(target_os = "macos")]
            painted_selection: self.current_selection_summary(),
            #[cfg(target_os = "macos")]
            path_bar_selection: self.current_selection_summary(),
        });
        true
    }

    pub(super) fn track_marquee_lane(&mut self, ui: &Ui, reveal: Option<usize>, lane: Lane) {
        // The cached range also includes partially painted rows. Check the
        // new viewport, including the space taken by the pending change bar.
        if self.windows_workspace
            && let Some(index) = reveal.filter(|index| lane.entries.contains(index))
        {
            let row = (index - lane.entries.start) / lane.columns;
            let top = lane.origin.y + row as f32 * lane.pitch;
            let bottom = top + lane.cell.y;
            if top < lane.viewport.top() || bottom > lane.viewport.bottom() {
                let x = lane.viewport.center().x;
                ui.scroll_to_rect_animation(
                    Rect::from_x_y_ranges(x..=x, top..=bottom),
                    None,
                    egui::style::ScrollAnimation::none(),
                );
            }
        }
        if let Some(drag) = &self.marquee
            && drag.anchor.is_some_and(|(id, _)| id == lane.id)
            && drag.generation == self.generation
            && drag.request == self.request
            && ui.is_enabled()
            && lane.viewport.is_positive()
        {
            let (pointer, down, dt) = ui.input(|input| {
                (
                    input.pointer.interact_pos().unwrap_or(drag.pointer),
                    input.focused && input.pointer.button_down(PointerButton::Primary),
                    input.stable_dt,
                )
            });
            if down {
                let bounds = lane.viewport;
                let edge_y = pointer.y.clamp(bounds.top() - 8.0, bounds.bottom() + 8.0);
                let delta = moving::edge_delta(
                    edge_y,
                    Some(drag.press.y),
                    bounds.top(),
                    bounds.bottom(),
                    dt,
                );
                let footprint = lane.footprint();
                let room = if delta > 0.0 {
                    footprint.top() < bounds.top() - 0.5
                } else {
                    footprint.bottom() > bounds.bottom() + 0.5
                };
                if delta != 0.0 && room {
                    ui.scroll_with_delta_animation(
                        vec2(0.0, delta),
                        egui::style::ScrollAnimation::none(),
                    );
                    ui.ctx().request_repaint();
                }
            }
        }
        self.marquee_lanes.push(lane);
    }

    pub(super) fn set_marquee_lane_viewport(&mut self, viewport: Rect) {
        if let Some(lane) = self.marquee_lanes.last_mut() {
            lane.viewport = viewport;
        }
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
        let Some(mut drag) = self.marquee.take() else {
            return;
        };
        if drag.generation != self.generation || drag.request != self.request {
            return;
        }
        if !ui.is_enabled()
            || self.blocks_selection
            || !self.workspace_idle()
            || !ui.input(|input| input.focused)
        {
            self.set_marquee_selection(&drag.selection);
            return;
        }
        let (position, released, down) = ui.input(|input| {
            (
                input.pointer.interact_pos(),
                input.pointer.button_released(PointerButton::Primary),
                input.pointer.button_down(PointerButton::Primary),
            )
        });
        if let Some(position) = position {
            drag.pointer = position;
        }
        let complete = released || !down;
        // The Inspector and rows have already drawn this frame. AppKit shows
        // a new text of the path bar one frame before the picture that was
        // drawn with it (#1216), so it gets the selection of the last frame.
        #[cfg(target_os = "macos")]
        if !complete {
            drag.path_bar_selection = std::mem::replace(
                &mut drag.painted_selection,
                self.current_selection_summary(),
            );
            if drag.path_bar_selection != drag.painted_selection {
                ui.ctx().request_repaint();
            }
        }
        let Some((lane, viewport)) = self.marquee_lanes.iter().find_map(|lane| {
            let bounds = lane.viewport.intersect(ui.clip_rect());
            (bounds.is_positive()
                && drag
                    .anchor
                    .map_or_else(|| bounds.contains(drag.press), |(id, _)| id == lane.id))
            .then_some((lane, bounds))
        }) else {
            // A horizontal scroll can temporarily hide the starting column.
            // Keep the most recent marks until that lane returns or the drag ends.
            if !complete {
                self.marquee = Some(drag);
            } else if drag.anchor.is_some() {
                self.commit_marquee_selection(&self.selected_keys(), ui.ctx());
            }
            return;
        };
        let (id, offset) = *drag
            .anchor
            .get_or_insert_with(|| (lane.id, drag.press - lane.origin));
        debug_assert_eq!(id, lane.id);
        let origin = lane.origin + offset;
        let pointer = viewport.clamp(drag.pointer);
        let mut selection = Rect::from_two_pos(origin, pointer);
        // A straight vertical or horizontal drag is still a selection.
        selection.max = selection.max.max(selection.min + vec2(0.5, 0.5));
        let mut keys = if drag.extend {
            drag.selection.clone()
        } else {
            Vec::new()
        };
        keys.extend(
            lane.hit_indices(selection)
                .map(|index| row_key(document, self.rows[index])),
        );
        keys.sort_unstable();
        keys.dedup();
        let painted = selection.intersect(viewport);
        if self.set_marquee_selection(&keys) || complete {
            ui.ctx().request_repaint();
        }
        if complete {
            self.commit_marquee_selection(&keys, ui.ctx());
        } else {
            let accent = self
                .native_workspace_colors
                .as_ref()
                .map_or_else(selection_color, |colors| colors.selected_background);
            if painted.is_positive() {
                let painter = ui.painter().with_clip_rect(viewport);
                painter.rect_filled(
                    painted,
                    0,
                    Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 28),
                );
                painter.rect_stroke(painted, 0, Stroke::new(1.0, accent), StrokeKind::Inside);
            }
            self.marquee = Some(drag);
        }
    }

    fn commit_marquee_selection(&mut self, keys: &[RowKey], context: &egui::Context) {
        self.cancel_worker();
        self.clear_preview();
        self.inspector_tab = 0;
        self.selected = None;
        self.selected_folder = None;
        self.selection_anchor = keys.first().cloned();
        if let [key] = keys {
            self.select_row_key(key, egui::Modifiers::NONE, context);
        }
        context.request_repaint();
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
