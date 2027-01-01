//! Places in the workspace's Tab order for the AppKit controls over it.
//!
//! The controls are not egui widgets, and AppKit's key view loop does not lead
//! from them into the workspace (#718). The workspace therefore keeps a place
//! for each control, where it is drawn. Tab enters a control from its place and
//! leaves it to the stop before or after that place.

use egui::{Context, FocusDirection, Id, Rect, Sense, Ui};

use super::{ArchiveWorkspace, pane_focus};

/// An AppKit control that the native host places over the workspace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeControl {
    FilesSearch,
    FilesRefresh,
    ArchivePath,
    InspectorTabs,
    InspectorPreview,
    OpenArchive,
    NewArchive,
    /// The button that opens the toolbar's overflow menu. It is not over the
    /// workspace, and its place is before the archive list only while the
    /// keyboard came from it.
    ToolbarOverflow,
    #[cfg(target_os = "macos")]
    InspectorHexCopy,
    #[cfg(target_os = "macos")]
    InspectorMetadata,
    #[cfg(target_os = "macos")]
    InspectorEncoding,
}

impl NativeControl {
    fn id(self) -> Id {
        Id::unique(("native control", self as u8))
    }

    /// Whether Tab reaches this control only with "Keyboard navigation" in
    /// System Settings. A text field is always a stop. The two startup buttons
    /// are too: without an archive, Tab has nowhere else to go.
    fn needs_keyboard_navigation(self) -> bool {
        #[cfg(target_os = "macos")]
        if matches!(
            self,
            Self::InspectorHexCopy | Self::InspectorMetadata | Self::InspectorEncoding
        ) {
            return true;
        }
        matches!(
            self,
            Self::FilesRefresh
                | Self::ArchivePath
                | Self::InspectorTabs
                | Self::InspectorPreview
                | Self::ToolbarOverflow
        )
    }
}

#[derive(Default)]
pub(super) struct NativeStops {
    keyboard_navigation: bool,
    /// The control that Tab or Shift-Tab left, until its place is drawn.
    leaving: Option<(NativeControl, bool)>,
    /// The control that takes the keyboard after this frame.
    entering: Option<NativeControl>,
    /// Whether the last Tab went backward.
    backward: bool,
    /// The controls that did not take the keyboard since the last Tab.
    refused: Vec<NativeControl>,
    /// Tab went from the toolbar's overflow button to the archive list, and the
    /// keyboard is still there. Shift-Tab goes back to the button (#781).
    came_from_overflow: bool,
}

impl NativeStops {
    /// The keyboard goes to the archive list from another place.
    pub(super) fn forget_overflow(&mut self) {
        self.came_from_overflow = false;
    }
}

impl ArchiveWorkspace {
    /// Whether "Keyboard navigation" is on in System Settings.
    pub fn set_native_keyboard_navigation(&mut self, enabled: bool) {
        self.native_stops.keyboard_navigation = enabled;
    }

    /// Tab (`forward`) or Shift-Tab left an AppKit control. The host has
    /// already given the keyboard back to the workspace.
    pub fn leave_native_control(
        &mut self,
        control: NativeControl,
        forward: bool,
        context: &Context,
    ) {
        self.native_stops.backward = !forward;
        self.native_stops.refused.clear();
        if control == NativeControl::ToolbarOverflow && forward {
            self.leave_search(context);
            self.native_stops.came_from_overflow = true;
        } else {
            self.go_on_from(control, context);
        }
    }

    fn go_on_from(&mut self, control: NativeControl, context: &Context) {
        self.files_search_focus_pending = false;
        self.native_stops.leaving = Some((control, !self.native_stops.backward));
        context.request_repaint();
    }

    /// The control Tab has reached. The host gives it the keyboard; when it
    /// cannot, Tab goes on to the next stop. It asks each control only once,
    /// because all of them refuse while the window does not have the keyboard.
    pub fn enter_native_control(
        &mut self,
        context: &Context,
        focus: impl FnOnce(NativeControl) -> bool,
    ) {
        if let Some(control) = self.native_stops.entering.take()
            && !self.native_stops.refused.contains(&control)
            && !focus(control)
        {
            self.native_stops.refused.push(control);
            self.go_on_from(control, context);
        }
    }

    /// Keep the place of a visible AppKit control in the Tab order.
    pub(super) fn native_stop(&mut self, ui: &Ui, control: NativeControl, bounds: Rect) {
        if self.reaches_native_stop(ui, control, bounds) {
            self.native_stops.entering = Some(control);
        }
    }

    /// Keep a clipped control in the Tab order. AppKit can take the keyboard
    /// only after the scroll area has placed the entire button on screen.
    #[cfg(target_os = "macos")]
    pub(super) fn scrolling_native_stop(
        &mut self,
        ui: &Ui,
        control: NativeControl,
        bounds: Rect,
    ) -> bool {
        let clip = ui.clip_rect();
        let visible = clip.contains_rect(bounds);
        if self.reaches_native_stop(ui, control, bounds) {
            if visible {
                self.native_stops.entering = Some(control);
            } else if clip.left() <= bounds.left()
                && bounds.right() <= clip.right()
                && clip.height() >= bounds.height()
            {
                ui.scroll_to_rect_animation(
                    bounds,
                    Some(egui::Align::Center),
                    egui::style::ScrollAnimation::none(),
                );
                ui.memory_mut(|memory| memory.request_focus(control.id()));
                ui.ctx().request_repaint();
            } else {
                self.go_on_from(control, ui.ctx());
            }
        }
        visible
    }

    /// The place of the toolbar's overflow button, just before the archive
    /// list. A lasting place would close the way to the stops before the list,
    /// because Shift-Tab goes from the toolbar to the list again.
    pub(super) fn toolbar_overflow_stop(&mut self, ui: &Ui) {
        let control = NativeControl::ToolbarOverflow;
        if !self.native_stops.came_from_overflow
            && self.native_stops.leaving != Some((control, false))
        {
            return;
        }
        let bounds = Rect::from_min_size(ui.max_rect().min, egui::Vec2::ZERO);
        if self.reaches_native_stop(ui, control, bounds) {
            self.native_stops.came_from_overflow = false;
            self.native_stops.entering = Some(control);
        }
    }

    /// Keep the place of a control, and return whether Tab has just reached it.
    pub(super) fn reaches_native_stop(
        &mut self,
        ui: &Ui,
        control: NativeControl,
        bounds: Rect,
    ) -> bool {
        let id = control.id();
        // Shift-Tab reaches its stop one frame after the key, so keep its
        // direction from the key itself.
        let tab = ui.input(|input| {
            input.events.iter().rev().find_map(|event| match event {
                egui::Event::Key {
                    key: egui::Key::Tab,
                    pressed: true,
                    modifiers,
                    ..
                } => Some(modifiers.shift),
                _ => None,
            })
        });
        if let Some(backward) = tab {
            self.native_stops.backward = backward;
            self.native_stops.refused.clear();
        }
        let leaving = self
            .native_stops
            .leaving
            .take_if(|(from, _)| *from == control)
            .map(|(_, forward)| forward);
        if leaving.is_none()
            && control.needs_keyboard_navigation()
            && !self.native_stops.keyboard_navigation
        {
            return false;
        }
        if let Some(forward) = leaving {
            // egui moves on from this place while it registers the widget.
            ui.memory_mut(|memory| {
                memory.request_focus(id);
                memory.move_focus(if forward {
                    FocusDirection::Next
                } else {
                    FocusDirection::Previous
                });
            });
        }
        let place = ui.interact(bounds, id, Sense::focusable_noninteractive());
        // The AppKit control has an accessibility element of its own (#711).
        ui.ctx()
            .accesskit_node_builder(id, |node| node.set_hidden());
        if leaving.is_some() || !place.has_focus() {
            return false;
        }
        place.surrender_focus();
        true
    }

    /// The control the keyboard left is no longer on screen: continue from the
    /// archive list.
    pub(super) fn finish_native_stops(&mut self, context: &Context) {
        if self.native_stops.leaving.take().is_some() {
            self.pane_focus_requested = Some(pane_focus::Pane::Archive);
        }
        if self.archive_focus_holder(context).is_none() {
            self.native_stops.came_from_overflow = false;
        }
    }
}
