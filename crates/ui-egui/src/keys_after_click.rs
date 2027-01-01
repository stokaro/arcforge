//! Keys that come in one frame with the click before them.
//!
//! The workspace handles its keys before it draws the rows, and a row takes
//! its click while it is drawn. When a slow frame brought both, Delete
//! removed the row that was selected before the click, and Return did
//! nothing without one. Such a key waits for the next frame.

use egui::{Event, ViewportIdMap};

/// Holds what was typed after a click until the click has been handled.
#[derive(Default)]
pub(super) struct KeysAfterClick {
    /// Input for the next frame of each window.
    next: ViewportIdMap<Vec<Event>>,
}

impl egui::Plugin for KeysAfterClick {
    fn debug_name(&self) -> &'static str {
        "ArcForge keys after a click"
    }

    fn input_hook(&mut self, context: &egui::Context, input: &mut egui::RawInput) {
        self.next
            .retain(|viewport, _| input.viewports.contains_key(viewport));
        if let Some(mut waiting) = self.next.remove(&input.viewport_id) {
            waiting.append(&mut input.events);
            input.events = waiting;
        }
        let mut clicked = false;
        let key = input.events.iter().position(|event| {
            clicked |= matches!(event, Event::PointerButton { pressed: false, .. });
            clicked && is_typed(event)
        });
        if let Some(key) = key {
            // All that follows stays behind the key, in its order.
            let rest = input.events.split_off(key);
            self.next.insert(input.viewport_id, rest);
            context.request_repaint_of(input.viewport_id);
        }
    }
}

fn is_typed(event: &Event) -> bool {
    matches!(
        event,
        Event::Key { pressed: true, .. }
            | Event::Text(_)
            | Event::Ime(_)
            | Event::Cut
            | Event::Copy
            | Event::Paste(_)
            | Event::PasteImage(_)
    )
}
