//! Command strip for the Windows and Linux workspace. The desktop still owns
//! the window, menus and dialogs. All buttons use ordinary egui interaction.

use arcforge_core::archive::UpdateMode;
use arcforge_core::settings::{DesktopToolbar, ToolbarItem, ToolbarLabels};
use egui::{Align, Button, Color32, Frame, Layout, Margin, Rect, Response, Ui, pos2, vec2};

use super::appearance::ContrastScroll as _;
use super::{
    ArchiveWorkspace, LineIcon, MenuCommand, MenuEntry, ToolbarState, WorkspaceCommand as Command,
    appearance, chrome_color, desktop_menu, horizontal_hairline, paint_icon, selection_color,
    side_pane,
};

impl ArchiveWorkspace {
    pub(super) fn desktop_toolbar(&mut self, ui: &mut Ui) {
        let state = self.toolbar_state();
        let search = state.search_visible;
        let controls = self.show_desktop_toolbar
            && self
                .desktop_toolbar_layout
                .items()
                .iter()
                .any(|(_, visible)| *visible);
        if !controls && !search {
            return;
        }
        let commands_enabled = !self.inline_filename_review() && !self.drawn_menu_open();
        let height = if controls { 44.0 } else { 0.0 }
            + side_pane::hairline_width(ui.ctx().pixels_per_point());
        egui::Panel::top("desktop_command_strip")
            .exact_size(height + if search { 36.0 } else { 0.0 })
            .frame(Frame::NONE.fill(chrome_color(ui)))
            .show(ui, |ui| {
                if self.modal_archive_alert_pending() {
                    ui.disable();
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                if controls {
                    Frame::NONE
                        .inner_margin(Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            ui.horizontal(|ui| {
                                if !commands_enabled {
                                    ui.disable();
                                }
                                self.toolbar_items(ui, &state);
                            });
                        });
                }
                if search {
                    Frame::NONE
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let can_close = state.can_search || self.query.is_empty();
                                if ui
                                    .add_enabled(can_close, Button::new("Close search"))
                                    .clicked()
                                {
                                    self.show_search = false;
                                    self.dispatch_command(
                                        Command::SearchQuery(String::new()),
                                        ui.ctx(),
                                    );
                                } else {
                                    self.archive_search_field(
                                        ui,
                                        self.workspace_idle(),
                                        ui.available_width().min(360.0),
                                    );
                                }
                            });
                        });
                }
                horizontal_hairline(ui);
            });
    }

    pub(super) fn toolbar_settings(&mut self, ui: &mut Ui) {
        let mut layout = self.desktop_toolbar_layout;
        let state = self.toolbar_state();
        egui::Panel::bottom("toolbar_settings_actions")
            .frame(Frame::NONE.inner_margin(Margin {
                top: 6,
                ..Margin::ZERO
            }))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let index = layout
                        .items()
                        .iter()
                        .position(|(item, _)| *item == self.settings_toolbar_selection)
                        .expect("the toolbar contains each known command");
                    if ui.add_enabled(index > 0, Button::new("Move up")).clicked() {
                        layout.swap(index, index - 1);
                    }
                    if ui
                        .add_enabled(index + 1 < layout.items().len(), Button::new("Move down"))
                        .clicked()
                    {
                        layout.swap(index, index + 1);
                    }
                    if ui.button("Restore defaults").clicked() {
                        layout = DesktopToolbar::default();
                    }
                });
            });
        ui.label("Button labels");
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (ToolbarLabels::Automatic, "Automatic"),
                (ToolbarLabels::Icons, "Icons only"),
                (ToolbarLabels::IconsAndText, "Icons and text"),
                (ToolbarLabels::Text, "Text only"),
            ] {
                ui.radio_value(&mut layout.labels, mode, appearance::window_text(ui, label));
            }
        });
        ui.add_space(12.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_contrasted(ui, |ui| {
                egui::Grid::new("desktop_toolbar_order")
                    .min_col_width(82.0)
                    .show(ui, |ui| {
                        ui.label(appearance::strong(ui, "Command"));
                        ui.label(appearance::strong(ui, "Show"));
                        ui.end_row();
                        for &(item, mut visible) in self.desktop_toolbar_layout.items() {
                            let label = tool(item, &state).label;
                            ui.selectable_value(&mut self.settings_toolbar_selection, item, label);
                            let response = ui.checkbox(&mut visible, "");
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::CheckBox,
                                    true,
                                    visible,
                                    format!("Show {label}"),
                                )
                            });
                            if response.changed() {
                                layout.set_visible(item, visible);
                            }
                            ui.end_row();
                        }
                    });
            });
        self.update_desktop_toolbar(layout, ui.ctx());
    }

    pub(super) fn desktop_toolbar_names(&self) -> [&'static str; ToolbarItem::DEFAULT_ORDER.len()] {
        let state = self.toolbar_state();
        ToolbarItem::DEFAULT_ORDER.map(|item| tool(item, &state).label)
    }

    pub(super) fn update_desktop_toolbar(
        &mut self,
        layout: DesktopToolbar,
        context: &egui::Context,
    ) {
        if layout != self.desktop_toolbar_layout {
            self.desktop_toolbar_layout = layout;
            self.save_setting(super::preferences::Change::DesktopToolbar(layout), context);
            context.request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    fn toolbar_items(&mut self, ui: &mut Ui, state: &ToolbarState) {
        let layout = self.desktop_toolbar_layout;
        let space = ui.available_width();
        let gap = ui.spacing().item_spacing.x;
        let automatic = layout == DesktopToolbar::default();
        let mut visible = Vec::new();
        let mut overflow = Vec::new();
        for &(item, enabled) in layout.items() {
            if !enabled {
                continue;
            }
            let mode = match layout.labels {
                ToolbarLabels::Automatic
                    if space >= 738.0
                        && !matches!(
                            item,
                            ToolbarItem::Save | ToolbarItem::Delete | ToolbarItem::Search
                        ) =>
                {
                    ToolbarLabels::IconsAndText
                }
                ToolbarLabels::Automatic => ToolbarLabels::Icons,
                mode => mode,
            };
            let separator = if automatic
                && space >= 400.0
                && matches!(
                    item,
                    ToolbarItem::Open | ToolbarItem::Save | ToolbarItem::View
                ) {
                8.0 + gap
            } else {
                0.0
            };
            let entry = (
                item,
                mode,
                tool(item, state).width(ui, mode) + gap + separator,
            );
            let preferred = !automatic
                || match item {
                    ToolbarItem::Add => space >= 390.0,
                    ToolbarItem::Extract | ToolbarItem::View => space >= 280.0,
                    ToolbarItem::Save | ToolbarItem::Delete => space >= 472.0,
                    _ => true,
                };
            if preferred {
                visible.push(entry);
            } else {
                overflow.push(item);
            }
        }

        let more = Tool::menu(LineIcon::More, "More commands", true);
        let more_width = more.width(ui, ToolbarLabels::Icons) + gap;
        let mut width: f32 = visible.iter().map(|(_, _, width)| width).sum();
        while width + if overflow.is_empty() { 0.0 } else { more_width } > space {
            let Some((item, _, removed)) = visible.pop() else {
                break;
            };
            width -= removed;
            overflow.push(item);
        }
        if !overflow.is_empty() {
            // Keep the user's order, including commands suppressed by compact mode.
            overflow = layout
                .items()
                .iter()
                .map(|&(item, _)| item)
                .filter(|item| overflow.contains(item))
                .collect();
        }

        if automatic {
            let split = visible
                .iter()
                .position(|(item, _, _)| {
                    matches!(
                        item,
                        ToolbarItem::View | ToolbarItem::Search | ToolbarItem::Inspector
                    )
                })
                .unwrap_or(visible.len());
            for &(item, mode, _) in &visible[..split] {
                if space >= 400.0 && matches!(item, ToolbarItem::Open | ToolbarItem::Save) {
                    command_divider(ui);
                }
                self.show_toolbar_item(ui, state, item, mode);
            }
            let trailing = visible[split..]
                .iter()
                .map(|(_, _, width)| width)
                .sum::<f32>();
            let menu_width = if overflow.is_empty() { 0.0 } else { more_width };
            let separator = if space >= 400.0
                && visible[split..]
                    .iter()
                    .any(|(item, _, _)| *item == ToolbarItem::View)
            {
                8.0 + gap
            } else {
                0.0
            };
            ui.add_space((ui.available_width() - trailing - menu_width).max(0.0));
            self.show_toolbar_overflow(ui, state, &overflow, more);
            for &(item, mode, _) in &visible[split..] {
                if item == ToolbarItem::Search && separator > 0.0 {
                    command_divider(ui);
                }
                self.show_toolbar_item(ui, state, item, mode);
            }
        } else {
            for (item, mode, _) in visible {
                self.show_toolbar_item(ui, state, item, mode);
            }
            self.show_toolbar_overflow(ui, state, &overflow, more);
        }
    }

    fn show_toolbar_item(
        &mut self,
        ui: &mut Ui,
        state: &ToolbarState,
        item: ToolbarItem,
        mode: ToolbarLabels,
    ) {
        let response = tool(item, state).show(ui, mode);
        if response.clicked() {
            match toolbar_command(item) {
                Some(command) => self.dispatch_command(command, ui.ctx()),
                None => self.open_context_menu(
                    self.toolbar_submenu(item, state),
                    response.rect.left_bottom(),
                ),
            }
        }
    }

    fn toolbar_submenu(&self, item: ToolbarItem, state: &ToolbarState) -> Vec<MenuEntry> {
        match item {
            ToolbarItem::Extract => desktop_menu::extract(state),
            ToolbarItem::View => desktop_menu::view(state, self.can_open_preview_window()),
            _ => Vec::new(),
        }
    }

    fn show_toolbar_overflow(
        &mut self,
        ui: &mut Ui,
        state: &ToolbarState,
        overflow: &[ToolbarItem],
        more: Tool,
    ) {
        if overflow.is_empty() {
            return;
        }
        let response = more.show(ui, ToolbarLabels::Icons);
        if response.clicked() {
            let entries = overflow
                .iter()
                .map(|&item| {
                    let tool = tool(item, state);
                    match toolbar_command(item) {
                        Some(command) => MenuEntry::Item {
                            title: tool.label.into(),
                            enabled: tool.enabled,
                            checked: tool.selected,
                            radio: false,
                            shortcut: None,
                            command: MenuCommand::Workspace(command),
                        },
                        None => MenuEntry::Submenu {
                            title: tool.label.into(),
                            enabled: tool.enabled,
                            entries: self.toolbar_submenu(item, state),
                        },
                    }
                })
                .collect();
            self.open_context_menu(entries, response.rect.left_bottom());
        }
    }
}

fn toolbar_command(item: ToolbarItem) -> Option<Command> {
    Some(match item {
        ToolbarItem::Files => Command::ToggleFavorites,
        ToolbarItem::Open => Command::OpenArchive,
        ToolbarItem::Add => Command::AddFiles(UpdateMode::AddReplace),
        ToolbarItem::Save => Command::Save,
        ToolbarItem::Delete => Command::DeleteSelected,
        ToolbarItem::Search => Command::ToggleSearch,
        ToolbarItem::Inspector => Command::ToggleInspector,
        ToolbarItem::Extract | ToolbarItem::View => return None,
    })
}

fn tool(item: ToolbarItem, state: &ToolbarState) -> Tool {
    match item {
        ToolbarItem::Files => Tool::toggle(LineIcon::Sidebar, "Files", state.favorites_visible),
        ToolbarItem::Open => Tool::new(LineIcon::Folder, "Open", state.can_open),
        ToolbarItem::Add => Tool::new(LineIcon::Add, "Add files", state.can_add),
        ToolbarItem::Extract => Tool::menu(
            LineIcon::Extract,
            "Extract",
            state.can_extract_all || state.can_extract_selected,
        ),
        ToolbarItem::Save => Tool::new(
            LineIcon::Save,
            "Save changes",
            state.can_save || state.can_save_as,
        ),
        ToolbarItem::Delete => Tool::new(LineIcon::Delete, "Delete selected", state.can_delete),
        ToolbarItem::View => Tool::menu(LineIcon::Grid, "View", true),
        ToolbarItem::Search => {
            Tool::toggle(LineIcon::Search, "Search archive", state.search_visible)
                .enabled(state.can_search)
        }
        ToolbarItem::Inspector => {
            Tool::toggle(LineIcon::SidebarRight, "Inspector", state.inspector_visible)
        }
    }
}

struct Tool {
    icon: LineIcon,
    label: &'static str,
    enabled: bool,
    selected: Option<bool>,
    dropdown: bool,
}

impl Tool {
    fn new(icon: LineIcon, label: &'static str, enabled: bool) -> Self {
        Self {
            icon,
            label,
            enabled,
            selected: None,
            dropdown: false,
        }
    }

    fn toggle(icon: LineIcon, label: &'static str, selected: bool) -> Self {
        Self {
            selected: Some(selected),
            ..Self::new(icon, label, true)
        }
    }

    fn menu(icon: LineIcon, label: &'static str, enabled: bool) -> Self {
        Self {
            dropdown: true,
            ..Self::new(icon, label, enabled)
        }
    }

    fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    fn label(&self, ui: &Ui, show_label: bool) -> Option<std::sync::Arc<egui::Galley>> {
        show_label.then(|| {
            ui.painter().layout_no_wrap(
                self.label.into(),
                egui::TextStyle::Button.resolve(ui.style()),
                Color32::PLACEHOLDER,
            )
        })
    }

    fn width(&self, ui: &Ui, mode: ToolbarLabels) -> f32 {
        let label = self.label(ui, mode != ToolbarLabels::Icons);
        (self.content_width(mode, label.as_deref()) + 16.0)
            .ceil()
            .max(34.0)
    }

    fn content_width(&self, mode: ToolbarLabels, label: Option<&egui::Galley>) -> f32 {
        let icon = if mode == ToolbarLabels::Text {
            0.0
        } else {
            17.0
        };
        let text = label.map_or(0.0, |label| {
            label.size().x + if icon > 0.0 { 6.0 } else { 0.0 }
        });
        icon + text + if self.dropdown { 12.0 } else { 0.0 }
    }

    fn show(self, ui: &mut Ui, mode: ToolbarLabels) -> Response {
        let dark = ui.visuals().dark_mode;
        let contrast = appearance::system_contrast(ui.ctx());
        let label = self.label(ui, mode != ToolbarLabels::Icons);
        let icon_size = 17.0;
        let content_width = self.content_width(mode, label.as_deref());
        let selected = self.selected == Some(true);
        let response = ui
            .scope(|ui| {
                if contrast.is_none() {
                    let widgets = &mut ui.visuals_mut().widgets;
                    widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                    widgets.inactive.bg_stroke = egui::Stroke::NONE;
                    widgets.hovered.weak_bg_fill = if dark {
                        Color32::from_white_alpha(20)
                    } else {
                        Color32::from_black_alpha(14)
                    };
                    widgets.hovered.bg_stroke = egui::Stroke::NONE;
                    widgets.active.weak_bg_fill = if dark {
                        Color32::from_white_alpha(30)
                    } else {
                        Color32::from_black_alpha(24)
                    };
                    widgets.active.bg_stroke = egui::Stroke::NONE;
                    ui.visuals_mut().selection.bg_fill = selection_color().gamma_multiply(0.18);
                    ui.visuals_mut().selection.stroke = egui::Stroke::NONE;
                }
                let button = Button::new("")
                    .min_size(vec2((content_width + 16.0).ceil().max(34.0), 34.0))
                    .corner_radius(5)
                    .frame_when_inactive(selected);
                // A selected state, even false, makes a screen reader announce
                // a toggle; commands are plain buttons (#677).
                let button = match self.selected {
                    Some(_) => button.selected(selected),
                    None => button,
                };
                ui.add_enabled(self.enabled, button)
            })
            .inner;
        let enabled = response.enabled();
        response.widget_info(|| match self.selected {
            Some(selected) => {
                egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, selected, self.label)
            }
            None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, self.label),
        });
        let center = response.rect.center();
        let color = if let Some(colors) = contrast {
            if !enabled {
                colors.disabled_text
            } else if selected {
                colors.selected_text
            } else if response.hovered()
                || response.has_focus()
                || response.is_pointer_button_down_on()
                || response.clicked()
            {
                ui.style().interact(&response).fg_stroke.color
            } else {
                colors.window_text
            }
        } else if enabled {
            ui.visuals().text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        let left = center.x - content_width / 2.0;
        let text_start = if mode == ToolbarLabels::Text {
            left
        } else {
            paint_icon(
                ui.painter(),
                Rect::from_center_size(
                    pos2(left + icon_size / 2.0, center.y),
                    vec2(icon_size, icon_size),
                ),
                self.icon,
                color,
            );
            left + icon_size + 6.0
        };
        if let Some(label) = label {
            ui.painter().galley(
                pos2(text_start, center.y - label.size().y / 2.0),
                label,
                color,
            );
        }
        if self.dropdown {
            let x = left + content_width - 3.0;
            ui.painter().add(egui::Shape::line(
                vec![
                    pos2(x - 5.0, center.y - 1.5),
                    pos2(x - 2.5, center.y + 1.0),
                    pos2(x, center.y - 1.5),
                ],
                egui::Stroke::new(1.0, color),
            ));
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                response.rect.shrink(1.0),
                4,
                egui::Stroke::new(1.0, contrast.map_or_else(selection_color, |_| color)),
                egui::StrokeKind::Inside,
            );
        }
        response
            .on_hover_text(self.label)
            .on_disabled_hover_text(self.label)
    }
}

fn command_divider(ui: &mut Ui) {
    let (space, _) = ui.allocate_exact_size(vec2(8.0, 20.0), egui::Sense::hover());
    side_pane::paint_vertical_hairline(ui, space.center().x, space.y_range(), false);
}
