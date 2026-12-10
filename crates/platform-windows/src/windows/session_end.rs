//! Closing for an installer (#59). Windows Installer replaces files in use
//! through Restart Manager, which asks a window to close with
//! WM_QUERYENDSESSION and WM_ENDSESSION. winit leaves both to
//! DefWindowProc, so the window stays open and the update waits for a
//! restart of Windows. This subclass turns the end of the session into the
//! window's ordinary close, which asks about unsaved changes, and registers
//! the application so that Restart Manager starts it again afterwards. At a
//! logoff or shutdown with unsaved changes it asks Windows to wait
//! (`ShutdownBlockReasonCreate`), since Windows may end the process before
//! the user has answered.

use std::cell::Cell;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Recovery::{
    RESTART_NO_CRASH, RESTART_NO_HANG, RESTART_NO_REBOOT, RegisterApplicationRestart,
};
use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ENDSESSION_CLOSEAPP, PostMessageW, WM_CLOSE, WM_ENDSESSION, WM_NCDESTROY, WM_QUERYENDSESSION,
};

use crate::OwnerWindow;

/// The subclass ID; the menu bar and title bar use 0 and their own procs.
const SUBCLASS: usize = 0x5e55;

/// What the subclass reads on the window thread.
struct State {
    /// The subclass is installed.
    live: Cell<bool>,
    /// The document has changes that closing would ask about.
    unsaved: Cell<bool>,
    /// A shutdown block reason is registered.
    blocking: Cell<bool>,
}

/// Close the window when Windows ends the session or an installer's
/// Restart Manager asks ArcForge to close. Dropping it removes the hook.
pub struct SessionEnd {
    owner: HWND,
    state: Box<State>,
}

impl SessionEnd {
    pub fn attach(owner: OwnerWindow) -> Option<Self> {
        let owner = owner as HWND;
        let state = Box::new(State {
            live: Cell::new(true),
            unsaved: Cell::new(false),
            blocking: Cell::new(false),
        });
        // SAFETY: Installed on the owner's UI thread; the box stays at a
        // stable address until the subclass is removed.
        let attached = unsafe {
            SetWindowSubclass(
                owner,
                Some(on_owner_message),
                SUBCLASS,
                std::ptr::from_ref::<State>(&state) as usize,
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
        Some(Self { owner, state })
    }

    /// Whether closing the window now would ask about unsaved changes. A
    /// logoff or shutdown then waits for the user. Call it on the window's
    /// thread, as the frame does.
    pub fn set_unsaved_changes(&self, unsaved: bool) {
        self.state.unsaved.set(unsaved);
    }
}

impl Drop for SessionEnd {
    fn drop(&mut self) {
        if self.state.live.get() {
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
    // SAFETY: The box outlives the subclass; calls are serialized on the
    // window thread.
    let state = unsafe { &*(reference as *const State) };
    match message {
        // A logoff or shutdown with unsaved changes. Windows may end the
        // process soon after WM_ENDSESSION, before the user answers the
        // save question, so ArcForge asks Windows to wait: Windows lists
        // it with the reason, and the user can cancel and save. Restart
        // Manager (ENDSESSION_CLOSEAPP) is never blocked; it waits for the
        // close below and otherwise finishes the update after a restart.
        WM_QUERYENDSESSION if state.unsaved.get() && (lparam as u32) & ENDSESSION_CLOSEAPP == 0 => {
            let reason: Vec<u16> = "ArcForge has unsaved changes."
                .encode_utf16()
                .chain(Some(0))
                .collect();
            // SAFETY: A live top-level window on its own thread; Windows
            // copies the NUL-terminated reason.
            if unsafe { ShutdownBlockReasonCreate(window, reason.as_ptr()) } != 0 {
                state.blocking.set(true);
            }
            // SAFETY: Posting to this live window from its own thread.
            unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
            return 0;
        }
        WM_ENDSESSION => {
            if state.blocking.replace(false) {
                // SAFETY: Removes the reason this window registered.
                unsafe { ShutdownBlockReasonDestroy(window) };
            }
            // The session ends, or Restart Manager closes ArcForge: close
            // as the close box does. With unsaved changes ArcForge asks,
            // and the installer finishes the update when Windows restarts.
            if wparam != 0 {
                // SAFETY: Posting to this live window from its own thread.
                unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
            }
            return 0;
        }
        WM_NCDESTROY => {
            state.live.set(false);
            // SAFETY: This is the subclass currently handling the message.
            unsafe { RemoveWindowSubclass(window, Some(on_owner_message), SUBCLASS) };
        }
        _ => {}
    }
    // SAFETY: Forward everything else with the original arguments.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}
