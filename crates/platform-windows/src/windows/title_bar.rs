//! Extend the top frame of the archive window. DWM owns the caption buttons.

use std::cell::Cell;
use std::mem::size_of;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_BUTTON_BOUNDS, DwmDefWindowProc, DwmExtendFrameIntoClientArea,
    DwmGetWindowAttribute, DwmIsCompositionEnabled,
};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, HTCAPTION, HTCLIENT, HTTOP, IsZoomed, NCCALCSIZE_PARAMS,
    SM_CXPADDEDBORDER, SM_CXSIZE, SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
    WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
};

use crate::OwnerWindow;

#[derive(Clone, Copy)]
pub struct TitleBarMetrics {
    pub height_px: i32,
    pub caption_buttons_px: i32,
}

struct State {
    live: Cell<bool>,
    height: Cell<i32>,
    menu_right: Cell<i32>,
    buttons: Cell<i32>,
    startup_client_size: Cell<Option<[i32; 2]>>,
}

/// The title band on a composited Windows 11 window, owned by its UI thread.
pub struct TitleBar {
    window: HWND,
    state: Box<State>,
}

impl TitleBar {
    pub fn attach(owner: OwnerWindow) -> Option<Self> {
        if super::windows_build()? < 22_000 {
            return None;
        }
        let window = owner as HWND;
        let mut composition = 0;
        // SAFETY: DWM writes one BOOL into local storage.
        if unsafe { DwmIsCompositionEnabled(&raw mut composition) } < 0 || composition == 0 {
            return None;
        }
        let size = metrics(window);
        if !extend_top(window, size.height_px) {
            return None;
        }
        let state = Box::new(State {
            live: Cell::new(true),
            height: Cell::new(size.height_px),
            menu_right: Cell::new(i32::MAX),
            buttons: Cell::new(size.caption_buttons_px),
            startup_client_size: Cell::new(None),
        });
        // SAFETY: Registration is on the owner thread. The boxed state has
        // a stable address throughout the subclass's lifetime.
        if unsafe {
            SetWindowSubclass(
                window,
                Some(window_message),
                0,
                (&*state as *const State) as usize,
            )
        } == 0
        {
            extend_top(window, 0);
            return None;
        }
        let band = Self { window, state };
        band.refresh_frame().then_some(band)
    }

    pub fn metrics(&self) -> TitleBarMetrics {
        if self.state.live.get() {
            let size = metrics(self.window);
            self.state.buttons.set(size.caption_buttons_px);
            if self.state.height.replace(size.height_px) != size.height_px {
                extend_top(self.window, size.height_px);
            }
        }
        TitleBarMetrics {
            height_px: self.state.height.get(),
            caption_buttons_px: self.state.buttons.get(),
        }
    }

    pub fn set_menu_right(&self, pixels: i32) {
        self.state.menu_right.set(pixels);
    }

    /// The normal client size in the coordinates Windows uses before this title band attaches.
    pub fn startup_client_size(&self) -> Option<[i32; 2]> {
        self.state.startup_client_size.get()
    }

    /// Size the extended client using the frame's measured margins.
    pub fn resize_client(&self, width: i32, height: i32) -> bool {
        if !self.state.live.get() || width <= 0 || height <= 0 {
            return false;
        }
        let mut frame = RECT::default();
        let mut client = RECT::default();
        // SAFETY: The owner thread retains the window and both output rectangles.
        unsafe {
            if IsZoomed(self.window) != 0
                || GetWindowRect(self.window, &raw mut frame) == 0
                || GetClientRect(self.window, &raw mut client) == 0
            {
                return false;
            }
            // Winit's standard adjustment would add the caption height even
            // though that space now belongs to the extended client area.
            SetWindowPos(
                self.window,
                null_mut(),
                0,
                0,
                width.saturating_add((frame.right - frame.left - client.right).max(0)),
                height.saturating_add((frame.bottom - frame.top - client.bottom).max(0)),
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
            ) != 0
        }
    }

    fn refresh_frame(&self) -> bool {
        // SAFETY: Trigger non-client layout of the live, owned window.
        // The flags preserve its size, position, stacking and activation.
        unsafe {
            SetWindowPos(
                self.window,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            ) != 0
        }
    }
}

impl Drop for TitleBar {
    fn drop(&mut self) {
        if self.state.live.get() {
            // SAFETY: Remove the callback before releasing its borrowed state.
            unsafe { RemoveWindowSubclass(self.window, Some(window_message), 0) };
            extend_top(self.window, 0);
            self.refresh_frame();
        }
    }
}

fn extend_top(window: HWND, top: i32) -> bool {
    let margins = MARGINS {
        cyTopHeight: top,
        ..MARGINS::default()
    };
    // SAFETY: DWM uses the margins during the call.
    unsafe { DwmExtendFrameIntoClientArea(window, &margins) >= 0 }
}

fn metrics(window: HWND) -> TitleBarMetrics {
    let mut bounds = RECT::default();
    // SAFETY: Output is a size-tagged RECT, and the window is owned by
    // this UI thread. Startup may have no visible caption bounds yet.
    unsafe {
        let dpi = GetDpiForWindow(window).max(96);
        let result = DwmGetWindowAttribute(
            window,
            DWMWA_CAPTION_BUTTON_BOUNDS as u32,
            (&raw mut bounds).cast(),
            size_of::<RECT>() as u32,
        );
        let minimum = i32::try_from(dpi).unwrap_or(96) / 3;
        let width = bounds.right - bounds.left;
        TitleBarMetrics {
            height_px: minimum.max(bounds.bottom - bounds.top),
            caption_buttons_px: if result >= 0 && width > 0 {
                width
            } else {
                GetSystemMetricsForDpi(SM_CXSIZE, dpi) * 3
            },
        }
    }
}

fn resize_frame_height(window: HWND) -> i32 {
    // SAFETY: Read the frame metrics for the live window's current DPI.
    unsafe {
        let dpi = GetDpiForWindow(window).max(96);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

unsafe extern "system" fn window_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    reference: usize,
) -> LRESULT {
    // SAFETY: The owner retains the box throughout subclass registration,
    // including synchronous non-client messages from SetWindowPos.
    let state = unsafe { &*(reference as *const State) };
    if matches!(
        message,
        WM_NCHITTEST | WM_NCMOUSELEAVE | WM_NCMOUSEMOVE | WM_NCLBUTTONDOWN | WM_NCLBUTTONUP
    ) {
        let mut result = 0;
        // SAFETY: Forward original non-client messages and writable result
        // storage to DWM. The compositor owns all caption hit testing.
        if unsafe { DwmDefWindowProc(window, message, wparam, lparam, &raw mut result) } != 0 {
            return result;
        }
    }
    match message {
        WM_NCCALCSIZE if wparam != 0 && lparam != 0 => {
            let params = lparam as *mut NCCALCSIZE_PARAMS;
            // SAFETY: With wParam true, lParam points to NCCALCSIZE_PARAMS.
            let top = unsafe { (*params).rgrc[0].top };
            // SAFETY: Delegate using the original arguments. Keep the
            // system's side and bottom resize borders.
            unsafe { DefSubclassProc(window, message, wparam, lparam) };
            // SAFETY: The message storage is still valid after delegation.
            unsafe {
                let frame = if IsZoomed(window) != 0 {
                    // The maximized client still excludes the invisible resize frame.
                    resize_frame_height(window)
                } else {
                    // Startup applies the system caption before we extend the
                    // client into it. Save the normal client's original size
                    // so another launch does not add that caption again.
                    let rect = &(*params).rgrc[0];
                    let size = [rect.right - rect.left, rect.bottom - rect.top];
                    if size[0] > 0 && size[1] > 0 {
                        state.startup_client_size.set(Some(size));
                    }
                    0
                };
                (*params).rgrc[0].top = top + frame;
            }
            return 0;
        }
        WM_NCHITTEST => {
            let mut screen = POINT {
                x: i32::from(lparam as i16),
                y: i32::from((lparam >> 16) as i16),
            };
            let mut client = RECT::default();
            // SAFETY: Coordinates and bounds are local writable storage.
            if unsafe { ScreenToClient(window, &raw mut screen) } != 0
                && unsafe { GetClientRect(window, &raw mut client) } != 0
                && (0..state.height.get()).contains(&screen.y)
                && (0..client.right).contains(&screen.x)
            {
                // SAFETY: Query native hit testing before adding behavior to
                // the part of the client occupied by the title band.
                let native = unsafe { DefSubclassProc(window, message, wparam, lparam) };
                if native != HTCLIENT as LRESULT && native != HTCAPTION as LRESULT {
                    return native;
                }
                // The client extends into the top frame, so restore its
                // DPI-scaled resize grip. Maximized windows have no grip.
                // SAFETY: Query the state of the current window.
                if unsafe { IsZoomed(window) } == 0 && screen.y < resize_frame_height(window) {
                    return HTTOP as LRESULT;
                }
                if screen.x < client.right - state.buttons.get() {
                    return if screen.x >= state.menu_right.get() {
                        HTCAPTION
                    } else {
                        HTCLIENT
                    } as LRESULT;
                }
                return native;
            }
        }
        WM_NCDESTROY => {
            state.live.set(false);
            // SAFETY: This is the callback currently handling the message.
            unsafe { RemoveWindowSubclass(window, Some(window_message), 0) };
        }
        _ => {}
    }
    // SAFETY: Forward unhandled messages using their original arguments.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}
