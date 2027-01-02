//! Command strip for the Windows and Linux workspace. The desktop still owns
//! the window, menus and dialogs. All buttons use ordinary egui interaction.

use arcforge_core::archive::UpdateMode;
use arcforge_core::settings::{DesktopToolbar, ToolbarItem, ToolbarLabels};
use egui::{Align, Button, Color32, Frame, Layout, Margin, Rect, Response, Ui, pos2, vec2};

use super::{
    ArchiveWorkspace, LineIcon, MenuCommand, MenuEntry, ToolbarState, WorkspaceCommand as Command,
    appearance, chrome_color, desktop_menu, horizontal_hairline, paint_icon, selection_color,
    side_pane,
};

impl ArchiveWorkspace {
    pub(super) fn desktop_toolbar(&mut self, ui: &mut Ui) {
        let state = self.toolbar_state();
        let search = self.caption_search.is_none()
            && (state.search_visible
                || self.windows_workspace
                    && self.document.is_some()
                    && (ui.available_width() >= 560.0 || !self.query.is_empty()));
        let controls = self.show_desktop_toolbar
            && (self.windows_workspace
                || self
                    .desktop_toolbar_layout
                    .items()
                    .iter()
                    .any(|(_, visible)| *visible));
        if !controls && !search {
            return;
        }
        let commands_enabled = !self.inline_filename_review() && !self.drawn_menu_open();
        let control_height = button_height(ui, if self.windows_workspace { 32.0 } else { 34.0 });
        let margin = if self.windows_workspace { 8 } else { 5 };
        let height = if controls {
            control_height + 2.0 * f32::from(margin)
        } else {
            0.0
        } + side_pane::hairline_width(ui.ctx().pixels_per_point());
        egui::Panel::top("desktop_command_strip")
            .show_separator_line(!self.windows_workspace)
            .exact_size(
                height
                    + if search {
                        button_height(ui, 28.0) + 8.0
                    } else {
                        0.0
                    },
            )
            .frame(Frame::NONE.fill(chrome_color(ui)))
            .show(ui, |ui| {
                if self.modal_archive_alert_pending() {
                    ui.disable();
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                if controls {
                    Frame::NONE
                        .inner_margin(if self.windows_workspace {
                            Margin {
                                left: 9,
                                right: 4,
                                top: 9,
                                bottom: 7,
                            }
                        } else {
                            Margin::symmetric(10, margin)
                        })
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.x =
                                if self.windows_workspace { 4.0 } else { 3.0 };
                            ui.horizontal(|ui| {
                                if !commands_enabled {
                                    ui.disable();
                                }
                                if self.windows_workspace {
                                    self.windows_strip(ui, &state);
                                } else {
                                    self.toolbar_items(ui, &state);
                                }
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
                // The strip has a lighter rule than the pane and footer
                // dividers. Limit the override to this panel's last shape.
                if self.windows_workspace
                    && !ui.visuals().dark_mode
                    && appearance::system_contrast(ui.ctx()).is_none()
                {
                    ui.visuals_mut().widgets.noninteractive.bg_stroke.color =
                        Color32::from_rgb(225, 227, 233);
                }
                horizontal_hairline(ui);
            });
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

    fn windows_strip(&mut self, ui: &mut Ui, state: &ToolbarState) {
        use ToolbarItem as Item;
        use ToolbarLabels as Labels;
        let layout = self.desktop_toolbar_layout;
        let gap = ui.spacing().item_spacing.x;
        let more = Tool::new(LineIcon::More, "More commands", true);
        let budget = ui.available_width() - more.width(ui, Labels::Icons) - gap;
        let mut tools = layout
            .items()
            .iter()
            .filter_map(|&(item, visible)| {
                if !visible
                    || (self.document.is_none()
                        && !matches!(item, Item::Files | Item::Open | Item::Inspector))
                {
                    return None;
                }
                let labels = match layout.labels {
                    Labels::Automatic
                        if matches!(
                            item,
                            Item::Files | Item::Undo | Item::Save | Item::Delete | Item::Search
                        ) =>
                    {
                        Labels::Icons
                    }
                    Labels::Automatic => Labels::IconsAndText,
                    mode => mode,
                };
                Some((item, labels))
            })
            .collect::<Vec<_>>();
        let scope = self.primary_extraction();
        let size = |item, mode| {
            if item == Item::Extract {
                split_width(ui, &scope.label) + gap
            } else {
                tool(item, state).width(ui, mode) + gap
            }
        };
        let mut used: f32 = tools.iter().map(|&(item, mode)| size(item, mode)).sum();
        // Keep the scope legible. Remove labels before sending entire commands
        // to the native menu. Work in priority order, paint in saved order.
        let priority = [
            Item::Delete,
            Item::Search,
            Item::Undo,
            Item::Save,
            Item::Test,
            Item::Inspector,
            Item::View,
            Item::Add,
            Item::Open,
            Item::Files,
            Item::Extract,
        ];
        if layout.labels == Labels::Automatic {
            for item in priority {
                if used <= budget {
                    break;
                }
                if let Some((_, mode)) = tools.iter_mut().find(|(i, _)| *i == item) {
                    used -= size(item, *mode) - size(item, Labels::Icons);
                    *mode = Labels::Icons;
                }
            }
        }
        let mut overflow = Vec::new();
        for item in priority {
            if used <= budget {
                break;
            }
            if let Some(i) = tools.iter().position(|(id, _)| *id == item) {
                let (_, mode) = tools.remove(i);
                used -= size(item, mode);
                overflow.push(item);
            }
        }
        let mut space = (budget - used).max(0.0);
        for (item, mode) in tools {
            if layout == DesktopToolbar::default() && matches!(item, Item::View | Item::Inspector) {
                ui.add_space(space);
                space = 0.0;
            }
            if item == Item::Extract {
                let (main, arrow) = split_extract(
                    ui,
                    &scope,
                    state.can_extract_all || state.can_extract_selected,
                );
                if main.clicked() {
                    self.prepare_primary_extraction(ui.ctx());
                } else if arrow.clicked() {
                    self.open_choice_menu(self.toolbar_submenu(item, state), &arrow);
                }
            } else {
                self.show_toolbar_item(ui, state, item, mode);
            }
            if layout == DesktopToolbar::default() && item == Item::Extract && space >= 4. {
                ui.add_space(4.);
                space -= 4.;
            }
            if layout == DesktopToolbar::default()
                && matches!(item, Item::Files | Item::Test)
                && space >= 8.0 + gap
            {
                command_divider(ui);
                space -= 8.0 + gap;
            }
        }
        ui.add_space(space);
        let button = more.show(ui, Labels::Icons);
        if button.clicked() {
            let mut entries = vec![desktop_menu::action(
                "New Archive…",
                state.can_open,
                Command::NewArchive,
            )];
            for &(item, _) in layout.items() {
                if !overflow.contains(&item) {
                    continue;
                }
                let button = tool(item, state);
                entries.push(match toolbar_command(item) {
                    Some(command) => desktop_menu::action(button.label, button.enabled, command),
                    None => MenuEntry::Submenu {
                        title: button.label.into(),
                        enabled: button.enabled,
                        entries: self.toolbar_submenu(item, state),
                    },
                });
            }
            entries.push(MenuEntry::Separator);
            entries.extend(self.desktop_menus_for_input(ui.ctx()));
            entries.extend([
                MenuEntry::Separator,
                desktop_menu::action("Activity", true, Command::ShowActivity),
                desktop_menu::action(
                    "Find a Command…",
                    self.can_open_settings(),
                    Command::FindCommand,
                ),
                desktop_menu::action("Settings…", state.can_open_settings, Command::OpenSettings),
            ]);
            self.open_choice_menu(entries, &button);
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
                None if self.native_context_menus => {
                    self.open_choice_menu(self.toolbar_submenu(item, state), &response);
                }
                None => self.open_context_menu(
                    self.toolbar_submenu(item, state),
                    response.rect.left_bottom(),
                ),
            }
        }
    }

    fn toolbar_submenu(&self, item: ToolbarItem, state: &ToolbarState) -> Vec<MenuEntry> {
        match item {
            ToolbarItem::Extract => {
                let mut entries = desktop_menu::extract(state);
                if self.windows_workspace {
                    if self.has_result_scope() {
                        entries.insert(
                            1,
                            super::row_menu::item(
                                "Extract Results…",
                                self.can_review_results(),
                                None,
                                MenuCommand::ExtractResults,
                            ),
                        );
                    }
                    if !self.favorite_places.is_empty() {
                        entries.push(MenuEntry::Submenu {
                            title: "Extract to".into(),
                            enabled: self.primary_extraction().enabled || self.inline_extraction(),
                            entries: self.extraction_places(),
                        });
                    }
                    entries.push(desktop_menu::preset_menu(
                        "Extract with Preset",
                        &state.extract_presets,
                        state.can_extract_all,
                        Command::ExtractWith,
                    ));
                }
                entries
            }
            ToolbarItem::View => desktop_menu::view(state),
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
            if self.native_context_menus {
                self.open_choice_menu(entries, &response);
            } else {
                self.open_context_menu(entries, response.rect.left_bottom());
            }
        }
    }
}

fn toolbar_command(item: ToolbarItem) -> Option<Command> {
    Some(match item {
        ToolbarItem::Files => Command::ToggleFavorites,
        ToolbarItem::Open => Command::OpenArchive,
        ToolbarItem::Add => Command::AddFiles(UpdateMode::AddReplace),
        ToolbarItem::Test => Command::TestArchive,
        ToolbarItem::Undo => Command::Undo,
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
        ToolbarItem::Test => Tool::new(LineIcon::Check, "Test", state.can_test),
        ToolbarItem::Undo => Tool::new(LineIcon::Undo, "Undo", state.can_undo),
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
    const ICON: f32 = if cfg!(windows) { 16. } else { 17. };
    const GAP: f32 = if cfg!(windows) { 8. } else { 6. };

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
            Self::ICON
        };
        let text = label.map_or(0.0, |label| {
            label.size().x + if icon > 0.0 { Self::GAP } else { 0.0 }
        });
        let menu = match (self.dropdown, cfg!(windows)) {
            (false, _) => 0.,
            (true, true) => 18.,
            (true, false) => 12.,
        };
        icon + text + menu
    }

    fn show(self, ui: &mut Ui, mode: ToolbarLabels) -> Response {
        let dark = ui.visuals().dark_mode;
        let contrast = appearance::system_contrast(ui.ctx());
        let label = self.label(ui, mode != ToolbarLabels::Icons);
        let icon_size = Self::ICON;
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
                    ui.visuals_mut().selection.bg_fill = if cfg!(windows) {
                        if dark {
                            Color32::from_white_alpha(20)
                        } else {
                            Color32::from_rgb(235, 237, 241)
                        }
                    } else {
                        selection_color().gamma_multiply(0.18)
                    };
                    ui.visuals_mut().selection.stroke = egui::Stroke::NONE;
                }
                let button = Button::new("")
                    .min_size(vec2(
                        (content_width + 16.0).ceil().max(34.0),
                        button_height(ui, if cfg!(windows) { 31.0 } else { 34.0 }),
                    ))
                    .corner_radius(if cfg!(windows) { 4 } else { 5 })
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
        } else if cfg!(windows) {
            ui.visuals().text_color().gamma_multiply(0.43)
        } else {
            ui.visuals().weak_text_color()
        };
        let left = center.x - content_width / 2.0;
        let text_start = if mode == ToolbarLabels::Text {
            left
        } else {
            command_icon(
                ui.painter(),
                Rect::from_center_size(
                    pos2(left + icon_size / 2.0, center.y),
                    vec2(icon_size, icon_size),
                ),
                self.icon,
                if cfg!(windows) && selected && contrast.is_none() && enabled {
                    super::windows_workspace::accent(ui)
                } else {
                    color
                },
            );
            left + icon_size + Self::GAP
        };
        if let Some(label) = label {
            ui.painter().galley(
                pos2(
                    text_start,
                    label_center(ui, center.y) - label.size().y / 2.0,
                ),
                label,
                color,
            );
        }
        if self.dropdown {
            let x = left + content_width - if cfg!(windows) { 1. } else { 3. };
            let half = if cfg!(windows) { 3.5 } else { 2.5 };
            ui.painter().add(egui::Shape::line(
                vec![
                    pos2(x - 2. * half, center.y - 1.5),
                    pos2(x - half, center.y - 1.5 + half),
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
            .on_hover_text(match self.label {
                "Files" => "Files (Ctrl+B)",
                "Open" => "Open archive (Ctrl+O)",
                "Add files" => "Add files (Ctrl+D)",
                "Test" => "Test archive (Ctrl+T)",
                "Save changes" => "Save changes (Ctrl+S)",
                "Undo" => "Undo (Ctrl+Z)",
                "Search archive" => "Search archive (Ctrl+F)",
                _ => self.label,
            })
            .on_disabled_hover_text(self.label)
    }
}

// Align the optical centre of Windows button text with the 16 DIP symbols.
// At fractional scales the line box can round down to the next pixel.
fn label_center(ui: &Ui, y: f32) -> f32 {
    if cfg!(windows) {
        y - 0.5 * side_pane::hairline_width(ui.ctx().pixels_per_point())
    } else {
        y
    }
}

// These glyphs belong only to the Windows command strip. The toolbar's
// text, shortcut hints and accessible roles still come from Tool.
fn command_icon(painter: &egui::Painter, rect: Rect, icon: LineIcon, color: Color32) {
    if !cfg!(windows) {
        return paint_icon(painter, rect, icon, color);
    }
    let pt = |x: f32, y: f32| rect.min + vec2(x, y) * (rect.width() / 16.);
    let stroke = egui::Stroke::new(1.0, color);
    let line = |v: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            v.iter().map(|&(x, y)| pt(x, y)).collect(),
            stroke,
        ));
    };
    match icon {
        LineIcon::Check => {
            painter.circle_stroke(rect.center(), rect.width() * 0.403, stroke);
            line(&[(5.5, 8.), (7.25, 9.75), (10.75, 6.)]);
        }
        LineIcon::Grid => {
            for y in [3., 8., 13.] {
                line(&[(1.5, y - 1.), (1.5, y + 0.5), (4., y + 0.5)]);
                line(&[(6., y), (14.5, y)]);
            }
        }
        LineIcon::Folder => {
            line(&[
                (1.5, 12.5),
                (1.5, 3.25),
                (2., 2.5),
                (2.75, 2.25),
                (5.75, 2.25),
                (8., 4.5),
                (12., 4.5),
                (13., 5.),
                (13.5, 6.5),
            ]);
            line(&[
                (4., 9.),
                (4.75, 7.5),
                (5.5, 7.),
                (14., 7.),
                (14.75, 7.5),
                (15., 8.25),
                (13.5, 12.75),
                (13., 13.5),
                (12., 13.75),
                (2.75, 13.75),
                (1.75, 13.25),
                (1.5, 12.5),
            ]);
        }
        LineIcon::More => {
            for x in [3.25, 8., 12.75] {
                painter.circle_filled(pt(x, 8.), 1.15, color);
            }
        }
        LineIcon::Undo => {
            line(&[(6., 2.5), (2.5, 6.), (6., 9.5)]);
            line(&[
                (2.5, 6.),
                (10.5, 6.),
                (12., 6.5),
                (13.25, 7.75),
                (13.75, 9.75),
                (13.25, 11.5),
                (12., 12.75),
                (10.5, 13.25),
                (8., 13.25),
            ]);
        }
        LineIcon::Add => {
            line(&[
                (7., 14.5),
                (2., 14.5),
                (2., 1.5),
                (9., 1.5),
                (13., 5.5),
                (13., 8.),
            ]);
            line(&[(9., 1.5), (9., 5.5), (13., 5.5)]);
            line(&[(11.5, 9.), (11.5, 15.)]);
            line(&[(8.5, 12.), (14.5, 12.)]);
        }
        LineIcon::Extract => {
            line(&[
                (1.5, 5.),
                (1.5, 3.),
                (2., 2.25),
                (2.75, 2.),
                (6., 2.),
                (8., 4.),
                (13.25, 4.),
                (14., 4.25),
                (14.5, 5.),
                (14.5, 12.5),
                (14., 13.25),
                (13.25, 13.5),
                (2.75, 13.5),
                (2., 13.25),
                (1.5, 12.),
            ]);
            line(&[(4., 6.5), (1.5, 9.), (4., 11.5)]);
            line(&[(1.5, 9.), (8.5, 9.)]);
        }
        LineIcon::Save => {
            line(&[
                (1.5, 14.5),
                (1.5, 1.5),
                (11., 1.5),
                (14.5, 5.),
                (14.5, 14.5),
                (1.5, 14.5),
            ]);
            line(&[(4., 1.5), (4., 6.), (11., 6.), (11., 1.5)]);
            line(&[(4., 14.5), (4., 9.), (12., 9.), (12., 14.5)]);
        }
        LineIcon::Sidebar | LineIcon::SidebarRight => {
            painter.rect_stroke(rect.shrink(2.), 1., stroke, egui::StrokeKind::Middle);
            let x = if matches!(icon, LineIcon::Sidebar) {
                5.8
            } else {
                10.2
            };
            line(&[(x, 2.), (x, 14.)]);
        }
        _ => paint_icon(painter, rect, icon, color),
    }
}

fn command_divider(ui: &mut Ui) {
    let (space, _) = ui.allocate_exact_size(vec2(8.0, 20.0), egui::Sense::hover());
    side_pane::paint_vertical_hairline(ui, space.center().x, space.y_range(), false);
}

fn button_height(ui: &Ui, minimum: f32) -> f32 {
    minimum.max(ui.text_style_height(&egui::TextStyle::Button) + 8.0)
}

fn split_width(ui: &Ui, label: &str) -> f32 {
    let font = super::typography::semibold(super::METRICS.body);
    let width = ui
        .painter()
        .layout_no_wrap(label.into(), font, Color32::PLACEHOLDER)
        .size()
        .x;
    (width.ceil() + 74.0).max(if ui.max_rect().width() >= 760.0 {
        161.0
    } else {
        0.0
    })
}

fn split_extract(
    ui: &mut Ui,
    scope: &super::extraction_pane::Primary,
    available: bool,
) -> (Response, Response) {
    let width = split_width(ui, &scope.label);
    let system = appearance::system_contrast(ui.ctx());
    let fill = system.map_or(Color32::from_rgb(0, 102, 193), |c| c.selection);
    let text = system.map_or(Color32::WHITE, |c| c.selected_text);
    let make = |ui: &mut Ui, w, enabled, name: &str, left| {
        let corner = egui::CornerRadius {
            nw: 4,
            sw: 4,
            ne: 0,
            se: 0,
        };
        let corner = if left {
            corner
        } else {
            egui::CornerRadius {
                ne: 4,
                se: 4,
                nw: 0,
                sw: 0,
            }
        };
        let button = Button::new("")
            .min_size(vec2(w, button_height(ui, 31.0)))
            .corner_radius(corner)
            .fill(fill);
        let button = if system.is_none() && enabled {
            button.stroke(egui::Stroke::NONE)
        } else {
            button
        };
        let response = ui.add_enabled(enabled, button);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), name)
        });
        let rect = response.rect;
        let center = rect.center();
        let fg = if response.enabled() {
            text
        } else {
            ui.visuals().weak_text_color()
        };
        if response.hovered() && system.is_none() {
            ui.painter()
                .rect_filled(rect, corner, Color32::from_white_alpha(26));
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.shrink(2.0),
                corner,
                egui::Stroke::new(1.5, text),
                egui::StrokeKind::Inside,
            );
        }
        if left {
            let font = super::typography::semibold(super::METRICS.body);
            let label_width = ui
                .painter()
                .layout_no_wrap(name.into(), font.clone(), fg)
                .size()
                .x;
            let label_start = Tool::ICON + Tool::GAP;
            let x = rect.left() + ((rect.width() - label_width - label_start) * 0.5).max(7.);
            command_icon(
                ui.painter(),
                Rect::from_center_size(pos2(x + 8., center.y), vec2(16.0, 16.0)),
                LineIcon::Extract,
                fg,
            );
            ui.painter().text(
                pos2(x + label_start, label_center(ui, center.y)),
                egui::Align2::LEFT_CENTER,
                name,
                font,
                fg,
            );
        } else {
            ui.painter().add(egui::Shape::line(
                vec![
                    center + vec2(-4., -2.),
                    center + vec2(0., 2.),
                    center + vec2(4., -2.),
                ],
                egui::Stroke::new(1.1, fg),
            ));
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_has_popup(egui::accesskit::HasPopup::Menu)
            });
        }
        response
    };
    let main = make(ui, width - 26.0, scope.enabled, &scope.label, true)
        .on_hover_text("Review the destination and output before extracting")
        .on_disabled_hover_text("Choose entries that can be extracted");
    let gap = ui.spacing().item_spacing.x;
    ui.add_space(1.0 - gap);
    let arrow = make(
        ui,
        25.0 - 0.5 * side_pane::hairline_width(ui.ctx().pixels_per_point()),
        available,
        "Extract options",
        false,
    )
    .on_hover_text("Extraction scope and presets");
    (main, arrow)
}
