//! Keep a window on the monitor whose scale it just took.
//!
//! When a window is dragged onto a monitor with another scale, Windows sends
//! `WM_DPICHANGED` with a suggested rectangle on that monitor. Winit sizes
//! the window itself and places it relative to the monitor the window is on
//! when the message arrives. During a drag that is still the monitor the
//! window came from, so most of the window can land back there; Windows then
//! changes the scale back, and again while the drag goes on. After winit has
//! handled the message, this thread hook moves the window to the suggested
//! place. Winit's size is kept.

use std::cell::Cell;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CWPRETSTRUCT, CallNextHookEx, GetClassNameW, GetWindowRect, HHOOK, IsZoomed, SWP_NOACTIVATE,
    SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, SetWindowsHookExW, WH_CALLWNDPROCRET, WM_DPICHANGED,
};

/// The window class of winit's windows.
const WINIT_CLASS: &str = "Window Class";

thread_local! {
    static HOOK: Cell<HHOOK> = const { Cell::new(null_mut()) };
}

/// Install the hook for the calling UI thread, once. Returns whether it is
/// installed.
pub fn keep_windows_on_their_new_monitor() -> bool {
    HOOK.with(|hook| {
        if hook.get().is_null() {
            // SAFETY: A thread-local hook needs no module handle. The
            // procedure is a static function of this module, and the hook
            // lives as long as the thread.
            let handle = unsafe {
                SetWindowsHookExW(
                    WH_CALLWNDPROCRET,
                    Some(after_message),
                    null_mut(),
                    GetCurrentThreadId(),
                )
            };
            hook.set(handle);
        }
        !hook.get().is_null()
    })
}

/// The place for a window after a change of scale: the suggested corner,
/// or nothing when the window is already there.
pub(crate) fn suggested_corner(current: RECT, suggested: RECT) -> Option<(i32, i32)> {
    ((current.left, current.top) != (suggested.left, suggested.top))
        .then_some((suggested.left, suggested.top))
}

fn is_winit_window(window: HWND) -> bool {
    let mut name = [0_u16; 32];
    // SAFETY: Win32 writes at most `name.len()` units into the local buffer.
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    usize::try_from(length)
        .ok()
        .and_then(|length| name.get(..length))
        .is_some_and(|name| String::from_utf16_lossy(name) == WINIT_CLASS)
}

unsafe extern "system" fn after_message(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        // SAFETY: For a non-negative code, lParam points to the message's
        // CWPRETSTRUCT for the duration of this call.
        let message = unsafe { &*(lparam as *const CWPRETSTRUCT) };
        if message.message == WM_DPICHANGED && message.lParam != 0 && is_winit_window(message.hwnd)
        {
            // SAFETY: WM_DPICHANGED's lParam points to the suggested RECT,
            // which stays valid until the sent message returns, after this hook.
            let suggested = unsafe { *(message.lParam as *const RECT) };
            let mut current = RECT::default();
            unsafe { GetWindowRect(message.hwnd, &raw mut current) };
            super::title_bar::dpi_trace(format_args!(
                "hook {:?} to {} dpi now {} current {},{} {}x{} suggested {},{} {}x{}",
                message.hwnd,
                message.wParam as u16,
                unsafe { GetDpiForWindow(message.hwnd) },
                current.left,
                current.top,
                current.right - current.left,
                current.bottom - current.top,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top
            ));
            // SAFETY: The window belongs to this thread and has just handled
            // the message. The flags keep its size, stacking and activation.
            // A later change of scale handled inside this one has already
            // placed the window, so a stale suggestion is ignored.
            unsafe {
                if IsZoomed(message.hwnd) == 0
                    && GetDpiForWindow(message.hwnd) == u32::from(message.wParam as u16)
                    && GetWindowRect(message.hwnd, &raw mut current) != 0
                    && let Some((left, top)) = suggested_corner(current, suggested)
                {
                    SetWindowPos(
                        message.hwnd,
                        null_mut(),
                        left,
                        top,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    );
                }
            }
        }
    }
    // SAFETY: Pass the original arguments on to the next hook.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_window_moves_to_the_suggested_corner_only_when_it_is_elsewhere() {
        // Winit put the window with its center on the 100% monitor, which
        // ends at x = 1920; Windows suggested a place on the 150% monitor.
        let winit = rect(1334, 40, 2507, 898);
        let suggested = rect(1700, 40, 2873, 898);
        assert_eq!(suggested_corner(winit, suggested), Some((1700, 40)));
        assert_eq!(suggested_corner(suggested, suggested), None);
    }
}
