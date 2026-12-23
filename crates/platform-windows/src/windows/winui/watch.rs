//! What the ArcForge window must do while a surface is open over it.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    KillTimer, SC_KEYMENU, SetTimer, WM_DESTROY, WM_SYSCOMMAND, WM_TIMER,
};

/// The first subclass ID and timer ID. Each watch has its own: a dialog can
/// open before the menu that led to it has ended. The other subclasses of the
/// window have their own procedures.
const FIRST_ID: usize = 0x7a31;

/// Handles the messages of the ArcForge window before ArcForge does.
pub(super) trait Watcher {
    /// Returns true to keep the message from ArcForge.
    fn message(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool;
    /// Every [`PERIOD`] milliseconds.
    fn tick(&self);
    /// The window goes away. End the surface before this returns, while its
    /// own windows still exist.
    fn end(self: Rc<Self>);
}

const PERIOD: u32 = 50;

thread_local! {
    static OPEN: RefCell<Vec<Weak<dyn Watcher>>> = const { RefCell::new(Vec::new()) };
    static NEXT_ID: Cell<usize> = const { Cell::new(FIRST_ID) };
}

/// End every open surface.
pub(super) fn end_all() {
    let open = OPEN.with(|open| std::mem::take(&mut *open.borrow_mut()));
    for watcher in open.iter().filter_map(Weak::upgrade) {
        watcher.end();
    }
}

pub(super) struct Watch {
    owner: HWND,
    id: usize,
    /// The address that the subclass holds.
    watcher: *mut Rc<dyn Watcher>,
}

impl Watch {
    /// Watch `owner`, a window of this thread.
    pub(super) fn start(owner: HWND, watcher: Rc<dyn Watcher>) -> Option<Self> {
        OPEN.with(|open| {
            let mut open = open.borrow_mut();
            open.retain(|watcher| watcher.strong_count() > 0);
            open.push(Rc::downgrade(&watcher));
        });
        let id = NEXT_ID.replace(NEXT_ID.get() + 1);
        let watcher = Box::into_raw(Box::new(watcher));
        // SAFETY: `watcher` stays allocated until `drop` has removed the
        // subclass, on this same thread.
        if unsafe { SetWindowSubclass(owner, Some(on_message), id, watcher as usize) } == 0 {
            // SAFETY: Windows has not kept the pointer.
            drop(unsafe { Box::from_raw(watcher) });
            return None;
        }
        // SAFETY: A timer of this window, stopped in `drop`.
        unsafe { SetTimer(owner, id, PERIOD, None) };
        Some(Self { owner, id, watcher })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: Both calls fail harmlessly for a destroyed window. No call
        // of the subclass is inside `watcher`: it holds its own reference.
        unsafe {
            KillTimer(self.owner, self.id);
            RemoveWindowSubclass(self.owner, Some(on_message), self.id);
            drop(Box::from_raw(self.watcher));
        }
    }
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    watcher: usize,
) -> LRESULT {
    // SAFETY: `Watch` keeps the box while the subclass is installed. The
    // clone keeps the watcher if a handler ends the watch.
    let watcher = unsafe { Rc::clone(&*(watcher as *const Rc<dyn Watcher>)) };
    if message == WM_TIMER && wparam == id {
        watcher.tick();
        return 0;
    }
    // The key that opened the surface, such as Shift+F10, goes up in the
    // surface. Its window passes that on as the command that opens the window
    // menu, and Windows then waits for a choice there.
    if message == WM_SYSCOMMAND && wparam as u32 & 0xfff0 == SC_KEYMENU {
        return 0;
    }
    if message == WM_DESTROY {
        watcher.end();
    } else if watcher.message(message, wparam, lparam) {
        return 0;
    }
    // SAFETY: The arguments that Windows passed.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}
