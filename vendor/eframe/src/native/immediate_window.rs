//! The native window of an immediate viewport while its UI runs.

use std::cell::RefCell;
use std::sync::Arc;

use egui::ViewportId;
use raw_window_handle::{HasWindowHandle as _, WindowHandle};
use winit::window::Window;

thread_local! {
    static IMMEDIATE_WINDOW: RefCell<Option<(ViewportId, Arc<Window>)>> = const { RefCell::new(None) };
}

/// Borrow the native window during its immediate viewport's UI callback.
/// The published handle belongs to `id`, including during nested viewports.
pub fn with_immediate_window_handle<R>(
    id: ViewportId,
    use_handle: impl FnOnce(WindowHandle<'_>) -> R,
) -> Option<R> {
    let window = IMMEDIATE_WINDOW.with(|window| {
        let borrowed = window.borrow();
        let (current, window) = borrowed.as_ref()?;
        (*current == id).then(|| Arc::clone(window))
    })?;
    window.window_handle().ok().map(use_handle)
}

pub(super) struct ImmediateWindowScope(Option<(ViewportId, Arc<Window>)>);

impl ImmediateWindowScope {
    pub(super) fn enter(id: ViewportId, window: Option<Arc<Window>>) -> Self {
        Self(IMMEDIATE_WINDOW.replace(window.map(|window| (id, window))))
    }
}

impl Drop for ImmediateWindowScope {
    fn drop(&mut self) {
        IMMEDIATE_WINDOW.replace(self.0.take());
    }
}

/// Borrow the native window itself, for a caller that needs its display too.
pub fn with_immediate_window<R>(id: ViewportId, use_window: impl FnOnce(&Window) -> R) -> Option<R> {
    let window = IMMEDIATE_WINDOW.with(|window| {
        let borrowed = window.borrow();
        let (current, window) = borrowed.as_ref()?;
        (*current == id).then(|| Arc::clone(window))
    })?;
    Some(use_window(&window))
}
