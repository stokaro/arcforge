//! Closing for an installer (#59). Windows Installer replaces files in use
//! through Restart Manager, which asks a window to close with
//! WM_QUERYENDSESSION and WM_ENDSESSION. winit leaves both to
//! DefWindowProc, so the window stays open and the update waits for a
//! restart of Windows. This subclass turns the end of the session into the
//! window's ordinary close, which asks about unsaved changes, and registers
//! the application so that Restart Manager starts it again afterwards.

use std::cell::Cell;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Recovery::{
    RESTART_NO_CRASH, RESTART_NO_HANG, RESTART_NO_REBOOT, RegisterApplicationRestart,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, WM_CLOSE, WM_ENDSESSION, WM_NCDESTROY,
};

use crate::OwnerWindow;

/// The subclass ID; the menu bar and title bar use 0 and their own procs.
const SUBCLASS: usize = 0x5e55;

/// Close the window when Windows ends the session or an installer's
/// Restart Manager asks ArcForge to close. Dropping it removes the hook.
pub struct SessionEnd {
    owner: HWND,
    live: Box<Cell<bool>>,
}

impl SessionEnd {
    pub fn attach(owner: OwnerWindow) -> Option<Self> {
        let owner = owner as HWND;
        let live = Box::new(Cell::new(true));
        // SAFETY: Installed on the owner's UI thread; the box stays at a
        // stable address until the subclass is removed.
        let attached = unsafe {
            SetWindowSubclass(
                owner,
                Some(on_owner_message),
                SUBCLASS,
                std::ptr::from_ref::<Cell<bool>>(&live) as usize,
            )
        } != 0;
        if !attached {
            return None;
        }
        // "--" ends the options: the restarted ArcForge opens an empty
        // window. Only an update restarts it, never a crash or a reboot.
        let arguments: Vec<u16> = "--".encode_utf16().chain(Some(0)).collect();
        // SAFETY: The string is NUL-terminated and Windows copies it.
        unsafe {
            RegisterApplicationRestart(
                arguments.as_ptr(),
                RESTART_NO_CRASH | RESTART_NO_HANG | RESTART_NO_REBOOT,
            )
        };
        Some(Self { owner, live })
    }
}

impl Drop for SessionEnd {
    fn drop(&mut self) {
        if self.live.get() {
            // SAFETY: Remove the callback before releasing its data.
            unsafe { RemoveWindowSubclass(self.owner, Some(on_owner_message), SUBCLASS) };
        }
    }
}

unsafe extern "system" fn on_owner_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    reference: usize,
) -> LRESULT {
    match message {
        // The session ends, or Restart Manager closes ArcForge: close as
        // the close box does. With unsaved changes ArcForge asks, and the
        // installer finishes the update when Windows restarts.
        WM_ENDSESSION if wparam != 0 => {
            // SAFETY: Posting to this live window from its own thread.
            unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
            return 0;
        }
        WM_NCDESTROY => {
            // SAFETY: The box outlives the subclass; calls are serialized
            // on the window thread.
            unsafe { &*(reference as *const Cell<bool>) }.set(false);
            // SAFETY: This is the subclass currently handling the message.
            unsafe { RemoveWindowSubclass(window, Some(on_owner_message), SUBCLASS) };
        }
        _ => {}
    }
    // SAFETY: Forward everything else with the original arguments.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}
