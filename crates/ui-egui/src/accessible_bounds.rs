//! The bounds that screen readers get for the controls of a window.
//!
//! A reader that follows the pointer or a finger asks for the element at a
//! point. AccessKit answers it without clipping and lets the element that was
//! added last win. egui reports the whole of a widget, also the part that its
//! scroll area hides. A row wider than its list was then found over the pane
//! beside it, and a row scrolled half out of view over the column headings
//! (#738).

use egui::{Id, Rect, Ui, WidgetRect, accesskit, pos2};

/// Reports only the part of each widget that shows, as the pointer finds it.
pub(super) struct VisibleBounds;

impl egui::Plugin for VisibleBounds {
    fn debug_name(&self) -> &'static str {
        "Visible accessibility bounds"
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let clipped: Vec<(Id, Rect)> = ui.ctx().viewport(|viewport| {
            let pass = &viewport.this_pass;
            let Some(state) = &pass.accesskit_state else {
                return Vec::new();
            };
            let widgets = pass.widgets.layers().flat_map(|(_, widgets)| widgets);
            widgets
                .filter(|widget| widget.interact_rect != widget.rect)
                .filter(|widget| state.nodes.contains_key(&widget.id))
                .map(|widget| (widget.id, visible_part(widget)))
                .collect()
        });
        for (id, part) in clipped {
            set(ui, id, part);
        }
    }
}

/// Sets the bounds of an element that is in the tree.
pub(super) fn set(ui: &Ui, id: Id, area: Rect) {
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_bounds(accesskit::Rect {
            x0: area.min.x.into(),
            y0: area.min.y.into(),
            x1: area.max.x.into(),
            y1: area.max.y.into(),
        });
    });
}

/// The part inside the clip rectangle. A widget that is scrolled out of view
/// keeps a line of one point at the edge behind which it lies: VoiceOver
/// passes over an element with an empty frame (#717), and a reader has to
/// reach the widget to scroll it into view.
fn visible_part(widget: &WidgetRect) -> Rect {
    let (whole, part) = (widget.rect, widget.interact_rect);
    let axis = |start: f32, end: f32, whole_end: f32| {
        if end - start >= 1.0 {
            (start, end)
        } else if end >= whole_end {
            // It lies before the visible area, which starts at `start`.
            (start, start + 1.0)
        } else {
            (end - 1.0, end)
        }
    };
    let (left, right) = axis(part.min.x, part.max.x, whole.max.x);
    let (top, bottom) = axis(part.min.y, part.max.y, whole.max.y);
    Rect::from_min_max(pos2(left, top), pos2(right, bottom))
}

/// Give the window of `context` its title as its accessible name. macOS and
/// Windows take it from the title bar; on Linux the frame has no name unless
/// the application gives one (#766).
pub(super) fn name_window(context: &egui::Context, title: &str) {
    if context.os() == egui::os::OperatingSystem::Nix {
        context.accesskit_node_builder(egui::accesskit_root_id(), |node| node.set_label(title));
    }
}
