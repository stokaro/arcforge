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
    /// The user logs off or shuts down, and Windows does not wait.
    ending: Cell<bool>,
}

/// Close the window when Windows ends the session or an installer's
/// Restart Manager asks ArcForge to close. Dropping it removes the hook.
pub struct SessionEnd {
    owner: HWND,
    state: Box<State>,
}

impl SessionEnd {
    pub fn attach(owner: OwnerWindow) -> Option<Self> {
        let session = Self::subclass(owner as HWND)?;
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
        Some(session)
    }

    /// Install the subclass alone, without registering for a restart.
    fn subclass(owner: HWND) -> Option<Self> {
        let state = Box::new(State {
            live: Cell::new(true),
            unsaved: Cell::new(false),
            blocking: Cell::new(false),
            ending: Cell::new(false),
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
        Some(Self { owner, state })
    }

    /// Whether closing the window now would ask about unsaved changes. A
    /// logoff or shutdown then waits for the user. Call it on the window's
    /// thread, as the frame does.
    pub fn set_unsaved_changes(&self, unsaved: bool) {
        self.state.unsaved.set(unsaved);
    }

    /// Whether the session ends now. An installer that asks ArcForge to close
    /// is not the end: the user is there and can answer.
    pub fn is_ending(&self) -> bool {
        self.state.ending.get()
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
            let installer = (lparam as u32) & ENDSESSION_CLOSEAPP != 0;
            state.ending.set(wparam != 0 && !installer);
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Shutdown::ShutdownBlockReasonQuery;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, ENDSESSION_LOGOFF, MSG, PM_REMOVE, PeekMessageW,
        SendMessageW,
    };

    /// A hidden top-level window of this test's thread.
    struct Window(HWND);

    impl Window {
        fn new() -> Self {
            let class: Vec<u16> = "STATIC".encode_utf16().chain(Some(0)).collect();
            // SAFETY: A system class and a NUL-terminated name; no parent,
            // menu or creation data.
            let window = unsafe {
                CreateWindowExW(
                    0,
                    class.as_ptr(),
                    std::ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                )
            };
            assert!(!window.is_null(), "CreateWindowExW failed");
            Self(window)
        }

        fn send(&self, message: u32, wparam: WPARAM, lparam: u32) -> LRESULT {
            // SAFETY: A live window of this thread.
            unsafe { SendMessageW(self.0, message, wparam, lparam as LPARAM) }
        }

        /// Remove the WM_CLOSE messages posted to the window; count them.
        fn take_closes(&self) -> usize {
            let mut closes = 0;
            // SAFETY: MSG is plain data; PeekMessageW fills it.
            let mut message: MSG = unsafe { std::mem::zeroed() };
            // SAFETY: A live window of this thread and a writable MSG.
            while unsafe { PeekMessageW(&mut message, self.0, WM_CLOSE, WM_CLOSE, PM_REMOVE) } != 0
            {
                closes += 1;
            }
            closes
        }

        /// The reason the window gives Windows for holding up a logoff.
        fn block_reason(&self) -> Option<String> {
            let mut buffer = [0_u16; 256];
            let mut length = buffer.len() as u32;
            // SAFETY: The buffer holds `length` UTF-16 units.
            let found =
                unsafe { ShutdownBlockReasonQuery(self.0, buffer.as_mut_ptr(), &mut length) } != 0;
            let end = buffer.iter().position(|&unit| unit == 0)?;
            found.then(|| String::from_utf16_lossy(&buffer[..end]))
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: The window belongs to this thread.
            unsafe { DestroyWindow(self.0) };
        }
    }

    #[test]
    fn a_logoff_waits_only_while_there_are_unsaved_changes() {
        let window = Window::new();
        let session = SessionEnd::subclass(window.0).expect("subclass the window");

        // Nothing to save: Windows may log off, and nothing closes yet.
        assert_eq!(window.send(WM_QUERYENDSESSION, 0, ENDSESSION_LOGOFF), 1);
        assert_eq!(window.take_closes(), 0);
        assert_eq!(window.block_reason(), None);

        // Unsaved changes: the answer is no, with a reason Windows shows,
        // and the window starts its ordinary close, which asks about them.
        session.set_unsaved_changes(true);
        assert_eq!(window.send(WM_QUERYENDSESSION, 0, ENDSESSION_LOGOFF), 0);
        assert_eq!(window.take_closes(), 1);
        assert_eq!(
            window.block_reason().as_deref(),
            Some("ArcForge has unsaved changes.")
        );
        // The user canceled the logoff: the reason goes, nothing closes.
        assert_eq!(window.send(WM_ENDSESSION, 0, ENDSESSION_LOGOFF), 0);
        assert_eq!(window.block_reason(), None);
        assert_eq!(window.take_closes(), 0);

        // Restart Manager is never held up, also with unsaved changes;
        // the window closes once it ends the application's session.
        assert_eq!(window.send(WM_QUERYENDSESSION, 0, ENDSESSION_CLOSEAPP), 1);
        assert_eq!(window.block_reason(), None);
        assert_eq!(window.take_closes(), 0);
        assert_eq!(window.send(WM_ENDSESSION, 1, ENDSESSION_CLOSEAPP), 0);
        assert_eq!(window.take_closes(), 1);
        drop(session);
    }
}
