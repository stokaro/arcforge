//! Measure the system window frame without taking over its nonclient area.

use std::mem::size_of;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GUI_INMOVESIZE, GUITHREADINFO, GetClientRect, GetGUIThreadInfo, GetWindowRect,
    GetWindowThreadProcessId, IsWindowVisible, SM_CXPADDEDBORDER, SM_CYSIZEFRAME,
};

use crate::OwnerWindow;

/// Several documents share a GUI thread. Defer fitting only the window
/// whose frame the user is moving or resizing.
pub fn system_frame_moving(owner: OwnerWindow) -> bool {
    let window = owner as HWND;
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the first call only queries a handle. The second fills a
    // local structure of the size declared above. Never query thread
    // zero, which would describe the foreground thread instead.
    unsafe {
        let thread = GetWindowThreadProcessId(window, null_mut());
        thread != 0 && GetGUIThreadInfo(thread, &raw mut info) != 0 && moving_frame(&info, window)
    }
}

/// A window and the room it has, in pixels. Rectangles are left, top, width
/// and height on the desktop.
#[derive(Clone, Copy, Debug)]
pub struct WindowSpace {
    /// The part of the window's monitor that the taskbar and other app bars
    /// leave free.
    pub work: [i32; 4],
    /// The window as the user sees it. The rectangle Windows gives a window
    /// also has resize borders that nobody sees. A window snapped to the
    /// edge of the display has them outside the display.
    pub visible: [i32; 4],
    /// The width and height of the client area.
    pub client: [i32; 2],
}

/// Where the window is now, with the frame it has now.
pub fn window_space(window: OwnerWindow) -> Option<WindowSpace> {
    let window = window as HWND;
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut outer = RECT::default();
    let mut client = RECT::default();
    // SAFETY: the calls accept any handle and fill local structures of the
    // declared sizes.
    let known = unsafe {
        let screen = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(screen, &raw mut monitor) != 0
            && GetWindowRect(window, &raw mut outer) != 0
            && GetClientRect(window, &raw mut client) != 0
    };
    let area = |rect: RECT| {
        let size = [rect.right - rect.left, rect.bottom - rect.top];
        (size[0] > 0 && size[1] > 0).then_some([rect.left, rect.top, size[0], size[1]])
    };
    known.then_some(())?;
    Some(WindowSpace {
        work: area(monitor.rcWork)?,
        visible: area(visible_frame(window, outer))?,
        client: [client.right, client.bottom],
    })
}

/// `outer` without the borders that only take the pointer. DWM knows the
/// frame once the window is on screen.
fn visible_frame(window: HWND, outer: RECT) -> RECT {
    let mut frame = RECT::default();
    // SAFETY: DWM writes one RECT into local storage.
    let drawn = unsafe {
        IsWindowVisible(window) != 0
            && DwmGetWindowAttribute(
                window,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&raw mut frame).cast(),
                size_of::<RECT>() as u32,
            ) >= 0
    };
    if drawn && frame.right > frame.left && frame.bottom > frame.top {
        return frame;
    }
    // One pixel of the resize border is the line around the window.
    let border = (resize_frame_height(window) - 1).max(0);
    RECT {
        left: outer.left + border,
        top: outer.top,
        right: outer.right - border,
        bottom: outer.bottom - border,
    }
}

fn moving_frame(info: &GUITHREADINFO, window: HWND) -> bool {
    info.flags & GUI_INMOVESIZE != 0 && info.hwndMoveSize == window
}

fn resize_frame_height(window: HWND) -> i32 {
    // SAFETY: Read the frame metrics for the live window's current DPI.
    unsafe {
        let dpi = GetDpiForWindow(window).max(96);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, WS_OVERLAPPEDWINDOW,
    };

    use super::*;

    #[test]
    fn only_a_frame_being_moved_on_its_thread_defers_fitting() {
        let owner = std::ptr::without_provenance_mut(1);
        let sibling = std::ptr::without_provenance_mut(2);
        let mut info = GUITHREADINFO {
            flags: GUI_INMOVESIZE,
            hwndMoveSize: owner,
            ..Default::default()
        };
        assert!(moving_frame(&info, owner));
        assert!(!moving_frame(&info, sibling));
        info.flags = 0;
        assert!(!moving_frame(&info, owner));
    }

    #[test]
    fn the_space_of_a_window_leaves_out_the_borders_nobody_sees() {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: a window of a system class, owned and destroyed by this
        // thread. It is shown without taking the keyboard.
        unsafe {
            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                null_mut(),
                WS_OVERLAPPEDWINDOW,
                40,
                30,
                600,
                400,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            );
            assert!(!window.is_null());
            for show in [SW_HIDE, SW_SHOWNOACTIVATE] {
                ShowWindow(window, show);
                let space = window_space(window as OwnerWindow).unwrap();
                let [left, top, width, height] = space.visible;
                let borders = resize_frame_height(window) - 1;
                // DWM may still draw a window without borders of its own,
                // for example in a session without a display.
                assert!((40..=40 + borders).contains(&left), "{space:?}");
                assert!((30..=31).contains(&top), "{space:?}");
                assert!((600 - 2 * borders..=600).contains(&width), "{space:?}");
                assert!((400 - borders..=400).contains(&height), "{space:?}");
                assert!(space.client[0] <= width && space.client[1] < height);
                assert!(space.work[2] > 0 && space.work[3] > 0);
            }
            DestroyWindow(window);
        }
        assert!(window_space(0).is_none());
    }
}
