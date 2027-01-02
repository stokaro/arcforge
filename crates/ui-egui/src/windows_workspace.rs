//! Document chrome for the Windows workspace. Only the presentation belongs
//! here. Counts, test outcomes and commands come from the open document.
use egui::{
    Align, Align2, Button, Color32, Frame, Layout, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};

use super::appearance::ContrastScroll as _;
use super::{
    ArchiveWorkspace, PreparedDocument, appearance, bounded_display, format_bytes,
    horizontal_hairline, level_label, native_path, quiet_color, typography,
};

pub(super) const TEXT_PREVIEW_FLOOR: f32 = 108.;

pub(super) fn accent(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(96, 205, 255)
    } else {
        Color32::from_rgb(0, 102, 193)
    }
}

pub(super) fn surface(ui: &Ui) -> Color32 {
    if appearance::system_contrast(ui.ctx()).is_some() {
        return super::content_color(ui);
    }
    if ui.visuals().dark_mode {
        Color32::from_rgb(32, 32, 32)
    } else {
        Color32::from_rgb(251, 251, 253)
    }
}

/// Paint a single document band, leaving any DWM controls unobscured.
#[cfg(any(windows, test))]
pub(super) fn caption_surface(ui: &Ui, band: Rect, controls: egui::Vec2) {
    if appearance::system_contrast(ui.ctx()).is_some() {
        return;
    }
    if ui.visuals().dark_mode {
        if controls == egui::Vec2::ZERO {
            ui.painter().rect_filled(band, 0, surface(ui));
        }
        return;
    }
    // Keep the main stops relative to the window. Only the final transition
    // shortens when the reserved group reaches further into a narrow band.
    let mut visible = band;
    visible.max.x = (band.right() - controls.x.max(0.)).max(band.left());
    let tint = Color32::from_rgb(239, 237, 247);
    let below = Rect::from_min_max(
        pos2(visible.right(), band.top() + controls.y.max(0.)),
        band.max,
    );
    if below.is_positive() {
        ui.painter().rect_filled(below, 0, tint);
    }
    if !visible.is_positive() {
        return;
    }

    let blue = Color32::from_rgb(233, 239, 249);
    let cool = Color32::from_rgb(231, 237, 248);
    let neutral = Color32::from_rgb(233, 237, 247);
    let center = Color32::from_rgb(232, 235, 246);
    let lilac = Color32::from_rgb(235, 237, 247);
    let violet = Color32::from_rgb(237, 235, 247);
    let mut mesh = egui::epaint::Mesh::default();
    let stops = [
        (0., blue),
        (0.08, blue),
        (0.09, neutral),
        (0.12, neutral),
        (0.13, cool),
        (0.24, cool),
        (0.26, neutral),
        (0.37, neutral),
        (0.42, center),
        (0.63, center),
        (0.65, neutral),
        (0.68, neutral),
        (0.70, lilac),
        (0.79, lilac),
        (0.82, violet),
        (0.90, violet),
    ];
    let end = (band.left() + 0.93 * band.width()).min(visible.right());
    let fade = (band.width() * 0.02).min(visible.width() * 0.5);
    let stops = stops
        .into_iter()
        .map(|(fraction, color)| (band.left() + band.width() * fraction, color))
        .take_while(|(x, _)| *x <= end - fade)
        .chain([(end, tint), (band.right(), tint)]);
    for (x, color) in stops {
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(pos2(x, band.top()), color);
        mesh.colored_vertex(pos2(x, band.bottom()), color);
        if i > 0 {
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    ui.painter().with_clip_rect(visible).add(mesh);
}

/// Only the visual state crosses into the workspace. Native hit testing,
/// accessibility bounds and the complete pointer gesture stay with Win32.
#[cfg(any(windows, test))]
#[derive(Clone, Copy)]
pub(super) struct CaptionButtons {
    pub maximized: bool,
    pub hovered: Option<usize>,
    pub pressed: bool,
}

#[cfg(any(windows, test))]
pub(super) fn caption_buttons(ui: &Ui, area: Rect, state: CaptionButtons) {
    if !area.is_positive() || appearance::system_contrast(ui.ctx()).is_some() {
        return;
    }
    let p = ui.painter().with_clip_rect(area);
    let dark = ui.visuals().dark_mode;
    let unit = area.height() / 48.;
    let width = area.width() / 3.;
    let pixels = p.pixels_per_point();
    let edge = |i: usize| ((area.left() + width * i as f32) * pixels).round() / pixels;
    let y = p.round_to_pixel_center(area.center().y + unit);
    let hairline = (unit * pixels).floor().max(1.) / pixels;
    // Keep the 48 DIP document metrics independent of the variable extra
    // inset Windows reports on the left of the group. When the reserved
    // width is smaller, centre each glyph inside its own hit target.
    for (i, inset) in [118., 72., 24.].into_iter().enumerate() {
        let slot = Rect::from_min_max(pos2(edge(i), area.top()), pos2(edge(i + 1), area.bottom()));
        let mut ink = if ui.input(|input| input.focused) {
            appearance::strong_color(ui)
        } else {
            quiet_color(ui)
        };
        if state.hovered == Some(i) {
            let hover = if i == 2 {
                ink = Color32::WHITE;
                if state.pressed {
                    Color32::from_rgb(177, 29, 44)
                } else {
                    Color32::from_rgb(196, 43, 28)
                }
            } else if dark {
                Color32::from_white_alpha(if state.pressed { 16 } else { 25 })
            } else {
                Color32::from_black_alpha(if state.pressed { 24 } else { 16 })
            };
            p.rect_filled(slot, 0, hover);
        }
        let pen = Stroke::new(if i == 2 { unit } else { hairline }, ink);
        let x = if (144. * unit..=150. * unit).contains(&area.width()) {
            area.right() - inset * unit
        } else {
            slot.center().x
        };
        let c = pos2(p.round_to_pixel_center(x), y);
        let half = 4. * unit;
        match i {
            0 => {
                let left = ((x - half) * pixels).round() / pixels;
                let top = ((area.center().y + unit - hairline * 0.5) * pixels).round() / pixels;
                p.rect_filled(
                    Rect::from_min_size(pos2(left, top), vec2(2. * half, hairline)),
                    0,
                    ink,
                )
            }
            1 if state.maximized => {
                let d = vec2(1., -1.) * unit;
                let front = Rect::from_center_size(c - d, vec2(7., 7.) * unit);
                let back = front.translate(d * 2.);
                p.add(egui::Shape::line(
                    vec![
                        pos2(back.left(), front.top()),
                        back.left_top(),
                        back.right_top(),
                        back.right_bottom(),
                        pos2(front.right(), back.bottom()),
                    ],
                    pen,
                ));
                p.rect_stroke(front, 1, pen, egui::StrokeKind::Middle)
            }
            1 => p.rect_stroke(
                Rect::from_center_size(c, vec2(9., 9.) * unit),
                1,
                pen,
                egui::StrokeKind::Middle,
            ),
            _ => {
                let a = vec2(half, half);
                let b = vec2(half, -half);
                p.line_segment([c - a, c + a], pen);
                p.line_segment([c - b, c + b], pen)
            }
        };
    }
}

pub(super) fn search_frame() -> Frame {
    Frame::NONE
        .fill(Color32::from_rgb(249, 251, 253))
        .corner_radius(6)
        .stroke(Stroke::new(1., Color32::from_rgb(221, 225, 232)))
        .inner_margin(egui::Margin {
            left: 10,
            right: 27,
            top: 5,
            bottom: 5,
        })
}

/// The bottom rule belongs to the field, not to the adjacent action.
/// Leave the system focus indication and contrast palette intact.
pub(super) fn field_edge(ui: &Ui, field: &egui::Response, color: Color32) {
    if !field.enabled()
        || field.has_focus()
        || ui.visuals().dark_mode
        || appearance::system_contrast(ui.ctx()).is_some()
    {
        return;
    }
    let rect = field.rect;
    let px = super::side_pane::hairline_width(ui.ctx().pixels_per_point());
    let edge = Rect::from_min_max(
        pos2(rect.left() + 4., rect.bottom() - px),
        pos2(rect.right() - 4., rect.bottom()),
    );
    if edge.is_positive() {
        ui.painter().rect_filled(edge, 0, color);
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
    let stroke = Stroke::new(1., positive(ui));
    let c = r.center();
    ui.painter().circle_stroke(c, 6.4, stroke);
    ui.painter().add(egui::Shape::line(
        vec![
            c + vec2(-2.25, 0.),
            c + vec2(-0.75, 1.5),
            c + vec2(2.25, -1.5),
        ],
        stroke,
    ));
}

/// Built-in locations are identified when the Files worker discovers roots.
/// User pins and the files themselves keep their Shell artwork.
pub(super) fn location_icon(ui: &Ui, r: Rect, label: &str) -> bool {
    let p = ui.painter();
    let pt = |x, y| r.min + vec2(x, y) * (r.width() / 16.);
    let stroke = Stroke::new(1., accent(ui));
    match label {
        "Desktop" => {
            p.rect_stroke(
                Rect::from_min_max(pt(1., 2.), pt(15., 12.)),
                1.6,
                stroke,
                egui::StrokeKind::Middle,
            );
            p.line_segment([pt(8., 12.), pt(8., 15.)], stroke);
            p.line_segment([pt(5., 15.), pt(11., 15.)], stroke);
        }
        "Downloads" => {
            let arrow = Stroke::new(1., positive(ui));
            p.line_segment([pt(8., 1.), pt(8., 11.)], arrow);
            p.add(egui::Shape::line(
                vec![pt(3., 6.), pt(8., 11.), pt(13., 6.)],
                arrow,
            ));
            p.line_segment(
                [pt(2., 14.), pt(14., 14.)],
                Stroke::new(1.2, quiet_color(ui)),
            );
        }
        "Documents" => {
            p.add(egui::Shape::closed_line(
                vec![
                    pt(2., 1.),
                    pt(10., 1.),
                    pt(14., 5.),
                    pt(14., 15.),
                    pt(2., 15.),
                ],
                stroke,
            ));
            p.add(egui::Shape::line(
                vec![pt(10., 1.), pt(10., 5.), pt(14., 5.)],
                stroke,
            ));
            for y in [8., 11.] {
                p.line_segment([pt(5., y), pt(11., y)], stroke);
            }
        }
        _ => return false,
    }
    true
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
            pt(2.5, 2.),
            pt(3.5, 1.),
            pt(10., 1.),
            pt(13.5, 4.5),
            pt(13.5, 14.),
            pt(12.5, 15.),
            pt(3.5, 15.),
            pt(2.5, 14.),
        ],
        bg,
        stroke,
    ));
    p.add(egui::Shape::line(
        vec![pt(10., 1.), pt(10., 4.5), pt(13.5, 4.5)],
        stroke,
    ));
    for y in [2., 5., 8.] {
        p.line_segment([pt(6., y), pt(6., y + 1.)], stroke);
    }
    p.circle_stroke(pt(6., 12.), 1.35 * unit, stroke);
}

/// Keep the chevrons centred on the path text even when the system's
/// punctuation sits below the middle of the line.
pub(super) fn path_separator(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(6., 10.), Sense::hover());
    let c = r.center();
    ui.painter().add(egui::Shape::line(
        vec![c + vec2(-1.5, -3.), c + vec2(1.5, 0.), c + vec2(-1.5, 3.)],
        Stroke::new(0.9, quiet_color(ui)),
    ));
}

/// The underline and hit target share the same bounds. Keep the native
/// accessibility roles, selected state and keyboard activation of a tab.
pub(super) fn tabs(ui: &mut Ui, current: &mut u8) -> bool {
    use egui::accesskit::Role;
    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
        n.set_role(Role::TabList);
        n.set_label("Inspector");
    });
    ui.spacing_mut().item_spacing.x = if ui.available_width() >= 224. {
        19.
    } else {
        7.
    };
    ui.spacing_mut().button_padding.x = 4.;
    ui.add_space(10.);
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
                pos2(r.left() + 0.5, r.bottom() + 2.5),
                pos2(r.right() - 0.5, r.bottom() + 4.5),
            );
            ui.painter().rect_filled(mark, 2., accent(ui));
        }
    }
    changed
}

pub(super) fn properties(ui: &mut Ui, rows: &[(&str, String)]) -> Rect {
    ui.vertical(|ui| {
        for (name, value) in rows {
            property(ui, name, value);
        }
    })
    .response
    .rect
}

pub(super) fn property(ui: &mut Ui, label: &str, value: &str) {
    let height = (ui.text_style_height(&egui::TextStyle::Small) + 3.).max(23.);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), height),
        Layout::left_to_right(Align::Center),
        |ui| {
            let width = (ui.available_width() * 0.43).max(0.);
            ui.allocate_ui_with_layout(
                vec2(width, height),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(label)
                                .font(typography::regular(13.))
                                .color(quiet_color(ui)),
                        )
                        .truncate(),
                    )
                    .on_hover_text(label);
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(value).font(typography::regular(13.)))
                        .truncate(),
                )
                .on_hover_text(value);
            });
        },
    );
}

impl ArchiveWorkspace {
    pub(super) fn windows_recents(&mut self, ui: &mut Ui, rows: usize) {
        let height = (ui.text_style_height(&egui::TextStyle::Body) + 10.).max(33.);
        let available = ui.available_height();
        let visible = self.recent_archives.len().min(5);
        // Give expanded folders the available height. Recent archives
        // remain available through their menu when a full section cannot fit.
        let tree_height = height * (rows.max(2) as f32 + 0.2);
        let free = (available - tree_height - height - 15.).max(0.);
        let count = visible.min((free / height) as usize);
        if count == 0 || ui.available_width() < 100. {
            let button = ui.add_enabled(
                self.can_open_archive(),
                Button::new("Recent archives…").frame(false),
            );
            if button.clicked() {
                let menu = self.recent_menu(&self.toolbar_state());
                self.open_choice_menu(menu, &button);
            }
            return;
        }
        let size = (height * (count + 1) as f32 + 15.)
            .max(available - tree_height)
            .min(available - height * 2.);
        egui::Panel::bottom("windows_recent_archives")
            .exact_size(size)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(super::sidebar_color(ui)))
            .show(ui, |ui| {
                horizontal_hairline(ui);
                ui.add_space(11.);
                ui.horizontal(|ui| {
                    ui.add_space(8.);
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
                            } else if appearance::system_contrast(ui.ctx()).is_some() {
                                Color32::from_black_alpha(9)
                            } else {
                                Color32::from_rgb(235, 237, 241)
                            },
                        );
                    }
                    zip_icon(
                        ui,
                        Rect::from_center_size(rect.left_center() + vec2(15., 0.), vec2(16., 16.)),
                    );
                    let label = super::elide(ui, &name, (width - 34.).max(1.), super::NAME_ELISION);
                    ui.painter()
                        .with_clip_rect(rect.intersect(ui.clip_rect()))
                        .text(
                            rect.left_center() + vec2(34., 0.),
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
                let (r, _) = ui.allocate_exact_size(vec2(48., 48.), Sense::hover());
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
                    egui::Label::new(RichText::new(&name).font(typography::semibold(16.)))
                        .truncate(),
                )
                .on_hover_text(&name);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{format} archive"))
                            .font(typography::regular(13.))
                            .color(quiet_color(ui)),
                    )
                    .truncate(),
                );
            });
        });
        ui.add_space(18.);
        horizontal_hairline(ui);
        ui.add_space(10.);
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
            ui.add(egui::Label::new(native_path::bounded_label(&location)).truncate())
                .on_hover_text(location);
            if self.help.desktop.is_some() {
                ui.add_space(5.);
                if ui.add(secondary_action(ui, "Show in Explorer")).clicked() {
                    self.reveal_path(document.snapshot.path().to_owned(), "The archive", ui.ctx());
                }
            }
        }
        ui.add_space(14.);
        // An unstaged draft must keep its Save and Cancel controls reachable
        // when the user returns to the archive after inspecting an entry.
        let comment = egui::CollapsingHeader::new("Archive comment")
            .id_salt(("archive-comment", &document.snapshot.id))
            .open(self.comment_draft.is_some().then_some(true))
            .show(ui, |ui| self.archive_comment_editor(ui, document));
        if !comment.fully_open()
            && let Some(draft) = &mut self.comment_draft
        {
            // The scroll area only accounts for the revealed portion of the
            // editor. Scroll once more at full height, then leave it alone.
            draft.reveal_after_expansion();
        }
    }

    pub(super) fn windows_test_summary(&mut self, ui: &mut Ui, document: &PreparedDocument) {
        if let Some((summary, entries)) = self.verified_test_summary(document) {
            ui.add_space(10.);
            horizontal_hairline(ui);
            ui.add_space(12.);
            ui.label(RichText::new("Archive test").font(typography::semibold(16.)));
            let verified_file = self.selected_preview_entry(document).filter(|entry| {
                self.selection_count() == 1
                    && matches!(
                        self.test_verdict(entry.id),
                        Some(arcforge_core::archive::EntryVerdict::Verified { .. })
                    )
            });
            let result = if verified_file.is_some() {
                "This file is intact".to_owned()
            } else {
                match entries {
                    1 => "The entry is intact".into(),
                    n => format!("All {n} entries are intact"),
                }
            };
            ui.horizontal(|ui| {
                check(ui);
                ui.colored_label(positive(ui), result);
            });
            if let Some(entry) = verified_file
                && entry.recorded_crc32().is_some()
            {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(24.);
                    ui.label(
                        RichText::new("The size and CRC32 match.")
                            .font(typography::regular(13.))
                            .color(quiet_color(ui)),
                    );
                });
            }
            ui.add_space(16.);
            if let Some(entry) = self.activity.linked(&summary)
                && ui.add(secondary_action(ui, "Show in Activity")).clicked()
            {
                self.open_activity(Some(entry));
            }
        }
    }
}

fn secondary_action(ui: &Ui, title: &'static str) -> Button<'static> {
    let width = ui.available_width().clamp(0., 142.);
    let button = Button::new(title).min_size(vec2(width, 31.));
    if ui.visuals().dark_mode || appearance::system_contrast(ui.ctx()).is_some() {
        button
    } else {
        button.fill(super::content_color(ui))
    }
}

fn test_status(ui: &mut Ui, status: &str) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let text = RichText::new(status)
            .font(typography::semibold(13.))
            .color(positive(ui));
        let width = ui
            .painter()
            .layout_no_wrap(status.to_owned(), typography::semibold(13.), positive(ui))
            .size()
            .x
            .ceil()
            .min((ui.available_width() - 26.).max(1.));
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

impl ArchiveWorkspace {
    pub(super) fn path_in_windows_footer(&self, ctx: &egui::Context) -> bool {
        self.windows_workspace && ctx.content_rect().width() >= 560. && !self.extraction_active()
    }

    /// Reserve the path first. An active command, filter or unsaved change
    /// keeps its own progress, cancellation and status controls.
    pub(super) fn windows_footer(&mut self, ui: &mut Ui) -> bool {
        if !self.path_in_windows_footer(ui.ctx()) {
            return false;
        }
        let Some(document) = self.document.clone() else {
            return false;
        };
        let width = (ui.available_width() * 0.49).min(600.);
        // The small font grows independently of the interaction minimum
        // when Windows' accessibility text size changes.
        let standard = ui.spacing().interact_size.y;
        let small = ui.text_style_height(&egui::TextStyle::Small);
        let height = if small > standard {
            (small + 2. * ui.spacing().button_padding.y)
                .max(ui.text_style_height(&egui::TextStyle::Body))
        } else {
            standard
        };
        let (_, mut bounds) = ui.allocate_space(vec2(width, height));
        if self.selection_count() > 0
            && width > 320.
            && document
                .snapshot
                .capabilities()
                .format
                .id
                .starts_with("zip")
        {
            zip_icon(
                ui,
                Rect::from_center_size(bounds.left_center() + vec2(7., 0.), vec2(16., 16.)),
            );
            bounds.min.x += 22.;
        }
        let mut crumbs = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bounds)
                .layout(Layout::top_down(Align::Min)),
        );
        crumbs.set_clip_rect(bounds.intersect(ui.clip_rect()));
        crumbs.spacing_mut().item_spacing.x = 9.;
        let footer_text =
            if !ui.visuals().dark_mode && appearance::system_contrast(ui.ctx()).is_none() {
                let ink = Color32::from_rgb(73, 78, 87);
                crumbs.visuals_mut().override_text_color = Some(ink);
                ink
            } else {
                quiet_color(ui)
            };
        self.portable_archive_path(&mut crumbs, &document);
        if self.direct_mode
            || self.current.is_some()
            || !self.operations.is_idle()
            || self.collect_indicator().is_some()
            || self.post_actions.progress_shown()
            || self.archive_drag_writing()
            || self.error.is_some()
            || document.edits.is_dirty()
            || self.source_changed
        {
            return false;
        }
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        if self.archive_folders.can_cancel() {
            return false;
        }
        let tested = self
            .verified_test_summary(&document)
            .is_some_and(|(summary, _)| summary == self.status);
        if (tested
            || self.status_is_automatic_preview()
            || self.status
                == super::view_status(self.rows.len(), document.totals.entries as usize, false))
            && let Some(summary) = self.reviewed_selection_summary()
        {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(summary)
                            .font(typography::regular(13.))
                            .color(footer_text),
                    )
                    .truncate(),
                )
                .on_hover_text(&self.status);
            });
            return true;
        }
        if tested {
            test_status(ui, &self.status);
            return true;
        }
        if self.selection_count() == 1
            && let Some(entry) = self.selected_preview_entry(&document)
            && let Some(preview) = self
                .preview
                .as_ref()
                .filter(|p| p.preview.entry_id == entry.id)
            && (preview.image.is_some() || self.windows_plain_text(entry).is_some())
            && preview.image_note.is_none()
            && preview.preview.crc32_verified
            && self.status == super::preview_status(&preview.preview)
            && let Some(size) = entry.recorded_size()
        {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("1 file selected · {}", format_bytes(size)))
                            .font(typography::regular(13.))
                            .color(footer_text),
                    )
                    .truncate(),
                )
                .on_hover_text(&self.status);
            });
            return true;
        }
        let stats = &document.properties.archive;
        if self.selection_count() != 0
            || !self.query.is_empty()
            || self.show_changes
            || self.status
                != super::view_status(self.rows.len(), document.totals.entries as usize, false)
            || stats.links_or_special != 0
        {
            return false;
        }
        let files = super::counted(stats.files, "file", "files");
        let folders = super::counted(document.folders.len() as u64, "folder", "folders");
        let mut summary = format!("{files} · {folders}");
        if let Some(size) = document.totals.known_size() {
            summary.push_str(" · ");
            summary.push_str(&format_bytes(size));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(summary)
                        .font(typography::regular(13.))
                        .color(footer_text),
                )
                .truncate(),
            )
            .on_hover_text(&self.status);
        });
        true
    }

    /// Reuse the loaded preview texture on Info. A selected member's fields
    /// precede the container details. They never describe a staged replacement.
    pub(super) fn windows_file_info(&mut self, ui: &mut Ui, document: &PreparedDocument) {
        let Some(entry) = self.selected_preview_entry(document) else {
            return;
        };
        if self.selection_count() != 1
            || document.edits.files().replaced.contains_key(&entry.id)
            || super::apple_double_view::replaces_preview(document, entry)
        {
            return;
        }
        let picture = self
            .preview
            .as_ref()
            .filter(|preview| {
                preview.preview.entry_id == entry.id
                    && preview.image_note.is_none()
                    && preview.image_error.is_none()
            })
            .and_then(|preview| preview.image.as_ref());
        let thumbnail = picture.is_some() && ui.available_width() >= 220.;
        let name = super::display_basename(entry);
        let kind = self.member_description(entry);
        ui.horizontal(|ui| {
            if thumbnail {
                ui.allocate_ui_with_layout(vec2(66., 50.), Layout::top_down(Align::Min), |ui| {
                    self.inspector_file_preview(ui, document, super::PreviewDisplay::ImageOrText);
                });
                ui.add_space(4.);
            }
            ui.vertical(|ui| {
                ui.add(
                    egui::Label::new(RichText::new(&name).font(typography::semibold(16.)))
                        .truncate(),
                )
                .on_hover_text(&name);
                ui.add(
                    egui::Label::new(
                        RichText::new(&kind)
                            .font(typography::regular(13.))
                            .color(quiet_color(ui)),
                    )
                    .truncate(),
                )
                .on_hover_text(kind);
            });
        });
        ui.add_space(12.);
        horizontal_hairline(ui);
        ui.add_space(8.);
        let folder = entry
            .name
            .display
            .rsplit_once('/')
            .map_or("Archive root", |(folder, _)| folder);
        property(ui, "Folder", &bounded_display(folder));
        if let Some(size) = entry.recorded_size() {
            property(ui, "Size", &super::detailed_size(size));
        }
        if let Some(packed) = entry.recorded_packed_size() {
            property(ui, "Packed", &super::detailed_size(packed));
        }
        if entry.name.provenance != super::NameProvenance::StagedDiskInput {
            property(ui, "Method", &super::method_label(entry));
        }
        property(ui, "Modified", &super::columns::modified(entry));
    }

    fn member_description(&self, entry: &super::ArchiveEntry) -> String {
        let mut kind = super::entry_kind(entry);
        // The texture may have been downsampled. Only read fixed PNG IHDR
        // fields after successful decoding of this member, never texture size.
        if let Some(p) = self
            .preview
            .as_ref()
            .filter(|p| p.preview.entry_id == entry.id && p.image.is_some())
            && let Some([a, b, c, d, e, f, g, h]) = p
                .preview
                .bytes
                .strip_prefix(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR")
                .and_then(|bytes| bytes.first_chunk::<8>())
                .copied()
        {
            let width = u32::from_be_bytes([a, b, c, d]);
            let height = u32::from_be_bytes([e, f, g, h]);
            kind.push_str(&format!(" · {width} × {height}"));
        }
        kind
    }

    /// Only small plain text previews use a wrapping document layout. Large
    /// inputs and highlighted source keep the paged, virtualized renderer.
    fn windows_plain_text(&self, entry: &super::ArchiveEntry) -> Option<&str> {
        let p = self.preview.as_ref()?;
        if p.preview.entry_id != entry.id
            || p.image.is_some()
            || p.pdf
            || p.image_note.is_some()
            || p.image_error.is_some()
            || p.formatted.is_some()
            || p.preview.bytes.len() > 16 * 1024
            || p.text_rows.as_ref()?.len() > 512
            || !entry
                .name
                .display
                .rsplit_once('.')?
                .1
                .eq_ignore_ascii_case("txt")
        {
            return None;
        }
        p.preview.text().filter(|s| !s.contains('\0'))
    }

    /// Keep a decoded image above the name. For text, put the document
    /// under its title and leave room for the integrity result below.
    pub(super) fn windows_preview_header(
        &mut self,
        ui: &mut Ui,
        document: &PreparedDocument,
        entry: &super::ArchiveEntry,
    ) -> Option<Rect> {
        if self.inspector_tab != 0
            || ui.available_width() < 175.
            || document.edits.files().replaced.contains_key(&entry.id)
            || super::apple_double_view::replaces_preview(document, entry)
        {
            return None;
        }
        let picture = self
            .preview
            .as_ref()
            .filter(|preview| {
                preview.preview.entry_id == entry.id
                    && preview.image_note.is_none()
                    && preview.image_error.is_none()
            })
            .and_then(|preview| preview.image.as_ref());
        // A Finder archive can attach a second metadata record to a
        // regular file. Keep its source and summary in view even before
        // the asynchronous read has supplied the rest of the section.
        let metadata_room = if document
            .snapshot
            .apple_double_describing(entry.id)
            .is_empty()
        {
            0.
        } else {
            ui.available_height() * super::SECTION_SHARE
        };
        let preview;
        if let Some(picture) = picture {
            let [w, h] = picture.resolution();
            let width = ui.available_width();
            let mut height = (width * h as f32 / (w.max(1) as f32)).clamp(64., width * 1.1);
            if metadata_room > 0. {
                height = height.min((ui.available_height() - 164. - metadata_room).max(64.));
            }
            preview = ui
                .allocate_ui_with_layout(vec2(width, height), Layout::top_down(Align::Min), |ui| {
                    self.inspector_file_preview(ui, document, super::PreviewDisplay::ImageOrText);
                })
                .response
                .rect;
            ui.add_space(6.);
            self.windows_member_title(ui, entry, true);
            ui.add_space(-6.);
            ui.label(
                RichText::new(self.member_description(entry))
                    .font(typography::regular(13.))
                    .color(quiet_color(ui)),
            );
        } else {
            self.windows_plain_text(entry)?;
            self.windows_member_title(ui, entry, false);
            ui.add_space(-4.);
            let text = self.windows_plain_text(entry)?;
            let subtitle = format!("Text (UTF-8) · {}", format_bytes(text.len() as u64));
            ui.label(
                RichText::new(subtitle)
                    .font(typography::regular(13.))
                    .color(quiet_color(ui)),
            );
            ui.add_space(6.);
            let height = (ui.available_height() - 164. - metadata_room)
                .clamp(TEXT_PREVIEW_FLOOR, ui.available_width() * 1.25);
            preview = Frame::NONE
                .inner_margin(12)
                .corner_radius(4)
                .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                .fill(super::content_color(ui))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("text-preview", &document.snapshot.id, entry.id))
                        .max_height(height)
                        .auto_shrink([false, false])
                        .show_contrasted(ui, |ui| {
                            ui.add(egui::Label::new(text).wrap().selectable(true));
                        })
                        .inner_rect
                })
                .inner;
        }
        ui.add_space(7.);
        horizontal_hairline(ui);
        ui.add_space(6.);
        Some(preview)
    }

    fn windows_member_title(&mut self, ui: &mut Ui, entry: &super::ArchiveEntry, image: bool) {
        let name = super::display_basename(entry);
        ui.horizontal(|ui| {
            let text_width = (ui.available_width() - 38.).max(40.);
            ui.allocate_ui_with_layout(
                vec2(text_width, 23.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&name).font(typography::semibold(16.)))
                            .halign(Align::Min)
                            .truncate(),
                    )
                    .on_hover_text(&name);
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if image
                    && super::icon_button(
                        ui,
                        super::LineIcon::Edit,
                        "Rename (F2)",
                        self.rename_selection_available(),
                        false,
                    )
                    .clicked()
                {
                    self.begin_inline_rename(ui.ctx());
                }
                if !image
                    && super::icon_button(
                        ui,
                        super::LineIcon::OpenPreview,
                        "Open Preview Window (Space)",
                        self.can_open_preview_window(),
                        false,
                    )
                    .clicked()
                {
                    self.open_preview_window(ui.ctx());
                }
            });
        });
    }

    pub(super) fn windows_preview_properties(
        &mut self,
        ui: &mut Ui,
        document: &PreparedDocument,
        entry: &super::ArchiveEntry,
        rows: &[(&str, String)],
    ) -> Rect {
        if self.preview.as_ref().is_some_and(|p| p.image.is_some()) {
            ui.spacing_mut().item_spacing.y = 3.;
            let own = super::jobs::FolderTotals::of(entry);
            if let Some(size) = own.known_size() {
                property(ui, "Size", &format_bytes(size));
            }
            if let Some(size) = own.known_packed() {
                property(ui, "Packed", &format_bytes(size));
            }
            if let (Some(size), Some(packed)) = (own.known_size(), own.known_packed())
                && size > 0
            {
                if packed > size {
                    property(ui, "Overhead", &format_bytes(packed - size));
                } else {
                    property(ui, "Saved", &super::size_ratio(size, size - packed));
                }
            }
            property(
                ui,
                "Modified",
                &short_date(&super::columns::modified(entry)),
            );
        }
        if !self.source_changed
            && self
                .preview
                .as_ref()
                .is_some_and(|p| p.preview.entry_id == entry.id && p.preview.crc32_verified)
        {
            ui.add_space(9.);
            ui.horizontal(|ui| {
                check(ui);
                let label = if entry.recorded_crc32().is_some() {
                    "CRC32 verified"
                } else {
                    "Data verified"
                };
                ui.colored_label(
                    positive(ui),
                    RichText::new(label).font(typography::regular(13.)),
                );
            });
        }
        self.windows_test_summary(ui, document);
        ui.add_space(8.);
        ui.collapsing("All file properties", |ui| {
            for (name, value) in rows {
                property(ui, name, value);
            }
        })
        .header_response
        .rect
    }
}

/// Short dates in the list leave space for the name. The Inspector keeps
/// the timestamp and time zone conventions of the source.
pub(super) fn short_date(value: &str) -> String {
    let Some(date) = value.get(..10) else {
        return value.to_owned();
    };
    if let Ok(date) = date.parse::<jiff::civil::Date>() {
        date.strftime("%-d %b %Y").to_string()
    } else {
        value.to_owned()
    }
}
