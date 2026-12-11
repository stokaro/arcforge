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
}

impl NativeControl {
    fn id(self) -> Id {
        Id::unique(("native control", self as u8))
    }

    /// Whether Tab reaches this control only with "Keyboard navigation" in
    /// System Settings. A text field is always a stop. The two startup buttons
    /// are too: without an archive, Tab has nowhere else to go.
    fn needs_keyboard_navigation(self) -> bool {
        matches!(
            self,
            Self::FilesRefresh | Self::ArchivePath | Self::InspectorTabs | Self::InspectorPreview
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
        self.go_on_from(control, context);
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
    pub(super) fn finish_native_stops(&mut self) {
        if self.native_stops.leaving.take().is_some() {
            self.pane_focus_requested = Some(pane_focus::Pane::Archive);
        }
    }
}
