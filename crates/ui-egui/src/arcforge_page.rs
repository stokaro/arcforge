//! Where ArcForge Unpacker points to ArcForge (#1163): one line at the lower
//! edge of its empty window, the button in the alert about a file that only
//! ArcForge opens, and the File and Help menus. Nothing comes up by itself, and
//! nothing counts how often the application was used.

use std::sync::{Arc, LazyLock};

use arcforge_core::EditionFeature;

use super::typography::{self, METRICS};
use super::{ArchiveWorkspace, quiet_color};

/// The same ArcForge product page for the empty window, alerts and both menus.
/// scripts/test_mas_listing.py checks the ID against the App Store listing.
pub(super) const ADDRESS: &str = "macappstore://apps.apple.com/app/id6844269021";

/// The alert button.
pub(super) const SHOW: &str = "View ArcForge in App Store";

/// True for each level of ArcForge (#1161): the free one creates archives, and
/// Pro opens the other formats.
const LINE: &str = "ArcForge creates ZIP files. Pro opens RAR and 7z.";
const LINK: &str = "View in App Store";

/// Text is measured with the current width, platform fonts and zoom before
/// the empty window lays out the drop target and its Open button.
pub(super) struct Footer {
    text: Arc<egui::Galley>,
    foreground: egui::Color32,
    place: egui::Rect,
}
impl Footer {
    pub(super) fn height(&self) -> f32 {
        self.place.height()
    }
}

const ICON: f32 = 20.0;
const GAP: f32 = 8.0;

/// The icon of ArcForge, 64 pixels wide for a display with two pixels a point.
pub(super) fn icon(context: &egui::Context) -> Option<egui::TextureId> {
    static PICTURE: LazyLock<Option<egui::ColorImage>> = LazyLock::new(|| {
        let bytes = include_bytes!("../../../assets/brand/hicolor/64.png");
        let picture = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .ok()?
            .into_rgba8();
        let size = [picture.width() as usize, picture.height() as usize];
        Some(egui::ColorImage::from_rgba_unmultiplied(size, &picture))
    });
    let id = egui::Id::unique("icon of ArcForge");
    if let Some(texture) = context.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return Some(texture.id());
    }
    let texture = context.load_texture(
        "icon of ArcForge",
        PICTURE.clone()?,
        egui::TextureOptions {
            mipmap_mode: Some(egui::TextureFilter::Linear),
            ..egui::TextureOptions::LINEAR
        },
    );
    let shown = texture.id();
    context.data_mut(|data| data.insert_temp(id, texture));
    Some(shown)
}

impl ArchiveWorkspace {
    /// Whether the empty window has the line about ArcForge.
    pub(super) fn points_to_arcforge(&self) -> bool {
        !self.has(EditionFeature::Creating)
    }

    pub(super) fn measure_arcforge_line(&self, ui: &egui::Ui) -> Footer {
        let mut place = ui.available_rect_before_wrap();
        let font = typography::regular(METRICS.small);
        let part = |color| egui::TextFormat::simple(font.clone(), color);
        let mut text = egui::text::LayoutJob::default();
        // Increase Contrast keeps the system appearance. Give both parts
        // full contrast and identify the action independently of its color.
        let mut action = part(ui.visuals().hyperlink_color);
        let foreground = if self.increased_contrast {
            let strong = super::appearance::strong_color(ui);
            action.color = strong;
            action.underline = egui::Stroke::new(1.0, strong);
            strong
        } else {
            quiet_color(ui)
        };
        text.append(LINE, 0.0, part(foreground));
        // Keep the full action together on narrow displays.
        let width = (place.width() - ICON - GAP - 24.0).max(1.0);
        let same_line = ui
            .painter()
            .layout_no_wrap(format!("{LINE}  {LINK}"), font.clone(), foreground)
            .size()
            .x
            + 6.0
            <= width;
        if !same_line {
            text.append("\n", 0.0, part(foreground));
        }
        text.append(LINK, if same_line { 6.0 } else { 0.0 }, action);
        text.wrap.max_width = width;
        let text = ui.painter().layout_job(text);
        let height = (text.size().y + 20.0).max(48.0);
        place.min.y = place.max.y - height;
        Footer {
            text,
            foreground,
            place,
        }
    }

    /// One link at the lower edge of the empty window. It is drawn
    /// because AppKit has no control for a link beside a picture.
    pub(super) fn arcforge_line(&mut self, ui: &mut egui::Ui, footer: Footer) {
        let Footer {
            text,
            foreground,
            place,
        } = footer;
        let size = egui::vec2(ICON + GAP + text.size().x, text.size().y.max(ICON));
        let link = egui::Rect::from_center_size(place.center(), size);
        let response = ui
            .interact(
                link.expand(4.0),
                egui::Id::unique("line about ArcForge"),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Link, true, format!("{LINE} {LINK}"))
        });
        if response.has_focus() {
            ui.painter().rect_stroke(
                response.rect,
                4.0,
                ui.visuals().selection.stroke,
                egui::StrokeKind::Outside,
            );
        }
        if let Some(texture) = icon(ui.ctx()) {
            ui.painter().image(
                texture,
                egui::Rect::from_center_size(
                    egui::pos2(link.left() + ICON / 2.0, link.center().y),
                    egui::vec2(ICON, ICON),
                ),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
        let start = egui::pos2(
            link.left() + ICON + GAP,
            link.center().y - text.size().y / 2.0,
        );
        ui.painter().galley(start, text, foreground);
        if response.clicked() {
            self.show_arcforge_page();
        }
    }
}
