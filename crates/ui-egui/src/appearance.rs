//! Light or dark appearance: the system's, or the one the user chose.
//!
//! An explicit choice also sets the native window's appearance, so the
//! title bar, the AppKit toolbar, sheets and menus match the content. The
//! choice is saved in the settings file (see `preferences`).

use std::ops::Range;
use std::sync::Arc;

use arcforge_core::settings::Appearance;
use egui::scroll_area::ScrollAreaOutput;
use egui::{Color32, Context, Id, RichText, ScrollArea, Stroke, Style, Theme, Ui, Visuals};

use super::ArchiveWorkspace;
use super::preferences::Change;

/// A desktop contrast theme uses foreground and background colors in pairs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemContrast {
    pub window: Color32,
    pub window_text: Color32,
    pub control: Color32,
    pub control_text: Color32,
    pub selection: Color32,
    pub selected_text: Color32,
    pub disabled_text: Color32,
    pub hyperlink: Color32,
    pub caption_text: Color32,
    pub inactive_caption_text: Color32,
}

#[derive(Clone)]
struct ContrastState {
    original: [Visuals; 2],
}

fn contrast_id() -> Id {
    Id::unique("desktop-contrast-theme")
}

pub(super) fn system_contrast(context: &Context) -> Option<SystemContrast> {
    context.data(|data| data.get_temp::<SystemContrast>(contrast_id().with("colors")))
}

pub(super) fn strong_color(ui: &Ui) -> Color32 {
    system_contrast(ui.ctx()).map_or_else(
        || ui.visuals().strong_text_color(),
        |colors| colors.window_text,
    )
}

pub(super) fn strong(ui: &Ui, value: impl Into<RichText>) -> RichText {
    window_text(ui, value.into().strong())
}

pub(super) fn window_text(ui: &Ui, value: impl Into<RichText>) -> RichText {
    let text = value.into();
    if let Some(colors) = system_contrast(ui.ctx()) {
        text.color(colors.window_text)
    } else {
        text
    }
}

pub(super) fn editor_color(ui: &Ui) -> Option<Color32> {
    system_contrast(ui.ctx()).map(|colors| colors.window_text)
}

/// Draw the border that shows the keyboard focus in an editor. egui's own one
/// has the color of selected text, which is white on a white field (#740).
pub(super) fn editor_outline(ui: &Ui, response: &egui::Response) {
    if system_contrast(ui.ctx()).is_some() {
        contrast_outline(ui, response);
    } else if response.enabled() && response.has_focus() {
        let focused = &ui.visuals().widgets.active;
        ui.painter().rect_stroke(
            response.rect.expand(focused.expansion),
            focused.corner_radius,
            Stroke::new(2.0, super::selection_color()),
            egui::StrokeKind::Inside,
        );
    }
}

/// Scroll to the control that the keyboard went to. Call it inside a scroll
/// area, after its contents.
pub(super) fn reveal_focus(ui: &Ui) {
    let focused = ui.memory(|memory| memory.focused());
    let key = ui.unique_id().with("revealed-focus");
    let changed = ui.data_mut(|data| {
        let last = data.get_temp::<Option<egui::Id>>(key);
        data.insert_temp(key, focused);
        last.is_some_and(|last| last != focused)
    });
    if changed
        && let Some(control) = focused.and_then(|id| ui.ctx().read_response(id))
        && control.layer_id == ui.layer_id()
        && ui.min_rect().contains_rect(control.rect)
        && !ui.clip_rect().contains_rect(control.rect)
    {
        ui.scroll_to_rect(control.rect.expand(ui.spacing().item_spacing.y), None);
    }
}

/// The border of an editor in a Windows contrast theme.
pub(super) fn contrast_outline(ui: &Ui, response: &egui::Response) {
    if let Some(colors) = system_contrast(ui.ctx())
        && response.enabled()
        && (response.has_focus() || response.hovered())
    {
        let width = if response.has_focus() { 2.0 } else { 1.0 };
        ui.painter().rect_stroke(
            response.rect,
            ui.visuals().widgets.inactive.corner_radius,
            Stroke::new(width, colors.window_text),
            egui::StrokeKind::Inside,
        );
    }
}

/// Give the scrollbar a visible thumb on the window background. The
/// scrollbar paints after its children, so widget colors can stay paired
/// with their own backgrounds inside the scrolling content.
pub(super) trait ContrastScroll {
    fn show_contrasted<R>(
        self,
        ui: &mut Ui,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> ScrollAreaOutput<R>;

    fn show_rows_contrasted<R>(
        self,
        ui: &mut Ui,
        height: f32,
        count: usize,
        contents: impl FnOnce(&mut Ui, Range<usize>) -> R,
    ) -> ScrollAreaOutput<R>;
}

impl ContrastScroll for ScrollArea {
    fn show_contrasted<R>(
        self,
        ui: &mut Ui,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> ScrollAreaOutput<R> {
        let output = scroll_colors(ui, |ui, style| {
            self.show(ui, |ui| {
                if let Some(style) = style {
                    ui.set_style(style);
                }
                contents(ui)
            })
        });
        name_scroll_bars(ui.ctx(), output.id);
        output
    }

    fn show_rows_contrasted<R>(
        self,
        ui: &mut Ui,
        height: f32,
        count: usize,
        contents: impl FnOnce(&mut Ui, Range<usize>) -> R,
    ) -> ScrollAreaOutput<R> {
        let output = scroll_colors(ui, |ui, style| {
            self.show_rows(ui, height, count, |ui, range| {
                if let Some(style) = style {
                    ui.set_style(style);
                }
                contents(ui, range)
            })
        });
        name_scroll_bars(ui.ctx(), output.id);
        output
    }
}

/// egui reports each scroll bar it shows without a name, which UI
/// Automation flags in the Hex view (#688). Name the bars of a scroll area
/// as Windows and GTK name their own.
pub(super) fn name_scroll_bars(context: &Context, scroll_area: Id) {
    use egui::accesskit::Orientation;

    // egui keys each bar by its axis index.
    for (axis, name, orientation) in [
        (0_usize, "Horizontal scroll bar", Orientation::Horizontal),
        (1, "Vertical scroll bar", Orientation::Vertical),
    ] {
        let bar = scroll_area.with(axis);
        if context.has_accesskit_node(bar) {
            context.accesskit_node_builder(bar, |node| {
                node.set_label(name);
                node.set_orientation(orientation);
            });
        }
    }
}

fn scroll_colors<R>(ui: &mut Ui, show: impl FnOnce(&mut Ui, Option<Arc<Style>>) -> R) -> R {
    let Some(colors) = system_contrast(ui.ctx()) else {
        return show(ui, None);
    };
    let style = Arc::clone(ui.style());
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.foreground_color = false;
    scroll.dormant_handle_opacity = 1.0;
    scroll.active_handle_opacity = 1.0;
    scroll.interact_handle_opacity = 1.0;
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.bg_fill = colors.window_text;
    widgets.hovered.bg_fill = colors.selection;
    widgets.active.bg_fill = colors.selection;
    let result = show(ui, Some(Arc::clone(&style)));
    ui.set_style(style);
    result
}

/// Install the OS palette across the workspace and its secondary viewports.
/// Keep both ordinary styles so a change of appearance during contrast mode
/// takes effect when the OS turns the contrast theme off.
pub(super) fn synchronize_contrast(ui: &mut Ui, current: Option<SystemContrast>) {
    let context = ui.ctx().clone();
    if system_contrast(&context) == current {
        return;
    }
    let key = contrast_id();
    let previous = context.data(|data| data.get_temp::<ContrastState>(key));
    let themes = [Theme::Light, Theme::Dark];
    if let Some(colors) = current {
        let original = previous.map_or_else(
            || themes.map(|theme| context.style_of(theme).visuals.clone()),
            |state| state.original,
        );
        for (theme, ordinary) in themes.into_iter().zip(&original) {
            context.set_visuals_of(theme, contrast_visuals(ordinary.clone(), colors));
        }
        context.data_mut(|data| {
            data.insert_temp(key, ContrastState { original });
            data.insert_temp(key.with("colors"), colors);
        });
    } else if let Some(previous) = previous {
        for (theme, ordinary) in themes.into_iter().zip(previous.original) {
            context.set_visuals_of(theme, ordinary);
        }
        context.data_mut(|data| {
            data.remove::<ContrastState>(key);
            data.remove::<SystemContrast>(key.with("colors"));
        });
    }
    // The top-level Ui was constructed from the previous style this frame.
    *ui.visuals_mut() = context.global_style().visuals.clone();
    context.request_repaint();
}

fn contrast_visuals(mut visuals: Visuals, colors: SystemContrast) -> Visuals {
    visuals.dark_mode = colors.window.intensity() < colors.window_text.intensity();
    visuals.override_text_color = None;
    visuals.weak_text_color = Some(colors.window_text);
    visuals.hyperlink_color = colors.hyperlink;
    visuals.faint_bg_color = colors.window;
    visuals.extreme_bg_color = colors.window;
    visuals.text_edit_bg_color = Some(colors.window);
    visuals.code.bg_color = colors.window;
    visuals.warn_fg_color = colors.window_text;
    visuals.error_fg_color = colors.window_text;
    visuals.window_fill = colors.window;
    visuals.panel_fill = colors.window;
    visuals.window_stroke = Stroke::new(1.0, colors.window_text);
    visuals.window_shadow = egui::epaint::Shadow::NONE;
    visuals.popup_shadow = egui::epaint::Shadow::NONE;
    visuals.collapsing_header_frame = true;
    visuals.text_cursor.stroke.color = colors.window_text;
    visuals.ime_composition.active_underline_stroke.color = colors.window_text;
    visuals.ime_composition.inactive_underline_stroke.color = colors.window_text;
    visuals.selection.bg_fill = colors.selection;
    visuals.selection.stroke = Stroke::new(1.0, colors.selected_text);

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = colors.window;
    widgets.noninteractive.weak_bg_fill = colors.window;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, colors.window_text);
    widgets.noninteractive.fg_stroke.color = colors.window_text;
    widgets.inactive.bg_fill = colors.control;
    widgets.inactive.weak_bg_fill = colors.control;
    widgets.inactive.bg_stroke = Stroke::new(1.0, colors.control_text);
    widgets.inactive.fg_stroke.color = colors.control_text;
    for widget in [&mut widgets.hovered, &mut widgets.active, &mut widgets.open] {
        widget.bg_fill = colors.selection;
        widget.weak_bg_fill = colors.selection;
        widget.bg_stroke = Stroke::new(1.0, colors.selected_text);
        widget.fg_stroke.color = colors.selected_text;
    }
    visuals
}

/// The label of each choice in the platform's own words.
pub(super) fn label(appearance: Appearance) -> &'static str {
    match appearance {
        // Windows Terminal and Edge say "Use system setting"; GNOME apps
        // say "Follow System Style"; Xcode says "System".
        Appearance::System if cfg!(windows) => "Use system setting",
        Appearance::System if cfg!(target_os = "macos") => "System",
        Appearance::System => "Follow System Style",
        Appearance::Light => "Light",
        Appearance::Dark => "Dark",
    }
}

/// Ask egui for `appearance`. egui then sends the native window the
/// matching `ViewportCommand::SetTheme` (its `sync_window_theme` option):
/// winit sets `NSWindow.appearance` on macOS and the dark title bar on
/// Windows, and for System clears both so they follow the OS again.
pub(super) fn apply(context: &egui::Context, appearance: Appearance) {
    context.set_theme(match appearance {
        Appearance::System => egui::ThemePreference::System,
        Appearance::Light => egui::ThemePreference::Light,
        Appearance::Dark => egui::ThemePreference::Dark,
    });
}

impl ArchiveWorkspace {
    /// Honor Increase Contrast for list focus and the Unpacker link without changing the theme.
    pub fn set_increased_contrast(&mut self, increased: bool) {
        self.increased_contrast = increased;
    }

    /// Apply a desktop contrast theme without changing the saved appearance.
    pub fn set_system_contrast(&mut self, contrast: Option<SystemContrast>) {
        self.system_contrast = contrast;
    }

    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    /// The View > Appearance choice: apply it now and save it.
    pub fn set_appearance(&mut self, appearance: Appearance, context: &egui::Context) {
        if appearance == self.appearance {
            return;
        }
        self.appearance = appearance;
        apply(context, appearance);
        self.save_setting(Change::Appearance(appearance), context);
    }

    /// Show `appearance` without saving it, for a capture scene.
    #[cfg(feature = "native-capture")]
    pub fn show_appearance(&mut self, appearance: Appearance, context: &egui::Context) {
        self.appearance = appearance;
        apply(context, appearance);
    }
}
