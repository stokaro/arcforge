//! Command strip for the Windows and Linux workspace. The desktop still owns
//! the window, menus and dialogs. All buttons use ordinary egui interaction.

use arcforge_core::archive::UpdateMode;
use egui::{Align, Button, Color32, Frame, Layout, Margin, Rect, Response, Ui, pos2, vec2};

use super::{
    ArchiveWorkspace, LineIcon, WorkspaceCommand as Command, chrome_color, desktop_menu,
    horizontal_hairline, paint_icon, selection_color, side_pane,
};

impl ArchiveWorkspace {
    pub(super) fn desktop_toolbar(&mut self, ui: &mut Ui) {
        let state = self.toolbar_state();
        let search = state.search_visible;
        let commands_enabled = !self.inline_filename_review() && !self.drawn_menu_open();
        let height = 44.0 + side_pane::hairline_width(ui.ctx().pixels_per_point());
        egui::Panel::top("desktop_command_strip")
            .exact_size(height + if search { 36.0 } else { 0.0 })
            .frame(Frame::NONE.fill(chrome_color(ui)))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                Frame::NONE
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        let width = ui.available_width();
                        let labels = width >= 738.0;
                        ui.horizontal(|ui| {
                            if !commands_enabled {
                                ui.disable();
                            }
                            let files =
                                Tool::toggle(LineIcon::Sidebar, "Files", state.favorites_visible);
                            self.toolbar_command(ui, files, labels, Command::ToggleFavorites);
                            command_divider(ui);
                            self.toolbar_command(
                                ui,
                                Tool::new(LineIcon::Folder, "Open", state.can_open),
                                labels,
                                Command::OpenArchive,
                            );
                            if width >= 390.0 {
                                self.toolbar_command(
                                    ui,
                                    Tool::new(LineIcon::Add, "Add files", state.can_add),
                                    labels,
                                    Command::AddFiles(UpdateMode::AddReplace),
                                );
                            }
                            if width >= 280.0 {
                                let extract = Tool::menu(
                                    LineIcon::Extract,
                                    "Extract",
                                    state.can_extract_all || state.can_extract_selected,
                                );
                                let response = extract.show(ui, labels);
                                if response.clicked() {
                                    self.open_context_menu(
                                        desktop_menu::extract(&state),
                                        response.rect.left_bottom(),
                                    );
                                }
                            }
                            if width >= 472.0 {
                                command_divider(ui);
                                self.toolbar_command(
                                    ui,
                                    Tool::new(
                                        LineIcon::Save,
                                        "Save changes",
                                        state.can_save || state.can_save_as,
                                    ),
                                    false,
                                    Command::Save,
                                );
                                self.toolbar_command(
                                    ui,
                                    Tool::new(
                                        LineIcon::Delete,
                                        "Delete selected",
                                        state.can_delete,
                                    ),
                                    false,
                                    Command::DeleteSelected,
                                );
                            }
                            let inspector = Tool::toggle(
                                LineIcon::SidebarRight,
                                "Inspector",
                                state.inspector_visible,
                            );
                            let search = Tool::toggle(
                                LineIcon::Search,
                                "Search archive",
                                state.search_visible,
                            )
                            .enabled(state.can_search);
                            let view = Tool::menu(LineIcon::Grid, "View", true);
                            let gap = ui.spacing().item_spacing.x;
                            let mut trailing =
                                search.width(ui, false) + inspector.width(ui, labels) + gap;
                            if width >= 280.0 {
                                trailing += view.width(ui, labels) + 8.0 + 2.0 * gap;
                            }
                            ui.add_space((ui.available_width() - trailing).max(0.0));
                            if width >= 280.0 {
                                let response = view.show(ui, labels);
                                if response.clicked() {
                                    self.open_context_menu(
                                        desktop_menu::view(&state, self.can_open_preview_window()),
                                        response.rect.left_bottom(),
                                    );
                                }
                                command_divider(ui);
                            }
                            self.toolbar_command(ui, search, false, Command::ToggleSearch);
                            self.toolbar_command(ui, inspector, labels, Command::ToggleInspector);
                        });
                    });
                if search {
                    Frame::NONE
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                self.archive_search_field(
                                    ui,
                                    self.workspace_idle(),
                                    ui.available_width().min(360.0),
                                );
                            });
                        });
                }
                horizontal_hairline(ui);
            });
    }

    fn toolbar_command(&mut self, ui: &mut Ui, tool: Tool, label: bool, command: Command) {
        if tool.show(ui, label).clicked() {
            self.dispatch_command(command, ui.ctx());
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

    fn width(&self, ui: &Ui, show_label: bool) -> f32 {
        let label_width = self
            .label(ui, show_label)
            .map_or(0.0, |label| 6.0 + label.size().x);
        (33.0 + label_width + if self.dropdown { 12.0 } else { 0.0 })
            .ceil()
            .max(34.0)
    }

    fn show(self, ui: &mut Ui, show_label: bool) -> Response {
        let dark = ui.visuals().dark_mode;
        let label = self.label(ui, show_label);
        let icon_size = 17.0;
        let gap = 6.0;
        let label_width = label.as_ref().map_or(0.0, |label| gap + label.size().x);
        let dropdown_width = if self.dropdown { 12.0 } else { 0.0 };
        let content_width = icon_size + label_width + dropdown_width;
        let selected = self.selected == Some(true);
        let response = ui
            .scope(|ui| {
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
                ui.add_enabled(
                    self.enabled,
                    Button::new("")
                        .min_size(vec2((content_width + 16.0).ceil().max(34.0), 34.0))
                        .corner_radius(5)
                        .selected(selected)
                        .frame_when_inactive(selected),
                )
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
        let color = if enabled {
            ui.visuals().text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        let left = center.x - content_width / 2.0;
        paint_icon(
            ui.painter(),
            Rect::from_center_size(
                pos2(left + icon_size / 2.0, center.y),
                vec2(icon_size, icon_size),
            ),
            self.icon,
            color,
        );
        if let Some(label) = label {
            ui.painter().galley(
                pos2(left + icon_size + gap, center.y - label.size().y / 2.0),
                label,
                color,
            );
        }
        if self.dropdown {
            let x = left + icon_size + dropdown_width + label_width - 3.0;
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
                egui::Stroke::new(1.0, selection_color()),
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
