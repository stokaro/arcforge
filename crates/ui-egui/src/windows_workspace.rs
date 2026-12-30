//! Document chrome for the Windows workspace. Only the presentation belongs
//! here. Counts, test outcomes and commands come from the open document.
use egui::{
    Align, Align2, Button, Color32, Frame, Layout, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};

use super::{
    ArchiveWorkspace, PreparedDocument, appearance, bounded_display, format_bytes,
    horizontal_hairline, level_label, native_path, quiet_color, typography,
};

fn accent(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(96, 205, 255)
    } else {
        Color32::from_rgb(0, 103, 192)
    }
}

pub(super) fn surface(ui: &Ui) -> Color32 {
    if appearance::system_contrast(ui.ctx()).is_some() {
        return super::content_color(ui);
    }
    if ui.visuals().dark_mode {
        Color32::from_rgb(32, 32, 32)
    } else {
        Color32::from_rgb(250, 251, 253)
    }
}

fn positive(ui: &Ui) -> Color32 {
    appearance::system_contrast(ui.ctx()).map_or_else(
        || {
            if ui.visuals().dark_mode {
                Color32::from_rgb(108, 210, 157)
            } else {
                Color32::from_rgb(0, 122, 73)
            }
        },
        |c| c.window_text,
    )
}

fn check(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
    let stroke = Stroke::new(1.35, positive(ui));
    let c = r.center();
    ui.painter().circle_stroke(c, 6.6, stroke);
    ui.painter().add(egui::Shape::line(
        vec![c + vec2(-3., 0.), c + vec2(-1., 2.), c + vec2(3., -2.)],
        stroke,
    ));
}

fn zip_icon(ui: &Ui, rect: Rect) {
    let p = ui.painter();
    let unit = rect.width() / 16.;
    let pt = |x: f32, y: f32| rect.min + vec2(x, y) * unit;
    let contrast = appearance::system_contrast(ui.ctx());
    let stroke = Stroke::new(
        unit.max(1.),
        contrast.map_or_else(
            || {
                if ui.visuals().dark_mode {
                    Color32::from_rgb(255, 200, 112)
                } else {
                    Color32::from_rgb(152, 85, 0)
                }
            },
            |c| c.window_text,
        ),
    );
    let bg = if contrast.is_some() || ui.visuals().dark_mode {
        Color32::TRANSPARENT
    } else {
        Color32::from_rgb(255, 220, 144)
    };
    p.add(egui::Shape::convex_polygon(
        vec![
            pt(2., 1.),
            pt(10., 1.),
            pt(14., 5.),
            pt(14., 15.),
            pt(2., 15.),
        ],
        bg,
        stroke,
    ));
    p.add(egui::Shape::line(
        vec![pt(10., 1.), pt(10., 5.), pt(14., 5.)],
        stroke,
    ));
    for y in [2., 5., 8.] {
        p.line_segment([pt(6., y), pt(6., y + 1.)], stroke);
    }
    p.circle_stroke(pt(6., 12.), 1.35 * unit, stroke);
}

/// The underline and hit target share the same bounds. Keep the native
/// accessibility roles, selected state and keyboard activation of a tab.
pub(super) fn tabs(ui: &mut Ui, current: &mut u8) -> bool {
    use egui::accesskit::Role;
    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
        n.set_role(Role::TabList);
        n.set_label("Inspector");
    });
    let mut changed = false;
    for (index, title) in (0u8..).zip(["Preview", "Info", "Hex"]) {
        let active = *current == index;
        let font = if active {
            typography::semibold(14.)
        } else {
            typography::regular(14.)
        };
        let text = RichText::new(title).font(font).color(if active {
            appearance::strong_color(ui)
        } else {
            quiet_color(ui)
        });
        let response = ui.add(Button::new(text).frame(false).min_size(vec2(0., 32.)));
        if response.clicked() && !active {
            *current = index;
            changed = true;
            ui.ctx().request_discard("Inspector tab changed");
        }
        let selected = *current == index;
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(Role::Tab);
            node.set_selected(selected);
        });
        if selected {
            let r = response.rect;
            let mark = Rect::from_min_max(
                pos2(r.left() + 4., r.bottom() - 2.5),
                pos2(r.right() - 4., r.bottom()),
            );
            ui.painter().rect_filled(mark, 2., accent(ui));
        }
    }
    changed
}

pub(super) fn property(ui: &mut Ui, label: &str, value: &str) {
    let height = (ui.text_style_height(&egui::TextStyle::Body) + 6.).max(25.);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), height),
        Layout::left_to_right(Align::Center),
        |ui| {
            let width = (ui.available_width() * 0.43).max(0.);
            ui.add_sized(
                vec2(width, height),
                egui::Label::new(RichText::new(label).color(quiet_color(ui)))
                    .truncate()
                    .halign(Align::Min),
            )
            .on_hover_text(label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(egui::Label::new(value).truncate())
                    .on_hover_text(value);
            });
        },
    );
}

impl ArchiveWorkspace {
    pub(super) fn windows_recents(&mut self, ui: &mut Ui, rows: usize) {
        let height = (ui.text_style_height(&egui::TextStyle::Body) + 10.).max(32.);
        let available = ui.available_height();
        let visible = self.recent_archives.len().min(5);
        // Keep the tree scrollable when pins are expanded or text is large.
        let free = (available - 3. * height).max(0.);
        let count = visible.min((free / height) as usize);
        if count == 0 || ui.available_width() < 100. {
            if ui
                .add_enabled(
                    self.can_open_archive(),
                    Button::new("Recent archives…").frame(false),
                )
                .clicked()
            {
                let menu = self.recent_menu(&self.toolbar_state());
                self.open_choice_menu(menu, &ui.response());
            }
            return;
        }
        let size = (height * (count + 1) as f32 + 15.)
            .max(available - height * (rows.min(6) as f32 + 0.5))
            .min(available - height * 2.);
        egui::Panel::bottom("windows_recent_archives")
            .exact_size(size)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(super::sidebar_color(ui)))
            .show(ui, |ui| {
                horizontal_hairline(ui);
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    ui.add_space(4.);
                    let button = ui.add_enabled(
                        self.can_open_archive(),
                        Button::new(
                            RichText::new("Recent archives")
                                .font(typography::semibold(13.))
                                .color(quiet_color(ui)),
                        )
                        .frame(false)
                        .truncate(),
                    );
                    if button.clicked() {
                        self.open_choice_menu(self.recent_menu(&self.toolbar_state()), &button);
                    }
                });
                ui.add_space(5.);
                ui.spacing_mut().item_spacing.y = 0.;
                for index in 0..count {
                    let path = self.recent_archives[index].clone();
                    let name = self.recent_archive_name(&path);
                    let selected = self
                        .document
                        .as_ref()
                        .is_some_and(|doc| doc.snapshot.path() == path);
                    let width = ui.available_width();
                    let response = ui.add_enabled(
                        self.can_open_archive(),
                        Button::new("")
                            .min_size(vec2(width, height))
                            .frame_when_inactive(false),
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), &name)
                    });
                    let rect = response.rect;
                    if selected && !response.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            5.,
                            if ui.visuals().dark_mode {
                                Color32::from_white_alpha(17)
                            } else {
                                Color32::from_black_alpha(12)
                            },
                        );
                    }
                    zip_icon(
                        ui,
                        Rect::from_center_size(rect.left_center() + vec2(14., 0.), vec2(16., 16.)),
                    );
                    let label = super::elide(ui, &name, (width - 34.).max(1.), super::NAME_ELISION);
                    ui.painter()
                        .with_clip_rect(rect.intersect(ui.clip_rect()))
                        .text(
                            rect.left_center() + vec2(31., 0.),
                            Align2::LEFT_CENTER,
                            label,
                            typography::regular(14.),
                            ui.visuals().text_color(),
                        );
                    if response
                        .on_hover_text(native_path::display(&path))
                        .clicked()
                    {
                        self.open_recent_archive(path, ui.ctx());
                    }
                }
            });
    }

    pub(super) fn windows_archive_overview(&mut self, ui: &mut Ui, document: &PreparedDocument) {
        let name = level_label(&document.snapshot);
        let format = &document.snapshot.capabilities().format.label;
        let stats = document.properties.archive;
        let totals = document.totals;
        ui.horizontal(|ui| {
            if ui.available_width() > 163. {
                let (r, _) = ui.allocate_exact_size(vec2(46., 46.), Sense::hover());
                let bg = if ui.visuals().dark_mode {
                    Color32::from_rgb(70, 51, 29)
                } else {
                    Color32::from_rgb(255, 240, 201)
                };
                if appearance::system_contrast(ui.ctx()).is_none() {
                    ui.painter().rect_filled(r, 9., bg);
                }
                zip_icon(ui, r.shrink(11.));
                ui.add_space(4.);
            }
            ui.vertical(|ui| {
                ui.add(
                    egui::Label::new(RichText::new(&name).font(typography::semibold(17.)))
                        .truncate(),
                )
                .on_hover_text(&name);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{format} archive")).color(quiet_color(ui)),
                    )
                    .truncate(),
                );
            });
        });
        ui.add_space(14.);
        horizontal_hairline(ui);
        ui.add_space(8.);
        if document.edits.is_dirty() {
            property(ui, "Entries", &totals.entries.to_string());
        } else {
            property(ui, "Files", &stats.files.to_string());
            property(ui, "Folders", &document.folders.len().to_string());
            if stats.links_or_special > 0 {
                property(ui, "Other entries", &stats.links_or_special.to_string());
            }
        }
        property(
            ui,
            "Size",
            &totals
                .known_size()
                .map_or_else(|| "Unknown".into(), format_bytes),
        );
        property(
            ui,
            "Packed data",
            &totals
                .known_packed()
                .map_or_else(|| "Unknown".into(), format_bytes),
        );
        if let (Some(size), Some(packed)) = (totals.known_size(), totals.known_packed())
            && size > 0
            && packed <= size
        {
            property(ui, "Space saved", &super::size_ratio(size, size - packed));
        }
        let encrypted = if document.properties.header_encrypted == Some(true) {
            "Encrypted headers".into()
        } else if stats.encrypted_entries > 0 {
            super::counted(stats.encrypted_entries, "entry", "entries")
        } else if document.properties.metadata_available {
            "None".into()
        } else {
            "Unknown".into()
        };
        property(ui, "Encryption", &encrypted);
        self.windows_test_summary(ui, document);
        if self.outer_path_items(1).is_empty()
            && let Some(parent) = document.snapshot.path().parent()
        {
            ui.add_space(9.);
            horizontal_hairline(ui);
            ui.add_space(9.);
            ui.label(RichText::new("Location").color(quiet_color(ui)));
            let location = native_path::display(parent);
            ui.add(egui::Label::new(bounded_display(&location)).truncate())
                .on_hover_text(location);
            if self.help.desktop.is_some() {
                ui.add_space(5.);
                if ui
                    .add(Button::new("Show in Explorer").min_size(vec2(0., 30.)))
                    .clicked()
                {
                    self.reveal_path(document.snapshot.path().to_owned(), "The archive", ui.ctx());
                }
            }
        }
        ui.add_space(14.);
        ui.collapsing("Archive comment", |ui| {
            self.archive_comment_editor(ui, document)
        });
    }

    pub(super) fn windows_test_summary(&mut self, ui: &mut Ui, document: &PreparedDocument) {
        if let Some(summary) = self.verified_test_summary(document) {
            ui.add_space(10.);
            horizontal_hairline(ui);
            ui.add_space(12.);
            ui.label(RichText::new("Archive test").font(typography::semibold(16.)));
            ui.horizontal_wrapped(|ui| {
                check(ui);
                ui.colored_label(positive(ui), &summary);
            });
            if let Some(entry) = self.activity.linked(&summary)
                && ui
                    .add(Button::new("Show in Activity").min_size(vec2(0., 30.)))
                    .clicked()
            {
                self.open_activity(Some(entry));
            }
        }
    }
}

pub(super) fn test_status(ui: &mut Ui, status: &str) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let text = RichText::new(status)
            .font(typography::semibold(13.))
            .color(positive(ui));
        let width = (ui.available_width() - 26.).max(1.);
        let label = ui
            .add_sized(
                vec2(width, ui.spacing().interact_size.y),
                egui::Label::new(text).halign(Align::Max).truncate(),
            )
            .on_hover_text(status);
        super::status_announcement::hide_duplicate(&label);
        check(ui);
    });
}
