//! Keep a window on the monitor whose scale it just took.
//!
//! When a window is dragged onto a monitor with another scale, Windows sends
//! `WM_DPICHANGED` with a suggested rectangle on that monitor. Winit computes
//! its own rectangle instead and moves it onto the monitor the window is on
//! when the message arrives. During a drag that is the monitor the window is
//! leaving, so most of the resized window lands back on it, and Windows
//! changes the scale back inside winit's own `SetWindowPos`. A drag between a
//! 100% and a 150% monitor then changed the scale several times and could end
//! on the wrong monitor at the wrong size. The extended client of the title
//! band also grew by one caption height at every change, because winit adds a
//! standard caption to the frame.
//!
//! A subclass on each winit window of the UI thread replaces the rectangle of
//! that `SetWindowPos` with the suggested one, as the documentation of
//! `WM_DPICHANGED` asks. Winit still records the new scale and reports it to
//! the application. A thread hook attaches the subclass to winit windows that
//! are created later, such as the detached Preview.

use std::cell::Cell;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, GetWindowSubclass, RemoveWindowSubclass, SetWindowSubclass,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CWPRETSTRUCT, CallNextHookEx, GWL_STYLE, GetClassNameW, GetWindowLongW, GetWindowRect, HHOOK,
    IsZoomed, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    SetWindowsHookExW, WH_CALLWNDPROCRET, WINDOWPOS, WM_CREATE, WM_DPICHANGED, WM_NCDESTROY,
    WM_SHOWWINDOW, WM_WINDOWPOSCHANGED, WM_WINDOWPOSCHANGING, WS_CAPTION,
};

use crate::OwnerWindow;

/// The window class of winit's windows.
const WINIT_CLASS: &str = "Window Class";
/// Identifies this subclass among others on the same window.
const SUBCLASS: usize = 0x5343_414c;

thread_local! {
    static HOOK: Cell<HHOOK> = const { Cell::new(null_mut()) };
}

/// The suggested rectangle while the window handles a change of scale.
struct Placement {
    suggested: Cell<Option<RECT>>,
}

/// Place the given window, and winit windows that the calling UI thread
/// creates later, where Windows suggests after a change of scale. Returns
/// whether later windows are covered.
pub fn keep_windows_on_their_new_monitor(owner: OwnerWindow) -> bool {
    attach(owner as HWND);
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

/// The window rectangle that a `SetWindowPos` made during a change of scale
/// should use: the suggested position and size, where the call sets them.
pub(crate) fn steer(position: &mut WINDOWPOS, suggested: RECT) {
    if position.flags & SWP_NOMOVE == 0 {
        position.x = suggested.left;
        position.y = suggested.top;
    }
    if position.flags & SWP_NOSIZE == 0 {
        position.cx = suggested.right - suggested.left;
        position.cy = suggested.bottom - suggested.top;
    }
}

fn attach(window: HWND) {
    let mut existing = 0;
    // SAFETY: The window belongs to this thread. Comctl32 owns the
    // registration; the state box is released when the window is destroyed,
    // or here when the registration fails.
    unsafe {
        if window.is_null()
            || GetWindowSubclass(window, Some(window_message), SUBCLASS, &raw mut existing) != 0
        {
            return;
        }
        let state = Box::into_raw(Box::new(Placement {
            suggested: Cell::new(None),
        }));
        if SetWindowSubclass(window, Some(window_message), SUBCLASS, state as usize) == 0 {
            drop(Box::from_raw(state));
        } else {
            dpi_trace(format_args!("attached {}", rect_text(window)));
        }
    }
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

/// A maximized or full-screen window keeps the place winit gives it.
fn follows_suggestion(window: HWND) -> bool {
    // SAFETY: Read the state of a live window of this thread.
    unsafe {
        IsZoomed(window) == 0 && GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION
    }
}

unsafe extern "system" fn after_message(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        // SAFETY: For a non-negative code, lParam points to the message's
        // CWPRETSTRUCT for the duration of this call.
        let message = unsafe { &*(lparam as *const CWPRETSTRUCT) };
        if matches!(
            message.message,
            WM_CREATE | WM_SHOWWINDOW | WM_WINDOWPOSCHANGED
        ) && is_winit_window(message.hwnd)
        {
            attach(message.hwnd);
        }
    }
    // SAFETY: Pass the original arguments on to the next hook.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn window_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    reference: usize,
) -> LRESULT {
    // SAFETY: The registration owns the box until WM_NCDESTROY below.
    let state = unsafe { &*(reference as *const Placement) };
    match message {
        WM_DPICHANGED if lparam != 0 && follows_suggestion(window) => {
            // SAFETY: lParam points to the suggested RECT until the message returns.
            let suggested = unsafe { *(lparam as *const RECT) };
            let outer = state.suggested.replace(Some(suggested));
            dpi_trace(format_args!(
                "enter to {} suggested {},{} {}x{} window {}",
                wparam as u16,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                rect_text(window)
            ));
            // SAFETY: Forward the original arguments. Winit records the new
            // scale and calls SetWindowPos, which WM_WINDOWPOSCHANGING steers.
            let result = unsafe { DefSubclassProc(window, message, wparam, lparam) };
            state.suggested.set(outer);
            dpi_trace(format_args!(
                "after to {} window {}",
                wparam as u16,
                rect_text(window)
            ));
            let mut current = RECT::default();
            // SAFETY: The window is live on this thread. Place it only if
            // winit did not, and only for the scale it still has.
            unsafe {
                if GetDpiForWindow(window) == u32::from(wparam as u16)
                    && GetWindowRect(window, &raw mut current) != 0
                    && (current.left, current.top, current.right, current.bottom)
                        != (
                            suggested.left,
                            suggested.top,
                            suggested.right,
                            suggested.bottom,
                        )
                {
                    SetWindowPos(
                        window,
                        null_mut(),
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOACTIVATE | SWP_NOZORDER,
                    );
                }
            }
            return result;
        }
        WM_WINDOWPOSCHANGING if lparam != 0 => {
            if let Some(suggested) = state.suggested.get() {
                // SAFETY: lParam points to the WINDOWPOS of the pending
                // change, which the window may edit.
                let position = unsafe { &mut *(lparam as *mut WINDOWPOS) };
                let before = (
                    position.x,
                    position.y,
                    position.cx,
                    position.cy,
                    position.flags,
                );
                steer(position, suggested);
                dpi_trace(format_args!(
                    "steer {:?} {:?} -> {},{} {}x{}",
                    window, before, position.x, position.y, position.cx, position.cy
                ));
            }
        }
        WM_NCDESTROY => {
            // SAFETY: This is the callback handling the window's last
            // message; nothing refers to the state after the removal.
            unsafe {
                RemoveWindowSubclass(window, Some(window_message), SUBCLASS);
                drop(Box::from_raw(reference as *mut Placement));
            }
        }
        _ => {}
    }
    // SAFETY: Forward other messages using their original arguments.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, width: i32, height: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    fn position(flags: u32) -> WINDOWPOS {
        // The rectangle winit chose for a 150% monitor to the right of a
        // 100% one ending at x = 1920: most of it on the 100% monitor.
        WINDOWPOS {
            hwnd: null_mut(),
            hwndInsertAfter: null_mut(),
            x: 949,
            y: 27,
            cx: 1942,
            cy: 1256,
            flags,
        }
    }

    #[test]
    fn a_scale_change_takes_the_suggested_rectangle() {
        // Windows' suggestion: the same window at 150%, mostly on the new monitor.
        let suggested = rect(999, 27, 1944, 1212);
        let mut moved = position(SWP_NOZORDER | SWP_NOACTIVATE);
        steer(&mut moved, suggested);
        assert_eq!(
            (moved.x, moved.y, moved.cx, moved.cy),
            (999, 27, 1944, 1212)
        );
    }

    #[test]
    fn a_change_keeps_what_its_call_does_not_set() {
        let suggested = rect(999, 27, 1944, 1212);
        let mut sized = position(SWP_NOMOVE);
        steer(&mut sized, suggested);
        assert_eq!(
            (sized.x, sized.y, sized.cx, sized.cy),
            (949, 27, 1944, 1212)
        );
        let mut placed = position(SWP_NOSIZE);
        steer(&mut placed, suggested);
        assert_eq!(
            (placed.x, placed.y, placed.cx, placed.cy),
            (999, 27, 1942, 1256)
        );
    }
}

/// Probe-only trace of scale changes.
fn dpi_trace(line: std::fmt::Arguments<'_>) {
    use std::io::Write;
    if let Some(path) = std::env::var_os("ARCFORGE_DPI_TRACE")
        && let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or_default();
        let _ = writeln!(file, "{now} {line}");
    }
}

fn rect_text(window: HWND) -> String {
    let mut frame = RECT::default();
    unsafe { GetWindowRect(window, &raw mut frame) };
    format!(
        "{:?} at {},{} {}x{} dpi {}",
        window,
        frame.left,
        frame.top,
        frame.right - frame.left,
        frame.bottom - frame.top,
        unsafe { GetDpiForWindow(window) }
    )
}

pub(crate) fn trace_line(text: &str) {
    dpi_trace(format_args!("{text}"));
}
