use egui::{AsIdSalt, Frame, Panel, PanelState, Ui, UiBuilder};
use std::sync::Arc;

#[cfg(target_os = "macos")]
const DIVIDER_PRESS: &str = "macOS pane divider primary press";
#[cfg(target_os = "macos")]
const CLICK_DISTANCE: &str = "macOS divider saved click distance";

#[cfg(target_os = "macos")]
pub(super) fn restore_click_distance(context: &egui::Context) {
    let saved = context.data_mut(|data| data.remove_temp::<f32>(egui::Id::unique(CLICK_DISTANCE)));
    if let Some(saved) = saved {
        context.options_mut(|options| options.input_options.max_click_dist = saved);
    }
}

#[cfg(target_os = "macos")]
pub(super) fn prepare_pointer_input(context: &egui::Context, input: &egui::RawInput) {
    use egui::{Event, Id, Key, PointerButton, ViewportId};

    let press = Id::unique(DIVIDER_PRESS);
    restore_click_distance(context);
    let root = input.viewport_id == ViewportId::ROOT;
    if root
        && (!input.focused
            || input.events.iter().any(|event| {
                matches!(
                    event,
                    Event::PointerButton {
                        button: PointerButton::Primary,
                        pressed: true,
                        ..
                    } | Event::Key {
                        key: Key::Escape,
                        pressed: true,
                        ..
                    } | Event::WindowFocused(false)
                )
            }))
    {
        context.data_mut(|data| data.remove::<bool>(press));
    }
    let divider_motion = root
        && input.focused
        && context.data(|data| data.get_temp::<bool>(press).unwrap_or_default())
        && context.input_for(ViewportId::ROOT, |previous| {
            previous.pointer.primary_down()
                && previous.pointer.press_origin().is_some_and(|origin| {
                    input
                        .events
                        .iter()
                        .take_while(|event| {
                            !matches!(
                                event,
                                Event::PointerButton {
                                    button: PointerButton::Primary,
                                    pressed: false,
                                    ..
                                } | Event::PointerGone
                            )
                        })
                        .any(|event| {
                            matches!(event,
                        Event::PointerMoved(position) if (position.x - origin.x).abs() >= 1.0)
                        })
                })
        });
    if !divider_motion {
        return;
    }
    // Let egui classify the movement before it records the release or updates
    // its click history. Limit the adjustment to input from the held divider.
    let original = context.options_mut(|options| {
        let click_distance = &mut options.input_options.max_click_dist;
        let original = *click_distance;
        *click_distance = original.min(0.5);
        original
    });
    context.data_mut(|data| data.insert_temp(Id::unique(CLICK_DISTANCE), original));
}

const MIN_ARCHIVE_WIDTH: f32 = 280.0;

/// Style the renderer-owned macOS pane scrollbars. Content keeps the
/// original colors and control sizes.
pub(super) fn macos_pane_scroll_style(ui: &mut Ui, always_visible: bool) -> Arc<egui::Style> {
    let rows = ui.style().clone();
    let style = ui.style_mut();
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 6.0,
        floating_width: 6.0,
        floating_allocated_width: if always_visible { 11.0 } else { 0.0 },
        handle_min_length: 26.0,
        bar_inner_margin: 2.0,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.0,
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

/// Keep the original scroll and input viewport while drawing the preceding
/// virtual rows underneath the native titlebar as they scroll off the list.
pub(super) fn show_files_rows(
    scroll: egui::ScrollArea,
    ui: &mut Ui,
    row_height: f32,
    count: usize,
    native_titlebar: bool,
    draw: impl FnOnce(&mut Ui, std::ops::Range<usize>, egui::Rect, Option<std::ops::Range<f32>>),
) {
    use crate::appearance::ContrastScroll as _;

    let scroll = scroll.auto_shrink([false, false]);
    if !native_titlebar {
        scroll.show_rows_contrasted(ui, row_height, count, |ui, range| {
            draw(ui, range, ui.clip_rect(), None);
        });
        return;
    }
    let titlebar_top = ui.ctx().content_rect().top() + 6.0;
    scroll.show_viewport(ui, |ui, viewport| {
        let input_clip = ui.clip_rect();
        let content = ui.max_rect();
        ui.set_height(row_height * count as f32);
        let edge = (viewport.top() > 0.5 / ui.pixels_per_point())
            .then_some(titlebar_top.min(input_clip.top())..input_clip.top() + 12.0);
        let render_top = edge.as_ref().map_or(input_clip.top(), |edge| edge.start);
        let first = ((render_top - content.top()) / row_height).floor() as usize;
        let end = ((viewport.bottom() / row_height).ceil() as usize + 1).min(count);
        let first = first.min(end);
        let bounds = egui::Rect::from_x_y_ranges(
            content.x_range(),
            (content.top() + first as f32 * row_height)..=(content.top() + end as f32 * row_height),
        );
        ui.scope_builder(UiBuilder::new().max_rect(bounds), |ui| {
            let mut rendering = input_clip;
            rendering.min.y = render_top;
            ui.set_clip_rect(rendering);
            ui.skip_ahead_auto_ids(first);
            draw(ui, first..end, input_clip, edge);
        });
    });
}

pub(super) fn next_paint_shape(ui: &Ui) -> egui::layers::ShapeIdx {
    ui.ctx()
        .graphics_mut(|layers| layers.entry(ui.layer_id()).next_idx())
}

/// Keep the stationary Files heading above the decorative rows that pass beneath it.
pub(super) fn raise_files_heading(
    ui: &Ui,
    start: egui::layers::ShapeIdx,
    end: egui::layers::ShapeIdx,
) {
    use egui::{Shape, layers::ShapeIdx};

    ui.ctx().graphics_mut(|layers| {
        let list = layers.entry(ui.layer_id());
        for index in start.0..end.0 {
            let mut item = None;
            list.mutate_shape(ShapeIdx(index), |shape| {
                item = Some((
                    shape.clip_rect,
                    std::mem::replace(&mut shape.shape, Shape::Noop),
                ));
            });
            if let Some((clip, shape)) = item {
                list.add(clip, shape);
            }
        }
    });
}

/// Lower opacity on the scrolled row's ink and icons, leaving the AppKit
/// material visible at the edge. Start after the row's layout and hit target.
pub(super) fn fade_scroll_edge(ui: &Ui, start: egui::layers::ShapeIdx, edge: std::ops::Range<f32>) {
    use egui::{Color32, Shape, epaint::shape_transform::adjust_colors, layers::ShapeIdx};

    let scale = ui.pixels_per_point();
    let snapped = |y: f32| (y * scale).round() / scale;
    let length = edge.end - edge.start;
    ui.ctx().graphics_mut(|layers| {
        let list = layers.entry(ui.layer_id());
        for index in start.0..list.next_idx().0 {
            let mut item = None;
            list.mutate_shape(ShapeIdx(index), |shape| {
                item = Some((
                    shape.clip_rect,
                    std::mem::replace(&mut shape.shape, Shape::Noop),
                ));
            });
            let Some((clip, shape)) = item else { continue };
            let visible = clip.intersect(shape.visual_bounding_rect());
            if !visible.is_positive() {
                continue;
            }
            // Snap adjacent scissors to display pixels. Keep text as text
            // so its glyph coordinates use the final atlas size for this frame.
            const STEPS: usize = 16;
            let mut top = snapped(edge.start);
            for step in 1..=STEPS {
                let bottom = snapped(edge.start + length * step as f32 / STEPS as f32);
                let band = egui::Rect::from_x_y_ranges(clip.x_range(), top..=bottom);
                if band.is_positive() && band.intersects(visible) {
                    let mut faded = shape.clone();
                    let t = (step as f32 - 0.5) / STEPS as f32;
                    let opacity = if length > 24.0 { t * t } else { t };
                    if let Shape::Text(text) = &mut faded {
                        text.opacity_factor *= opacity;
                    } else {
                        adjust_colors(&mut faded, move |color| {
                            if *color != Color32::PLACEHOLDER {
                                *color = color.gamma_multiply(opacity);
                            }
                        });
                    }
                    list.add(clip.intersect(band), faded);
                }
                top = bottom;
            }
            if visible.bottom() > top {
                let mut clip = clip;
                clip.min.y = clip.top().max(top);
                list.add(clip, shape);
            }
        }
    });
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

/// Where a native capture leaves the inspector width its next frame takes.
#[cfg(feature = "native-capture")]
pub(super) fn capture_width_id() -> egui::Id {
    egui::Id::unique("arcforge capture inspector width")
}

#[derive(Clone, Copy)]
pub(super) struct PaneLimits {
    initial: f32,
    minimum: f32,
    maximum: f32,
    resting_max: f32,
}

impl PaneLimits {
    #[cfg(target_os = "macos")]
    pub(super) fn is_default(self, width: f32, ui: &Ui) -> bool {
        width == 0.0 || (width - self.width(0.0)).abs() <= 0.5 / ui.ctx().pixels_per_point()
    }

    pub(super) fn width(self, remembered: f32) -> f32 {
        let width = if remembered > 0.0 {
            remembered
        } else {
            self.initial
        };
        width.clamp(self.minimum, self.resting_max)
    }
}

/// Reserve the document first. Files can use space the inspector doesn't
/// need, up to half the window. Compute both stops from full pane widths,
/// so a toggle or a reversal mid-slide never moves the opposite divider.
pub(super) fn pane_limits(ui: &Ui, files_width: f32, inspector_width: f32) -> [PaneLimits; 2] {
    let workspace = ui.available_width();
    let archive = MIN_ARCHIVE_WIDTH.min(workspace * (2.0 / 3.0));
    let budget = (workspace - archive).min(workspace * 0.80);
    // Keep the inspector's existing maximum and the 3:5 split when both
    // preferred widths cannot fit. Only lend Files the unused part.
    let inspector_max = budget * (5.0 / 8.0);
    // Initial Windows widths include the physical divider. Only adjust
    // the initial split, never a user's saved width or drag position.
    let rule = if cfg!(windows) {
        hairline_width(ui.ctx().pixels_per_point())
    } else {
        0.
    };
    let mut inspector = PaneLimits {
        initial: if cfg!(windows) {
            0.30 * workspace - rule
        } else {
            0.33 * workspace
        },
        minimum: 280.0_f32.min(inspector_max),
        maximum: inspector_max,
        resting_max: inspector_max,
    };
    let files_max = (budget - inspector.width(inspector_width)).min(workspace * 0.5);
    // A window resize can squeeze Files below its saved width. Shrinking
    // the inspector must then give the space back to the document, so that
    // reversing the same drag still works. Keep the resting edge in place
    // until the window changes size or Files itself is resized.
    let id = ui.scope_id().with("constrained files width");
    let resting_max = ui.data_mut(|data| {
        let previous = data.get_temp::<(f32, f32, f32)>(id);
        let limit = match previous {
            Some((window, preferred, stop)) if window == workspace && preferred == files_width => {
                stop.min(files_max)
            }
            _ => files_max,
        };
        if files_width > limit {
            data.insert_temp(id, (workspace, files_width, limit));
        } else if previous.is_some() {
            data.remove::<(f32, f32, f32)>(id);
        }
        limit
    });
    let files = PaneLimits {
        initial: 0.18 * workspace - rule,
        minimum: 160.0_f32.min(files_max),
        maximum: files_max,
        resting_max,
    };
    inspector.maximum = inspector_max
        .min(budget - files.width(files_width))
        .max(inspector.minimum);
    inspector.resting_max = inspector.maximum;
    [files, inspector]
}

impl SidePane {
    fn name(self) -> &'static str {
        match self {
            Self::Favorites => "favorites",
            Self::Inspector => "inspector",
        }
    }

    /// What VoiceOver calls the divider of this pane.
    #[cfg(target_os = "macos")]
    fn divider(self) -> &'static str {
        match self {
            Self::Favorites => "Files divider",
            Self::Inspector => "Inspector divider",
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

    pub(super) fn reveal_immediately(self, ui: &Ui) {
        pane_progress(ui, self.motion_id(ui), true, 0.0);
    }

    pub(super) fn fraction(self, ui: &Ui, expanded: bool) -> f32 {
        let context = ui.ctx();
        let id = self.motion_id(ui);
        let duration = context.global_style().animation_time;
        let drag_id = self.collapsed_drag_id(ui);
        if expanded && let Some(handle) = ui.data(|data| data.get_temp::<egui::Id>(drag_id)) {
            // An explicit show command supersedes an unfinished collapse drag.
            Self::stop_collapsed_drag(ui, drag_id, handle);
            if context.drag_stopped_id() == Some(handle) {
                let frame = context.cumulative_frame_nr();
                ui.data_mut(|data| data.insert_temp(drag_id.with("show command frame"), frame));
            }
        }
        let progress = pane_progress(ui, id, expanded, duration);
        // Ease the position in both directions. Using the same curve when
        // reversing keeps the visible fraction continuous.
        progress * progress * (3.0 - 2.0 * progress)
    }

    fn collapsed_drag_id(self, ui: &Ui) -> egui::Id {
        ui.scope_id().with((self.name(), "collapsed drag"))
    }

    fn collapse_threshold(minimum: f32) -> f32 {
        if cfg!(target_os = "macos") {
            minimum * 0.5
        } else {
            minimum
        }
    }

    pub(super) fn holds_collapsed_drag(self, ui: &Ui) -> bool {
        ui.data(|data| data.get_temp::<egui::Id>(self.collapsed_drag_id(ui)))
            .is_some_and(|handle| ui.ctx().is_being_dragged(handle))
    }

    fn stop_collapsed_drag(ui: &Ui, drag_id: egui::Id, handle: egui::Id) {
        ui.data_mut(|data| data.remove::<egui::Id>(drag_id));
        if ui.ctx().is_being_dragged(handle) {
            ui.ctx().stop_dragging();
        }
    }

    fn width_when_dragging_back(self, ui: &Ui, limits: PaneLimits) -> Option<f32> {
        let drag_id = self.collapsed_drag_id(ui);
        let handle = ui.data(|data| data.get_temp::<egui::Id>(drag_id))?;
        let (focused, held, released, pointer) = ui.input(|input| {
            (
                input.focused,
                input.pointer.primary_down(),
                input.pointer.button_released(egui::PointerButton::Primary),
                input.pointer.interact_pos(),
            )
        });
        if !focused {
            // Mouse-up may go to the newly active window.
            Self::stop_collapsed_drag(ui, drag_id, handle);
            return None;
        }
        let dragging = held && ui.ctx().is_being_dragged(handle);
        let releasing = released && ui.ctx().drag_stopped_id() == Some(handle);
        if dragging {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let resumed = pointer
            .filter(|_| dragging || releasing)
            .and_then(|pointer| {
                let outer = ui.available_rect_before_wrap();
                let distance = match self {
                    Self::Favorites => pointer.x - outer.left(),
                    Self::Inspector => outer.right() - pointer.x,
                };
                let PaneLimits {
                    minimum, maximum, ..
                } = limits;
                (distance >= Self::collapse_threshold(minimum))
                    .then(|| distance.clamp(minimum, maximum))
            });
        if resumed.is_some() || !dragging {
            ui.data_mut(|data| data.remove::<egui::Id>(drag_id));
        }
        resumed
    }

    fn remember_width(ui: &Ui, panel_id: egui::Id, mut outer_rect: egui::Rect, width: f32) {
        outer_rect.set_width(width);
        ui.data_mut(|data| data.insert_persisted(panel_id, PanelState { outer_rect }));
    }

    pub(super) fn show(
        self,
        ui: &mut Ui,
        limits: PaneLimits,
        remembered: f32,
        fraction: f32,
        frame: Frame,
        draw: impl FnOnce(&mut Ui),
    ) -> (f32, Option<bool>) {
        let name = self.name();
        let panel_id = ui.scope_id().with(name);
        let resize_handle = panel_id.with("__resize");
        // egui reports a canceled drag as a release in this frame. If the
        // command opens instantly, that release must not resize the divider.
        let command_stopped_drag = ui.ctx().drag_stopped_id() == Some(resize_handle)
            && ui.data(|data| {
                data.get_temp::<u64>(self.collapsed_drag_id(ui).with("show command frame"))
            }) == Some(ui.ctx().cumulative_frame_nr());
        let resumed = if fraction == 0.0 {
            self.width_when_dragging_back(ui, limits)
        } else {
            None
        };
        let restore_width = remembered;
        let (remembered, fraction) = if let Some(width) = resumed {
            // The held divider id survives the hidden frame. Seed its panel
            // size so the rendered edge follows this pointer frame too.
            Self::remember_width(ui, panel_id, ui.available_rect_before_wrap(), width);
            pane_progress(ui, self.motion_id(ui), true, 0.0);
            (width, 1.0)
        } else {
            (remembered, fraction)
        };
        // AppKit can restore or resize the window after the first frame.
        // Keep the cached panel in step even when hidden, since resizing
        // the other divider stores both widths. Reset Settings also puts
        // us back in automatic mode without changing the window frame.
        #[cfg(target_os = "macos")]
        {
            let id = panel_id.with("preferred width");
            let width = limits.width(remembered);
            let changed = ui.data_mut(|data| {
                let previous = data.get_temp::<f32>(id);
                data.insert_temp(id, width);
                previous.is_some_and(|old| old != width)
            });
            if remembered == 0.0
                && changed
                && !ui.ctx().is_being_dragged(resize_handle)
                && !self.holds_collapsed_drag(ui)
            {
                Self::remember_width(ui, panel_id, ui.available_rect_before_wrap(), width);
            }
        }
        if fraction == 0.0 {
            ui.skip_ahead_auto_ids(1);
            // Settings persist both sizes together, even if a pane has
            // never been shown since launch.
            let width = if remembered > 0.0 {
                remembered
            } else {
                limits.width(remembered)
            };
            return (width, None);
        }

        let scope = ui.scope_id().with((name, "contents"));
        let PaneLimits {
            minimum, maximum, ..
        } = limits;
        // A native capture sets the inspector's width as a drag to it would.
        #[cfg(feature = "native-capture")]
        if matches!(self, Self::Inspector)
            && fraction == 1.0
            && let Some(width) = ui.data_mut(|data| data.remove_temp::<f32>(capture_width_id()))
        {
            Self::remember_width(
                ui,
                panel_id,
                ui.available_rect_before_wrap(),
                width.clamp(minimum, maximum),
            );
        }
        let preferred = if resumed.is_some() {
            restore_width
        } else if fraction == 1.0 {
            PanelState::load(ui.ctx(), panel_id).map_or(remembered, |state| state.size().x)
        } else {
            remembered
        };
        let full_width = limits.width(remembered).min(ui.available_width());
        // Seed the resting edge without restricting the range available
        // to the pointer or an accessibility resize action.
        let rest = limits.resting_max;
        let seed_edge = fraction == 1.0 && rest < maximum && remembered > rest;
        if seed_edge {
            Self::remember_width(ui, panel_id, ui.available_rect_before_wrap(), rest);
        }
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
                .resizable(maximum > 0.0 && !command_stopped_drag)
        } else {
            // Reserve only the visible portion. The transient panel has its
            // own ID so it cannot overwrite the user's full-width resize state.
            self.panel((name, "sliding"))
                .exact_size(visible_width)
                .resizable(false)
        };
        let panel = panel.show_separator_line(false).frame(frame);
        let mut expanded = true;
        let content_style = cfg!(target_os = "macos").then(|| {
            let original = ui.style().clone();
            let widgets = &mut ui.visuals_mut().widgets;
            // Keep the drawn hairline and the standard resize cursor. egui
            // also paints a high-contrast rule when its handle is active.
            widgets.hovered.fg_stroke = egui::Stroke::NONE;
            widgets.active.fg_stroke = egui::Stroke::NONE;
            original
        });
        let contents = |ui: &mut Ui| {
            if let Some(style) = &content_style {
                ui.set_style(style.clone());
            }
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
        let primary_divider_drag = ui.input(|input| {
            let pointer = &input.pointer;
            let primary = egui::PointerButton::Primary;
            (pointer.primary_down() || pointer.button_released(primary))
                && !pointer.button_double_clicked(primary)
        });
        // Use the handle that egui hit-tested, including the pane's actual
        // clipping and widgets in other layers. This is egui 0.37's
        // resize_widget_id for the persistent panel ID.
        #[cfg(target_os = "macos")]
        if fraction == 1.0
            && ui.input(|input| input.focused && input.pointer.primary_pressed())
            && ui
                .ctx()
                .read_response(panel_id.with("__resize"))
                .is_some_and(|response| response.enabled() && response.is_pointer_button_down_on())
        {
            ui.data_mut(|data| data.insert_temp(egui::Id::unique(DIVIDER_PRESS), true));
        }
        let response = if fraction < 1.0 {
            panel.show(ui, contents)
        } else if cfg!(target_os = "macos") && primary_divider_drag {
            // AppKit holds the sidebar at its minimum width until the pointer
            // crosses the midpoint between that width and the window edge.
            // Use egui's alternate panel only to set the pointer threshold.
            // Each call starts expanded, so the alternate panel is never laid out.
            Panel::show_switched(
                ui,
                &mut expanded,
                self.panel((name, "drag threshold"))
                    .exact_size(Self::collapse_threshold(minimum)),
                panel,
                |ui, _| contents(ui),
            )
        } else {
            panel
                .show_collapsible(ui, &mut expanded, contents)
                .expect("the pane starts the resize frame expanded")
        };
        if let Some(style) = content_style {
            ui.set_style(style);
        }
        // egui calls both dividers “Resize panel”.
        #[cfg(target_os = "macos")]
        {
            let divider = panel_id.with("__resize");
            if ui.ctx().has_accesskit_node(divider) {
                ui.ctx()
                    .accesskit_node_builder(divider, |node| node.set_label(self.divider()));
            }
        }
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
            return (remembered, None);
        }
        let width = response.response.rect.width();
        let at_temporary_cap =
            preferred > rest && (width - rest).abs() <= 1.0 / ui.ctx().pixels_per_point();
        let remembered = if !expanded || at_temporary_cap {
            preferred
        } else {
            width
        };
        let resumed_while_held =
            resumed.is_some() && ui.input(|input| input.pointer.primary_down());
        let seeded_while_held = seed_edge && ui.ctx().is_being_dragged(resize_handle);
        if !expanded || at_temporary_cap || resumed_while_held || seeded_while_held {
            // egui keeps the starting width until mouse-up. A temporary seed
            // for reopening while held must preserve it too, in case the
            // pointer collapses the pane again before releasing.
            Self::remember_width(ui, panel_id, rect, preferred);
        }
        let visible = if !expanded {
            if primary_divider_drag {
                if ui.ctx().is_being_dragged(resize_handle) {
                    let drag_id = self.collapsed_drag_id(ui);
                    ui.data_mut(|data| data.insert_temp(drag_id, resize_handle));
                }
                // A pointer-driven collapse can reverse on the next motion.
                // Menu and toolbar actions still follow system animation preferences.
                pane_progress(ui, self.motion_id(ui), false, 0.0);
            }
            ui.ctx().request_repaint();
            Some(false)
        } else {
            resumed.map(|_| true)
        };
        (remembered, visible)
    }
}

#[cfg(test)]
mod tests {
    use super::hairline_width;

    #[test]
    fn files_scrolled_under_the_titlebar_keeps_its_normal_input_clip() {
        let context = egui::Context::default();
        let render = |offset| {
            let mut observed = None;
            let mut output = context.run_ui(Default::default(), |ui| {
                let head = super::next_paint_shape(ui);
                ui.painter().text(
                    egui::pos2(16.0, 60.0),
                    egui::Align2::LEFT_TOP,
                    "Files",
                    egui::FontId::proportional(11.0),
                    egui::Color32::BLACK,
                );
                let tail = super::next_paint_shape(ui);
                ui.add_space(88.0);
                super::show_files_rows(
                    egui::ScrollArea::vertical().vertical_scroll_offset(offset),
                    ui,
                    24.0,
                    70,
                    true,
                    |ui, range, input_clip, edge| {
                        ui.painter().text(
                            ui.max_rect().left_top(),
                            egui::Align2::LEFT_TOP,
                            "Document.zip",
                            egui::FontId::proportional(13.0),
                            egui::Color32::BLACK,
                        );
                        observed =
                            Some((ui.clip_rect(), ui.max_rect().top(), range, input_clip, edge));
                    },
                );
                super::raise_files_heading(ui, head, tail);
            });
            output.textures_delta.clear();
            let captions: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) => Some(text.galley.text()),
                    _ => None,
                })
                .collect();
            assert_eq!(captions, ["Document.zip", "Files"]);
            observed.unwrap()
        };
        let (paint, first_y, range, input, edge) = render(0.0);
        assert_eq!(paint, input);
        assert_eq!(range.start, 0);
        assert!(first_y >= input.top());
        assert!(edge.is_none());
        let (paint, first_y, range, scrolled_input, edge) = render(173.0);
        assert_eq!(input, scrolled_input);
        assert!(range.start < 173 / 24);
        assert!(first_y < scrolled_input.top());
        let edge = edge.unwrap();
        assert_eq!(paint.top(), edge.start);
        assert!(paint.top() < 12.0 && edge.end > scrolled_input.top());
    }

    #[test]
    fn the_files_edge_fades_the_partial_row_without_covering_the_background() {
        let context = egui::Context::default();
        let mut output = context.run_ui(Default::default(), |ui| {
            let start = super::next_paint_shape(ui);
            let row = egui::Rect::from_min_max(egui::pos2(8.0, 4.0), egui::pos2(96.0, 40.0));
            ui.painter().rect_filled(row, 0, egui::Color32::BLACK);
            ui.painter().text(
                row.left_top(),
                egui::Align2::LEFT_TOP,
                "Document.zip",
                egui::FontId::proportional(13.0),
                egui::Color32::WHITE,
            );
            super::fade_scroll_edge(ui, start, 8.0..24.0);
        });
        output.textures_delta.clear();
        let samples: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.rect.width() == 88.0 => {
                    Some((shape.clip_rect.top(), rect.fill.a()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(samples.first().map(|(top, _)| *top), Some(8.0));
        assert!(samples[0].1 < 16);
        assert!(samples.windows(2).all(|pair| pair[0].1 < pair[1].1));
        assert_eq!(samples.last(), Some(&(24.0, 255)));
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Text(text)
                if text.galley.text() == "Document.zip" && text.opacity_factor < 1.0
        )));
    }

    #[test]
    fn files_scroller_keeps_the_narrow_trackless_style() {
        for always_visible in [false, true] {
            let context = egui::Context::default();
            let mut output = context.run_ui(Default::default(), |ui| {
                let original = ui.style().clone();
                let rows = super::macos_pane_scroll_style(ui, always_visible);
                assert!(std::sync::Arc::ptr_eq(&rows, &original));
                let scroll = ui.spacing().scroll;
                assert_eq!(scroll.floating_width, 6.0);
                assert_eq!(scroll.bar_width, 6.0);
                assert_eq!(scroll.dormant_background_opacity, 0.0);
                assert_eq!(scroll.active_background_opacity, 0.0);
                assert_eq!(scroll.interact_background_opacity, 0.0);
                assert!(scroll.interact_handle_opacity > scroll.active_handle_opacity);
                assert_eq!(scroll.dormant_handle_opacity > 0.0, always_visible);
                assert_eq!(
                    scroll.allocated_width(),
                    if always_visible { 11.0 } else { 0.0 }
                );
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn files_scroller_stays_narrow_under_the_pointer_and_during_drag() {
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
                    super::macos_pane_scroll_style(ui, true);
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
        assert_eq!(find(&hovered, 0.62).expect("hovered thumb").width(), 6.0);
        assert!(find(&hovered, 0.28).is_none());
        let press = egui::Event::PointerButton {
            pos: thumb.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        };
        render(vec![press]);
        let moved = render(vec![egui::Event::PointerMoved(
            thumb.center() + egui::vec2(0.0, 60.0),
        )]);
        let after_drag = find(&moved, 0.62).expect("dragged thumb");
        assert_eq!(after_drag.width(), 6.0);
        assert!(after_drag.top() > thumb.top(), "Dragging must still scroll");
        assert!(find(&moved, 0.28).is_none());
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
