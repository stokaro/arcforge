use egui::{AsIdSalt, Frame, Panel, PanelState, Ui, UiBuilder};

const MIN_ARCHIVE_WIDTH: f32 = 280.0;

pub(super) fn hairline_width(pixels_per_point: f32) -> f32 {
    1.0 / pixels_per_point.max(0.01)
}

pub(super) fn paint_vertical_hairline(ui: &Ui, x: f32, y_range: egui::Rangef, inside_left: bool) {
    let width = hairline_width(ui.ctx().pixels_per_point());
    let x = (x / width).round() * width;
    let left = if inside_left { x - width } else { x };
    ui.painter().rect_filled(
        egui::Rect::from_x_y_ranges(left..=left + width, y_range),
        0,
        ui.visuals().widgets.noninteractive.bg_stroke.color,
    );
}

pub(super) fn paint_horizontal_hairline(ui: &Ui, y: f32, x_range: egui::Rangef, inside_top: bool) {
    let width = hairline_width(ui.ctx().pixels_per_point());
    let y = (y / width).round() * width;
    let top = if inside_top { y - width } else { y };
    ui.painter().rect_filled(
        egui::Rect::from_x_y_ranges(x_range, top..=top + width),
        0,
        ui.visuals().widgets.noninteractive.bg_stroke.color,
    );
}

#[derive(Clone, Copy)]
pub(super) enum SidePane {
    Favorites,
    Inspector,
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
struct PaneMotion {
    expanded: bool,
    progress: f32,
    last_frame: f64,
}

#[cfg(target_os = "macos")]
fn macos_progress(ui: &Ui, id: egui::Id, expanded: bool, duration: f32) -> f32 {
    let target = f32::from(expanded);
    let now = ui.input(|input| input.time);
    let progress = ui.data_mut(|data| {
        let mut motion = data.get_temp::<PaneMotion>(id).unwrap_or(PaneMotion {
            expanded,
            progress: target,
            last_frame: now,
        });
        if duration == 0.0 {
            motion.progress = target;
        } else if motion.expanded == expanded {
            let step = ((now - motion.last_frame).max(0.0) / f64::from(duration)) as f32;
            motion.progress = if expanded {
                (motion.progress + step).min(target)
            } else {
                (motion.progress - step).max(target)
            };
        }
        // A toggle starts from the last displayed position at this frame's
        // timestamp. Time spent idle belongs to the preceding position.
        motion.expanded = expanded;
        motion.last_frame = now;
        data.insert_temp(id, motion);
        motion.progress
    });
    if progress != target {
        ui.ctx().request_repaint();
    }
    progress
}

impl SidePane {
    fn name(self) -> &'static str {
        match self {
            Self::Favorites => "favorites",
            Self::Inspector => "inspector",
        }
    }

    fn panel(self, id: impl AsIdSalt) -> Panel {
        match self {
            Self::Favorites => Panel::left(id),
            Self::Inspector => Panel::right(id),
        }
    }

    pub(super) fn fraction(self, ui: &Ui, expanded: bool) -> f32 {
        let context = ui.ctx();
        let id = ui.scope_id().with((self.name(), "slide"));
        let duration = context.global_style().animation_time;
        #[cfg(target_os = "macos")]
        let progress = macos_progress(ui, id, expanded, duration);
        #[cfg(not(target_os = "macos"))]
        let progress = context.animate_bool_with_time(id, expanded, duration);
        // Ease the position in both directions. Using the same curve when
        // reversing keeps the visible fraction continuous.
        progress * progress * (3.0 - 2.0 * progress)
    }

    pub(super) fn width(self, workspace_width: f32, remembered: f32) -> f32 {
        let (initial, minimum, maximum) = self.widths(workspace_width);
        let width = if remembered > 0.0 {
            remembered
        } else {
            initial
        };
        width.clamp(minimum, maximum)
    }

    fn widths(self, workspace_width: f32) -> (f32, f32, f32) {
        let (initial, minimum, share) = match self {
            Self::Favorites => (0.18, 160.0_f32, 0.30),
            Self::Inspector => (0.33, 280.0_f32, 0.50),
        };
        // Both resize handles share the workspace width. Keep their shares
        // independent of the slide fractions so a reversal keeps its width.
        let archive_width = MIN_ARCHIVE_WIDTH.min(workspace_width * (2.0 / 3.0));
        let pane_budget = (workspace_width - archive_width).min(workspace_width * 0.80);
        let maximum = pane_budget * (share / 0.80);
        (initial * workspace_width, minimum.min(maximum), maximum)
    }

    pub(super) fn show(
        self,
        ui: &mut Ui,
        workspace_width: f32,
        remembered: f32,
        fraction: f32,
        frame: Frame,
        draw: impl FnOnce(&mut Ui),
    ) -> f32 {
        if fraction == 0.0 {
            ui.skip_ahead_auto_ids(1);
            return remembered;
        }

        let name = self.name();
        let scope = ui.scope_id().with((name, "contents"));
        let (initial, minimum, maximum) = self.widths(workspace_width);
        let panel_id = ui.scope_id().with(name);
        let preferred = if fraction == 1.0 {
            PanelState::load(ui.ctx(), panel_id).filter(|state| state.size().x > maximum)
        } else {
            None
        };
        let full_width = self
            .width(workspace_width, remembered)
            .min(ui.available_width());
        let visible_width = fraction * full_width;
        let hidden_width = full_width - visible_width;
        // Draw the resting separator ourselves below. egui's standard panel
        // separator is one point wide, which becomes a coarse two-pixel rule
        // on a Retina display. Keep the wide resize target, but use one actual
        // display pixel for the visible AppKit-style hairline.
        let full_inner_width = (full_width - frame.total_margin().sum().x).max(0.0);
        let panel = if fraction == 1.0 {
            self.panel(name)
                .default_size(initial)
                .size_range(minimum..=maximum)
                .resizable(minimum < maximum)
        } else {
            // Reserve only the visible portion. The transient panel has its
            // own ID so it cannot overwrite the user's full-width resize state.
            self.panel((name, "sliding"))
                .exact_size(visible_width)
                .resizable(false)
        };
        let response = panel
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| {
                let mut bounds = ui.available_rect_before_wrap();
                ui.set_min_width(bounds.width());
                if fraction < 1.0 {
                    // A native split view keeps each pane attached to its outer
                    // window edge while the divider moves: the left source list
                    // is revealed toward the right and the right inspector toward
                    // the left. Moving the left pane's contents with its divider
                    // made the transition look like a sliding web drawer.
                    if matches!(self, Self::Inspector) {
                        bounds.min.x -= hidden_width;
                    }
                    bounds.max.x = bounds.min.x + full_inner_width;
                }
                // Keep the content's IDs and wrapping width through the slide.
                // The child inherits the slot's clip and only its visible part
                // paints or receives pointer input.
                let mut content = ui.new_child(UiBuilder::new().scope_id(scope).max_rect(bounds));
                if cfg!(target_os = "macos") {
                    content.spacing_mut().scroll.kinetic.rubber_band = false;
                }
                draw(&mut content);
            });
        let rect = response.response.rect;
        paint_vertical_hairline(
            ui,
            match self {
                Self::Favorites => rect.right(),
                Self::Inspector => rect.left(),
            },
            rect.y_range(),
            matches!(self, Self::Favorites),
        );
        if fraction < 1.0 {
            return remembered;
        }
        let width = response.response.rect.width();
        if let Some(preferred) = preferred
            && width >= maximum - 1.0 / ui.ctx().pixels_per_point()
        {
            // egui remembers the rendered size. Retain the previous size
            // at a temporary cap, while accepting a resize inside the cap.
            ui.ctx()
                .data_mut(|data| data.insert_persisted(panel_id, preferred));
            return preferred.size().x;
        }
        width
    }
}

#[cfg(test)]
mod tests {
    use super::hairline_width;

    #[cfg(target_os = "macos")]
    #[test]
    fn sidebar_motion_starts_at_the_click_after_an_idle_frame() {
        let context = egui::Context::default();
        context.all_styles_mut(|style| style.animation_time = 0.25);
        let tick = |time, expanded| {
            let mut fraction = 0.0;
            let mut output = context.run_ui(
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    fraction = super::SidePane::Favorites.fraction(ui, expanded);
                    ui.ctx().request_repaint();
                },
            );
            output.textures_delta.clear();
            fraction
        };
        assert_eq!(tick(1.0, true), 1.0);
        assert_eq!(tick(10.0, false), 1.0);
        assert!((0.0..1.0).contains(&tick(10.125, false)));
        assert_eq!(tick(10.26, false), 0.0);
    }

    #[test]
    fn a_separator_is_one_display_pixel_at_every_scale() {
        assert_eq!(hairline_width(1.0), 1.0);
        assert_eq!(hairline_width(2.0), 0.5);
        assert_eq!(hairline_width(3.0), 1.0 / 3.0);
    }
}
