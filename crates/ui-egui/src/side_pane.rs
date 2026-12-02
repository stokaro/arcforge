use egui::{AsIdSalt, Frame, Panel, PanelState, Ui, UiBuilder};
use std::sync::Arc;

const MIN_ARCHIVE_WIDTH: f32 = 280.0;

/// Style the renderer-owned Files scroll area. Its virtual rows continue to
/// use the ordinary workspace style.
pub(super) fn macos_files_scroll_style(ui: &mut Ui, always_visible: bool) -> Arc<egui::Style> {
    let rows = ui.style().clone();
    let style = ui.style_mut();
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 11.0,
        floating_width: 6.0,
        floating_allocated_width: if always_visible { 11.0 } else { 0.0 },
        handle_min_length: 26.0,
        bar_inner_margin: 2.0,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.28,
        dormant_handle_opacity: if always_visible { 0.42 } else { 0.0 },
        active_handle_opacity: 0.42,
        interact_handle_opacity: 0.62,
        kinetic: rows.spacing.scroll.kinetic,
        ..egui::style::ScrollStyle::floating()
    };
    let ink = if style.visuals.dark_mode {
        egui::Color32::WHITE
    } else {
        egui::Color32::BLACK
    };
    style.visuals.extreme_bg_color = ink;
    let widgets = &mut style.visuals.widgets;
    for widget in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        widget.fg_stroke.color = ink;
        widget.corner_radius = egui::CornerRadius::same(6);
    }
    rows
}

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

#[derive(Clone, Copy)]
struct PaneMotion {
    expanded: bool,
    progress: f32,
    last_frame: f64,
}

fn pane_progress(ui: &Ui, id: egui::Id, expanded: bool, duration: f32) -> f32 {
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

    fn motion_id(self, ui: &Ui) -> egui::Id {
        ui.scope_id().with((self.name(), "slide"))
    }

    pub(super) fn fraction(self, ui: &Ui, expanded: bool) -> f32 {
        let context = ui.ctx();
        let id = self.motion_id(ui);
        let duration = context.global_style().animation_time;
        let progress = pane_progress(ui, id, expanded, duration);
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
    ) -> (f32, bool) {
        if fraction == 0.0 {
            ui.skip_ahead_auto_ids(1);
            return (remembered, false);
        }

        let name = self.name();
        let scope = ui.scope_id().with((name, "contents"));
        let (_, minimum, maximum) = self.widths(workspace_width);
        let panel_id = ui.scope_id().with(name);
        let preferred = if fraction == 1.0 {
            PanelState::load(ui.ctx(), panel_id).map_or(remembered, |state| state.size().x)
        } else {
            remembered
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
                .default_size(full_width)
                .size_range(minimum..=maximum)
                .resizable(maximum > 0.0)
        } else {
            // Reserve only the visible portion. The transient panel has its
            // own ID so it cannot overwrite the user's full-width resize state.
            self.panel((name, "sliding"))
                .exact_size(visible_width)
                .resizable(false)
        };
        let panel = panel.show_separator_line(false).frame(frame);
        let mut expanded = true;
        let contents = |ui: &mut Ui| {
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
        };
        let macos_files_drag = cfg!(target_os = "macos")
            && matches!(self, Self::Favorites)
            && ui.input(|input| {
                let pointer = &input.pointer;
                let primary = egui::PointerButton::Primary;
                (pointer.primary_down() || pointer.button_released(primary))
                    && !pointer.button_double_clicked(primary)
            });
        let response = if fraction < 1.0 {
            panel.show(ui, contents)
        } else if macos_files_drag {
            // AppKit holds the sidebar at its minimum width until the pointer
            // crosses the midpoint between that width and the window edge.
            // Use egui's alternate panel only to set the pointer threshold.
            // Each call starts expanded, so the alternate panel is never laid out.
            Panel::show_switched(
                ui,
                &mut expanded,
                self.panel((name, "drag threshold"))
                    .exact_size(minimum * 0.5),
                panel,
                |ui, _| contents(ui),
            )
        } else {
            panel
                .show_collapsible(ui, &mut expanded, contents)
                .expect("the pane starts the resize frame expanded")
        };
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
            return (remembered, false);
        }
        let width = response.response.rect.width();
        let at_temporary_cap =
            preferred > maximum && width >= maximum - 1.0 / ui.ctx().pixels_per_point();
        if !expanded || at_temporary_cap {
            // egui normally persists the rendered width on mouse-up. A
            // collapsing handle disappears first. A temporary cap also must
            // preserve the user's wider preference until the window grows.
            let remember = if at_temporary_cap { preferred } else { width };
            let mut outer_rect = rect;
            outer_rect.set_width(remember);
            ui.ctx().data_mut(|data| {
                data.insert_persisted(panel_id, PanelState { outer_rect });
            });
            if !expanded {
                if macos_files_drag {
                    // The drag owns the divider through the snap. Menu and
                    // toolbar actions continue to use the normal pane slide.
                    pane_progress(ui, self.motion_id(ui), false, 0.0);
                }
                ui.ctx().request_repaint();
            }
            return (remember, !expanded);
        }
        (width, false)
    }
}

#[cfg(test)]
mod tests {
    use super::hairline_width;

    #[test]
    fn files_scroller_has_a_track_only_during_bar_interaction() {
        for always_visible in [false, true] {
            let context = egui::Context::default();
            let mut output = context.run_ui(Default::default(), |ui| {
                let original = ui.style().clone();
                let rows = super::macos_files_scroll_style(ui, always_visible);
                assert!(std::sync::Arc::ptr_eq(&rows, &original));
                let scroll = ui.spacing().scroll;
                assert_eq!(scroll.floating_width, 6.0);
                assert_eq!(scroll.bar_width, 11.0);
                assert_eq!(scroll.dormant_background_opacity, 0.0);
                assert_eq!(scroll.active_background_opacity, 0.0);
                assert!(scroll.interact_background_opacity > 0.0);
                assert!(scroll.interact_handle_opacity > scroll.active_handle_opacity);
                assert_eq!(scroll.dormant_handle_opacity > 0.0, always_visible);
                assert_eq!(
                    scroll.allocated_width(),
                    if always_visible {
                        scroll.bar_width
                    } else {
                        0.0
                    }
                );
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn files_scroller_paints_both_thumb_widths() {
        let context = egui::Context::default();
        context.all_styles_mut(|style| {
            style.animation_time = 0.0;
            style.visuals = egui::Visuals::light();
        });
        let render = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(260.0, 340.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    super::macos_files_scroll_style(ui, true);
                    egui::ScrollArea::vertical()
                        .id_salt("test_files")
                        .auto_shrink([false, false])
                        .show(ui, |ui| ui.allocate_space(egui::vec2(100.0, 900.0)));
                },
            );
            output.textures_delta.clear();
            output.shapes
        };
        let find = |shapes: &[egui::epaint::ClippedShape], opacity| {
            let color = egui::Color32::BLACK.gamma_multiply(opacity);
            shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == color && rect.rect.height() > 25.0 => {
                    Some(rect.rect)
                }
                _ => None,
            })
        };
        render(vec![]);
        let resting = render(vec![]);
        let thumb = find(&resting, 0.42).expect("idle Files thumb");
        assert_eq!(thumb.width(), 6.0);
        assert!(find(&resting, 0.28).is_none());

        let hovered = render(vec![egui::Event::PointerMoved(thumb.center())]);
        assert_eq!(find(&hovered, 0.62).expect("hovered thumb").width(), 11.0);
        assert_eq!(find(&hovered, 0.28).expect("hovered track").width(), 11.0);
    }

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
