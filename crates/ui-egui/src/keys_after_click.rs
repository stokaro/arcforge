//! Keys and menu commands that come in one frame with the click before them.
//!
//! The workspace handles them before it draws the rows, and a row takes its
//! click while it is drawn. When a slow frame brought both, Delete removed
//! the row that was selected before the click, and Return did nothing
//! without one. Such a key or command waits for the next frame.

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
            clicked |= ends_click(event);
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

/// Holds the commands of a native menu bar until the click that came in the
/// same frame has been handled. On a Mac, Command-X and Command-C are items of
/// the Edit menu and never reach [`KeysAfterClick`] (#1215).
pub struct CommandsAfterClick<T> {
    next: Vec<T>,
}

impl<T> Default for CommandsAfterClick<T> {
    fn default() -> Self {
        Self { next: Vec::new() }
    }
}

impl<T> CommandsAfterClick<T> {
    /// The commands to run now, before the workspace of this window is drawn.
    /// `new` came since the last frame. If this frame has a click, the first
    /// command that `acts_on_rows`, and all after it, wait for the next one.
    pub fn take(
        &mut self,
        mut new: Vec<T>,
        acts_on_rows: impl FnMut(&T) -> bool,
        context: &egui::Context,
    ) -> Vec<T> {
        // What waited is for the click of the last frame, not of this one.
        let mut now = std::mem::take(&mut self.next);
        if context.input(|input| input.events.iter().any(ends_click))
            && let Some(first) = new.iter().position(acts_on_rows)
        {
            self.next = new.split_off(first);
            context.request_repaint();
        }
        now.append(&mut new);
        now
    }

    /// Whether a command waits for the next frame.
    pub fn is_empty(&self) -> bool {
        self.next.is_empty()
    }

    /// Drop the commands that wait: the window is closing.
    pub fn forget(&mut self) {
        self.next.clear();
    }

    /// The commands that wait, oldest first.
    pub fn waiting(&self) -> &[T] {
        &self.next
    }
}

fn ends_click(event: &Event) -> bool {
    matches!(event, Event::PointerButton { pressed: false, .. })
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
