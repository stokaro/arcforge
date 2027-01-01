use egui::{Key, Modifiers, PointerButton, Rect, Sense, Ui, pos2, vec2};

use super::appearance::ContrastScroll as _;
use super::{
    ArchiveWorkspace, METRICS, RowKey, WorkspaceCommand, appearance, jobs, keys, moving,
    paint_file_type_icon, paint_mark, paint_name_cell, palette, row_display_name, row_full_path,
    row_key, row_mark, typography, workspace_selection_color,
};
use jobs::{PreparedDocument, ViewMode};

pub(super) const VIEWS: [(ViewMode, &str, Key, WorkspaceCommand); 5] = [
    (
        ViewMode::Outline,
        "Outline",
        Key::Num2,
        WorkspaceCommand::ViewOutline,
    ),
    (
        ViewMode::List,
        "List",
        Key::Num1,
        WorkspaceCommand::ViewFlat,
    ),
    (
        ViewMode::Columns,
        "Columns",
        Key::Num3,
        WorkspaceCommand::ViewColumns,
    ),
    (
        ViewMode::Icons,
        "Icons",
        Key::Num4,
        WorkspaceCommand::ViewIcons,
    ),
    (
        ViewMode::FlatList,
        "Flat List",
        Key::Num5,
        WorkspaceCommand::ViewFlatList,
    ),
];

pub(super) fn caption(mode: ViewMode) -> &'static str {
    VIEWS
        .into_iter()
        .find(|view| view.0 == mode)
        .expect("all archive views listed")
        .1
}

const COLUMN_WIDTH: f32 = 210.0;
const COMPACT_COLUMN_MIN_WIDTH: f32 = 180.0;
const ICON_CELL_WIDTH: f32 = 108.0;
const ICON_CELL_HEIGHT: f32 = 88.0;
const ICON_SIDE: f32 = 48.0;

impl ArchiveWorkspace {
    pub(super) fn spatial_entries(&mut self, ui: &mut Ui, document: &PreparedDocument) {
        ui.spacing_mut().scroll.kinetic.rubber_band = false;
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_enabled_ui(!self.blocks_selection && self.workspace_idle(), |ui| {
            if self.applied_view_mode == ViewMode::Columns {
                self.column_entries(ui, document);
            } else {
                self.icon_entries(ui, document);
            }
        });
    }

    fn column_entries(&mut self, ui: &mut Ui, document: &PreparedDocument) {
        let folder = self.applied_folder.clone();
        let lanes = jobs::archive_columns(folder.as_deref());
        let reveal = self.spatial_reveal_index();
        let lane = reveal.and_then(|index| self.rows.get(index)?.column);
        let location_id = ui.scope_id().with("column_location");
        #[cfg(target_os = "macos")]
        let location_id = location_id.with(self.levels.depth());
        let changed_folder = ui.data_mut(|data| {
            let previous = data.get_temp::<Option<String>>(location_id);
            let changed = previous.as_ref() != Some(&folder);
            if changed {
                data.insert_temp(location_id, folder.clone());
            }
            changed
        });
        let viewport_width = ui.available_width();
        let lane_width = if lanes.len() == 2 && viewport_width >= 2.0 * COMPACT_COLUMN_MIN_WIDTH {
            COLUMN_WIDTH.min(viewport_width / 2.0)
        } else {
            COLUMN_WIDTH.min(viewport_width.max(110.0))
        };
        let scroll =
            self.contents_scroll_area(ui, egui::ScrollArea::horizontal(), "archive_column_lanes");
        let scroll = if let Some(lane) = lane.or(changed_folder.then_some(lanes.len() - 1)) {
            scroll.horizontal_scroll_offset(
                ((lane + 1) as f32 * lane_width - viewport_width).max(0.0),
            )
        } else {
            scroll
        };
        let row_height = METRICS.list_row;
        let output = scroll.show_contrasted(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.horizontal_top(|ui| {
                for (column, path) in lanes.iter().enumerate() {
                    let start = self
                        .rows
                        .partition_point(|row| row.column.unwrap_or(0) < column);
                    let end = self
                        .rows
                        .partition_point(|row| row.column.unwrap_or(0) <= column);
                    ui.push_id(("archive_column", *path), |ui| {
                        ui.allocate_ui_with_layout(
                            vec2(lane_width, ui.available_height()),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(lane_width);
                                let height = ui.available_height();
                                let scroll = self.contents_scroll_area(
                                    ui,
                                    egui::ScrollArea::vertical(),
                                    "scroll_area",
                                );
                                let previous_rows = ui.scope_id().with("visible_column_rows");
                                let last_visible = ui.data_mut(|data| {
                                    data.get_temp::<std::ops::Range<usize>>(previous_rows)
                                });
                                let scroll = if let Some(index) = reveal.filter(|index| {
                                    (start..end).contains(index)
                                        && !last_visible
                                            .as_ref()
                                            .is_some_and(|range| range.contains(index))
                                }) {
                                    scroll.vertical_scroll_offset(
                                        index.saturating_sub(start + 3) as f32 * row_height,
                                    )
                                } else {
                                    scroll
                                };
                                let front = ui.next_widget_position().y;
                                let mut content_bottom = front;
                                let lane = scroll.show_rows_contrasted(
                                    ui,
                                    row_height,
                                    end - start,
                                    |ui, range| {
                                        self.track_marquee_lane(
                                            ui,
                                            reveal,
                                            super::marquee::Lane::new(
                                                ui,
                                                previous_rows,
                                                range.start,
                                                start..end,
                                                vec2(ui.available_width(), row_height),
                                                1,
                                            ),
                                        );
                                        ui.data_mut(|data| {
                                            data.insert_temp(
                                                previous_rows,
                                                start + range.start..start + range.end,
                                            )
                                        });
                                        for index in range {
                                            let (rect, response) = ui.allocate_exact_size(
                                                vec2(ui.available_width(), row_height),
                                                super::ARCHIVE_ITEM_SENSE,
                                            );
                                            content_bottom = rect.bottom();
                                            self.spatial_item(
                                                ui,
                                                document,
                                                start + index,
                                                rect,
                                                response,
                                                false,
                                            );
                                        }
                                    },
                                );
                                self.set_marquee_lane_viewport(
                                    lane.inner_rect.intersect(ui.clip_rect()),
                                );
                                if start == end {
                                    ui.painter().text(
                                        lane.inner_rect.center_top() + vec2(0.0, 10.0),
                                        egui::Align2::CENTER_TOP,
                                        "Empty folder",
                                        typography::regular(METRICS.small),
                                        super::quiet_color(ui),
                                    );
                                }
                                self.spatial_empty_area(
                                    ui,
                                    lane.inner_rect,
                                    content_bottom,
                                    (*path).to_owned(),
                                );
                                let bottom = front + height;
                                super::side_pane::paint_vertical_hairline(
                                    ui,
                                    lane.inner_rect.right(),
                                    (front..=bottom).into(),
                                    true,
                                );
                            },
                        );
                    });
                }
            });
        });
        self.list_rect = Some(output.inner_rect);
    }

    fn icon_entries(&mut self, ui: &mut Ui, document: &PreparedDocument) {
        let width = ui.available_width();
        self.icon_columns = ((width / ICON_CELL_WIDTH).floor() as usize).max(1);
        let columns = self.icon_columns;
        // The layout knows the new grid width only after resizing the pane.
        #[cfg(target_os = "macos")]
        if let Some((old_columns, index)) = self.positions.grid.take()
            && columns != old_columns
            && self.reveal_keyboard_row.is_none()
        {
            self.reveal_keyboard_row = Some(index);
        }
        let rows = self.rows.len().div_ceil(columns);
        if rows == 0 {
            ui.weak(if self.applied_query.is_empty() {
                "Empty folder"
            } else {
                "No matching entries"
            });
        }
        let scroll =
            self.contents_scroll_area(ui, egui::ScrollArea::vertical(), "archive_icon_grid");
        #[cfg(target_os = "macos")]
        let scroll = match self.positions.restore.take() {
            Some(offset) => scroll.vertical_scroll_offset(offset),
            None => scroll,
        };
        let reveal = self.spatial_reveal_index();
        let scroll = if let Some(index) = reveal
            && (!self.windows_workspace || !self.visible_rows.contains(&index))
        {
            scroll.vertical_scroll_offset(
                (index / columns).saturating_sub(1) as f32 * ICON_CELL_HEIGHT,
            )
        } else {
            scroll
        };
        let can_request = !cfg!(target_os = "macos") || !self.source_changed;
        if can_request && self.thumbnails.is_none() {
            self.thumbnails = super::thumbnails::Thumbnails::start(ui.ctx());
        }
        if let Some(thumbnails) = &mut self.thumbnails {
            thumbnails.begin(document, ICON_SIDE, ui.ctx().pixels_per_point());
        }
        let mut content_bottom = ui.next_widget_position().y;
        let marquee_id = ui.scope_id().with("archive_icons_marquee");
        let output = scroll.show_rows_contrasted(ui, ICON_CELL_HEIGHT, rows, |ui, range| {
            let width = ui.available_width();
            let cell_width = width / columns as f32;
            self.track_marquee_lane(
                ui,
                reveal,
                super::marquee::Lane::new(
                    ui,
                    marquee_id,
                    range.start,
                    0..self.rows.len(),
                    vec2(cell_width, ICON_CELL_HEIGHT),
                    columns,
                ),
            );
            self.visible_rows = (range.start * columns)..(range.end * columns).min(self.rows.len());
            for row in range {
                let (line, _) =
                    ui.allocate_exact_size(vec2(width, ICON_CELL_HEIGHT), Sense::hover());
                content_bottom = line.bottom();
                let start = row * columns;
                for column in 0..columns {
                    let index = start + column;
                    let bounds = Rect::from_min_size(
                        line.min + vec2(column as f32 * cell_width, 0.0),
                        vec2(cell_width, ICON_CELL_HEIGHT),
                    );
                    if index < self.rows.len() {
                        let response = ui.interact(
                            bounds,
                            ui.scope_id().with(("icon", index)),
                            super::ARCHIVE_ITEM_SENSE,
                        );
                        self.spatial_item(ui, document, index, bounds, response, true);
                    } else {
                        self.spatial_empty_area(
                            ui,
                            Rect::from_min_max(bounds.min, line.max),
                            bounds.top(),
                            self.applied_folder.clone().unwrap_or_default(),
                        );
                        break;
                    }
                }
            }
        });
        if let Some(thumbnails) = &mut self.thumbnails {
            thumbnails.finish();
        }
        #[cfg(target_os = "macos")]
        {
            self.positions.offset = output.state.clamped_offset().y;
        }
        self.list_rect = Some(output.inner_rect);
        self.set_marquee_lane_viewport(output.inner_rect.intersect(ui.clip_rect()));
        self.spatial_empty_area(
            ui,
            output.inner_rect,
            content_bottom,
            self.applied_folder.clone().unwrap_or_default(),
        );
    }

    pub(super) fn spatial_reveal_index(&mut self) -> Option<usize> {
        self.inline_rename
            .as_mut()
            .and_then(|rename| rename.reveal.take())
            .or_else(|| self.reveal_keyboard_row.take())
    }

    fn spatial_item(
        &mut self,
        ui: &mut Ui,
        document: &PreparedDocument,
        index: usize,
        rect: Rect,
        response: egui::Response,
        grid: bool,
    ) {
        let row = self.rows[index];
        let key = row_key(document, row);
        let name = row_display_name(document, row, self.applied_view_mode);
        #[cfg(target_os = "macos")]
        let hidden = self.applied_list_order.show_hidden
            && arcforge_core::archive::is_hidden_archive_path(super::columns::path(document, row));
        let folder = row.folder.map(|folder| &document.folders[folder]);
        let active_path = !grid
            && folder.is_some_and(|folder| {
                self.applied_folder
                    .as_ref()
                    .is_some_and(|path| path.starts_with(folder))
            });
        let selected = self.row_selected(&key);
        if selected {
            self.selected_row_rect = Some(rect);
        }
        let native_colors = self.native_workspace_colors.as_ref();
        let contrast = appearance::system_contrast(ui.ctx());
        let color = if selected {
            let fill = native_colors.map_or_else(
                || workspace_selection_color(ui),
                |colors| colors.selected_background,
            );
            let selection = if grid {
                rect.shrink(5.0)
            } else {
                rect.shrink2(vec2(3.0, 0.0))
            };
            ui.painter().rect_filled(selection, 6, fill);
            native_colors.map_or_else(
                || contrast.map_or(egui::Color32::WHITE, |colors| colors.selected_text),
                |colors| colors.selected_text,
            )
        } else {
            if active_path {
                ui.painter().rect_filled(
                    rect.shrink2(vec2(3.0, 0.0)),
                    6,
                    super::sidebar_selection_color(ui),
                );
            }
            if active_path && let Some(contrast) = contrast {
                contrast.selected_text
            } else {
                self.list_text_color(ui)
            }
        };
        #[cfg(target_os = "macos")]
        let color = if hidden && !selected && !active_path && contrast.is_none() {
            super::quiet_color(ui)
        } else {
            color
        };
        if self.menu_target() == Some(&key) {
            ui.painter().rect_stroke(
                rect.shrink(1.0),
                6,
                egui::Stroke::new(2.0, workspace_selection_color(ui)),
                egui::StrokeKind::Inside,
            );
        }

        let icon = if grid {
            Rect::from_center_size(
                pos2(rect.center().x, rect.top() + 30.0),
                vec2(ICON_SIDE, ICON_SIDE),
            )
        } else {
            Rect::from_center_size(
                pos2(rect.left() + 16.0, rect.center().y),
                vec2(METRICS.list_icon, METRICS.list_icon),
            )
        };
        let entry = row.entry.map(|entry| document.row_entry(entry));
        let icon_name = entry
            .filter(|entry| folder.is_none() && !entry.is_directory)
            .map(|entry| entry.name.display.as_str());
        let pictured = grid
            && matches!(key, RowKey::Entry(_))
            && entry
                .zip(self.thumbnails.as_mut())
                .is_some_and(|(entry, thumbnails)| thumbnails.paint(ui, icon, document, entry));
        if !pictured {
            paint_file_type_icon(
                &mut self.file_icons,
                ui,
                icon,
                icon_name,
                None,
                row.folder
                    .is_some_and(|index| document.folder_has_subfolders(index)),
                color,
            );
        }
        #[cfg(target_os = "macos")]
        self.track_quick_look_anchor(entry.filter(|_| icon_name.is_some()), icon, ui);
        let mark = row_mark(document, row, false);
        if let Some(mark) = &mark {
            paint_mark(
                ui.painter(),
                icon,
                super::content_color(ui),
                palette(ui),
                mark.kind,
            );
        }
        let label = if grid {
            Rect::from_min_max(
                pos2(rect.left() + 5.0, icon.bottom() + 3.0),
                rect.right_bottom() - vec2(5.0, 2.0),
            )
        } else {
            Rect::from_min_max(
                pos2(icon.right() + 3.0, rect.top()),
                rect.right_bottom() - vec2(if folder.is_some() { 18.0 } else { 5.0 }, 0.0),
            )
        };
        let editing = self.rename_cell(ui, &key, label);
        if !editing {
            if grid {
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(label)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                    |ui| {
                        ui.shrink_clip_rect(label);
                        let label = ui.add(
                            // The tile handles selection and activation over both the icon and the name.
                            egui::Label::new(egui::RichText::new(&name).color(color))
                                .selectable(false)
                                .truncate(),
                        );
                        // The tile has the name for assistive technology.
                        super::status_announcement::hide_duplicate(&label);
                    },
                );
            } else {
                paint_name_cell(ui, label, &name, color);
            }
        }
        if !grid && folder.is_some() {
            ui.painter().text(
                pos2(rect.right() - 9.0, rect.center().y),
                egui::Align2::CENTER_CENTER,
                "›",
                typography::regular(METRICS.body),
                color,
            );
        }
        // The selected state, not a toggle: UI Automation then offers a
        // selection item, and AppKit keeps the name (#688).
        response.widget_info(|| {
            #[cfg(target_os = "macos")]
            if hidden {
                return egui::WidgetInfo::labeled(
                    egui::Role::ListBoxOption,
                    ui.is_enabled(),
                    format!("{name}, Hidden"),
                );
            }
            egui::WidgetInfo::labeled(egui::Role::ListBoxOption, ui.is_enabled(), &name)
        });
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_selected(selected);
            // The name does not tell a folder from a file, as the disclosure
            // button of a row in the Outline does.
            #[cfg(target_os = "macos")]
            if icon_name.is_none() {
                node.set_role_description("folder");
            }
            node.add_action(egui::accesskit::Action::Focus);
        });
        // The view takes the focus and the item becomes the one it follows
        // (#712).
        let reader_selects = ui.is_enabled()
            && super::focus_requested(ui, response.id)
            && !self.focus_selected_row(&key, ui.ctx());
        // Screen readers follow the keyboard-selected item (#681).
        if selected
            && self.keyboard_row_key().as_ref() == Some(&key)
            && let Some(holder) = self.archive_focus_holder(ui.ctx())
        {
            let item = response.id.accesskit_id();
            ui.ctx()
                .accesskit_node_builder(holder, |node| node.set_active_descendant(item));
        }
        #[cfg(feature = "native-capture")]
        self.capture_rows.push((row_full_path(document, row), rect));
        let response = if self.context_menu.is_none() && !self.drawn_menu_open() {
            response.on_hover_text(row_full_path(document, row))
        } else {
            response
        };
        if editing || self.entry_context_menu(&response, document, &key, index) {
            return;
        }
        let target = moving::row_drop_folder(document, row);
        if self.drop_hovered(&response, &target) {
            ui.painter().rect_stroke(
                rect.shrink(1.0),
                6,
                egui::Stroke::new(2.0, workspace_selection_color(ui)),
                egui::StrokeKind::Inside,
            );
            if let Some((payload, target)) = self.released_drop(&response, &target) {
                self.drop_payload(payload, target, moving::copy_modifier(ui.ctx()), ui.ctx());
                return;
            }
        }
        if response.drag_started_by(PointerButton::Primary)
            && !self.start_marquee(
                &response,
                Some(super::marquee::file_grip(ui, icon, label, &name, grid)),
            )
            && let Some(payload) = self.drag_payload(&key, index)
        {
            response.dnd_set_drag_payload(payload);
        }
        if !response.clicked() && !response.double_clicked() {
            if reader_selects && !self.end_inline_rename_elsewhere(ui.ctx()) {
                self.select_row_for_browsing(index, Modifiers::NONE, ui.ctx());
            }
            return;
        }
        if super::clicked_by_reader(ui, response.id) {
            self.focus_pane_from_row(super::pane_focus::Pane::Archive, ui.ctx());
        }
        let modifiers = super::click_modifiers(ui, &response);
        if self.end_inline_rename_elsewhere(ui.ctx()) {
            self.select_after_rename = Some((key, modifiers));
            return;
        }
        if let Some(folder) =
            folder.filter(|_| response.double_clicked() || (!grid && modifiers.is_none()))
        {
            self.select_row(index, Modifiers::NONE);
            self.navigate(Some(folder.to_owned()), ui.ctx());
        } else if let Some(entry) = entry.filter(|entry| {
            response.double_clicked() && !entry.is_directory && !matches!(key, RowKey::Staged(_))
        }) {
            self.select_row(index, Modifiers::NONE);
            self.open_file(entry.id, ui.ctx());
        } else {
            self.select_row_for_browsing(index, modifiers, ui.ctx());
        }
    }

    fn spatial_empty_area(
        &mut self,
        ui: &mut Ui,
        bounds: Rect,
        content_bottom: f32,
        folder: String,
    ) {
        let start = content_bottom.max(bounds.top());
        if start >= bounds.bottom() - 1.0 {
            return;
        }
        let rect = Rect::from_min_max(pos2(bounds.left(), start), bounds.max);
        let response = super::pointer_only(
            ui,
            rect,
            ui.scope_id().with(("spatial_empty", folder.as_str())),
        );
        self.start_marquee(&response, None);
        if folder == self.applied_folder.as_deref().unwrap_or_default() {
            self.empty_area_context_menu(&response);
        }
        if response.clicked_by(PointerButton::Primary)
            && !(cfg!(target_os = "macos") && ui.input(|input| input.modifiers.ctrl))
        {
            self.clear_selection();
            self.inspector_tab = 0;
        }
        if self.drop_hovered(&response, &folder)
            && let Some((payload, target)) = self.released_drop(&response, &folder)
        {
            self.drop_payload(payload, target, moving::copy_modifier(ui.ctx()), ui.ctx());
        }
    }

    pub(super) fn select_row_for_browsing(
        &mut self,
        index: usize,
        modifiers: Modifiers,
        context: &egui::Context,
    ) {
        let Some(document) = self.document.clone() else {
            return;
        };
        let Some(row) = self.rows.get(index).copied() else {
            return;
        };
        let key = row_key(&document, row);
        if matches!(key, RowKey::Entry(id)
            if modifiers.is_none() && self.selection_count() == 1
                && self.selected == Some(id)
                && (self.preview.is_some() || self.preview_is_loading(id)))
        {
            return;
        }
        self.select_row(index, modifiers);
        if self
            .selected
            .and_then(|id| document.entry(id))
            .is_some_and(|entry| !entry.is_directory)
        {
            self.preview_selected(context);
        }
    }

    /// The selected row that the arrow keys move from.
    pub(super) fn active_row_key(&self) -> Option<RowKey> {
        self.selected_folder
            .clone()
            .map(RowKey::Folder)
            .or_else(|| self.selected.map(RowKey::Entry))
            .or_else(|| self.selection_anchor.clone())
            .filter(|key| self.row_selected(key))
    }

    /// A screen reader put the focus on this row, and the list takes it. A
    /// selected row becomes the keyboard's row and the selection stays, also
    /// with other rows in it (#733). Returns false for another row, which the
    /// caller selects.
    pub(super) fn focus_selected_row(&mut self, key: &RowKey, context: &egui::Context) -> bool {
        self.focus_pane_from_row(super::pane_focus::Pane::Archive, context);
        let selected = self.row_selected(key);
        if selected {
            self.keyboard_row = Some(key.clone());
        }
        selected
    }

    /// The row that the arrow keys start from, which is the one that screen
    /// readers follow. It is not selected after a folder closed over the
    /// selected row.
    pub(super) fn keyboard_row_key(&self) -> Option<RowKey> {
        self.keyboard_row.clone().or_else(|| self.active_row_key())
    }

    pub(super) fn keyboard_row_index(&self, document: &PreparedDocument) -> Option<usize> {
        let key = self.keyboard_row_key()?;
        self.rows
            .iter()
            .position(|row| super::row_is(document, *row, &key))
    }

    pub(super) fn archive_arrow_keys(&mut self, ui: &mut Ui) {
        let Some(document) = self.document.clone().filter(|_| !self.rows.is_empty()) else {
            return;
        };
        const PAGES: &[Key] = &[Key::Home, Key::End, Key::PageUp, Key::PageDown];
        #[cfg(target_os = "macos")]
        let Some((key, modifiers)) = ui.input_mut(keys::mac_archive_arrow) else {
            return;
        };
        #[cfg(not(target_os = "macos"))]
        let (key, modifiers) = {
            let modifiers = ui.input(|input| input.modifiers);
            if modifiers.command || modifiers.ctrl || modifiers.alt {
                return;
            }
            const ARROWS: &[Key] = &[
                Key::ArrowUp,
                Key::ArrowDown,
                Key::ArrowLeft,
                Key::ArrowRight,
            ];
            let paging = self.windows_workspace && self.archive_focus_holder(ui.ctx()).is_some();
            let Some(key) = ui.input_mut(|input| {
                ARROWS
                    .iter()
                    .chain(if paging { PAGES } else { &[] })
                    .copied()
                    .find(|key| keys::consume(input, modifiers, *key))
            }) else {
                return;
            };
            (key, modifiers)
        };
        let start = self.keyboard_row_index(&document);
        let target = if PAGES.contains(&key) {
            self.archive_page_target(start, key)
        } else if let Some(index) = start {
            let target = self.arrow_target(&document, index, key, ui.ctx());
            // With no row beyond it, the keyboard row itself gets selected.
            if target.is_none()
                && self.selection_count() == 0
                && matches!(key, Key::ArrowUp | Key::ArrowDown)
            {
                Some(index)
            } else {
                target
            }
        } else if matches!(key, Key::ArrowUp | Key::ArrowDown) {
            let column = jobs::archive_columns(self.applied_folder.as_deref()).len() - 1;
            Some(if self.applied_view_mode == ViewMode::Columns {
                self.rows
                    .iter()
                    .position(|row| row.column == Some(column))
                    .unwrap_or(0)
            } else if key == Key::ArrowUp {
                self.rows.len() - 1
            } else {
                0
            })
        } else {
            None
        };
        if let Some(index) = target {
            let modifiers = if start
                .is_some_and(|previous| self.rows[previous].column != self.rows[index].column)
            {
                Modifiers::NONE
            } else {
                modifiers
            };
            self.select_row_for_browsing(index, modifiers, ui.ctx());
            if !self.visible_rows.contains(&index) || self.applied_view_mode == ViewMode::Columns {
                self.reveal_keyboard_row = Some(index);
            }
        }
    }

    // Columns have separate scroll positions. Page keys stay in the current
    // column, even when the adjoining folder contains more rows.
    fn archive_page_target(&self, start: Option<usize>, key: Key) -> Option<usize> {
        let column = start.and_then(|index| self.rows[index].column).or_else(|| {
            self.rows
                .last()?
                .column
                .map(|_| jobs::archive_columns(self.applied_folder.as_deref()).len() - 1)
        });
        let (first, last) = if let Some(column) = column {
            let first = self.rows.partition_point(|row| row.column < Some(column));
            let end = self.rows.partition_point(|row| row.column <= Some(column));
            if first == end {
                return None;
            }
            (first, end - 1)
        } else {
            (0, self.rows.len() - 1)
        };
        let index = start.unwrap_or(first);
        let step = self
            .marquee_lanes
            .iter()
            .find_map(|lane| lane.page_step(index))
            .unwrap_or(1);
        match key {
            Key::Home => Some(first),
            Key::End => Some(last),
            Key::PageUp => Some(index.saturating_sub(step).max(first)),
            Key::PageDown => Some(index.saturating_add(step).min(last)),
            _ => None,
        }
    }

    fn arrow_target(
        &mut self,
        document: &PreparedDocument,
        index: usize,
        key: Key,
        context: &egui::Context,
    ) -> Option<usize> {
        let row = self.rows[index];
        let count = self.rows.len();
        if self.applied_view_mode == ViewMode::Icons {
            return match key {
                Key::ArrowUp => index.checked_sub(self.icon_columns),
                Key::ArrowDown => (index / self.icon_columns + 1
                    < count.div_ceil(self.icon_columns))
                .then_some((index + self.icon_columns).min(count - 1)),
                Key::ArrowLeft => index.checked_sub(1),
                Key::ArrowRight => (index + 1 < count).then_some(index + 1),
                _ => None,
            };
        }
        if matches!(key, Key::ArrowUp | Key::ArrowDown) {
            let adjacent = if key == Key::ArrowUp {
                index.checked_sub(1)
            } else {
                index.checked_add(1)
            };
            return adjacent.filter(|index| {
                self.rows
                    .get(*index)
                    .is_some_and(|next| next.column == row.column)
            });
        }
        let folder = row.folder.map(|folder| &document.folders[folder]);
        if key == Key::ArrowRight {
            let folder = folder?;
            if self.applied_view_mode == ViewMode::Outline {
                if !self.expanded_folders.contains(folder) && !self.outline_all_open() {
                    self.toggle_folder(folder.to_owned(), context);
                } else if self
                    .rows
                    .get(index + 1)
                    .is_some_and(|next| next.depth > row.depth)
                {
                    return Some(index + 1);
                }
            } else if let Some(column) = row.column {
                if self
                    .applied_folder
                    .as_ref()
                    .is_some_and(|path| path.starts_with(folder))
                {
                    return self
                        .rows
                        .iter()
                        .position(|row| row.column == Some(column + 1));
                }
                self.navigate(Some(folder.to_owned()), context);
            } else {
                self.navigate(Some(folder.to_owned()), context);
            }
            return None;
        }
        if self.applied_view_mode == ViewMode::Outline {
            if let Some(folder) = folder
                && self.expanded_folders.contains(folder)
                && !self.outline_all_open()
            {
                self.toggle_folder(folder.to_owned(), context);
                return None;
            }
            if row.depth != 0 {
                return self.rows[..index]
                    .iter()
                    .rposition(|parent| parent.folder.is_some() && parent.depth + 1 == row.depth);
            }
        }
        if let Some(column) = row.column
            && column > 0
        {
            let lanes = jobs::archive_columns(self.applied_folder.as_deref());
            let parent = lanes[column];
            return self.rows.iter().position(|row| {
                row.folder
                    .is_some_and(|folder| &document.folders[folder] == parent)
            });
        }
        if let Some(folder) = self.applied_folder.as_deref() {
            self.navigate(super::enclosing_archive_folder(folder), context);
        }
        None
    }
}
