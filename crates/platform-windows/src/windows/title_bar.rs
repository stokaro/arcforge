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
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetMenu, GetWindowLongW, GetWindowPlacement,
    GetWindowRect, HTCAPTION, HTCLIENT, HTTOP, IsWindowVisible, IsZoomed, NCCALCSIZE_PARAMS,
    SM_CXPADDEDBORDER, SM_CXSIZE, SM_CYSIZEFRAME, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetWindowPlacement, SetWindowPos, WINDOWPLACEMENT, WM_DPICHANGED,
    WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDOWN,
    WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE,
    WM_THEMECHANGED, WS_MAXIMIZE,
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
    /// Inside the system's move or size loop on the frame.
    moving: Cell<bool>,
    /// The DPI the window had before the last scale change.
    dpi: Cell<u32>,
    repaint: Box<dyn Fn()>,
}

/// The title band on a composited Windows 11 window, owned by its UI thread.
pub struct TitleBar {
    window: HWND,
    state: Box<State>,
    startup_restore_pending: Cell<bool>,
}

impl TitleBar {
    pub fn attach(owner: OwnerWindow, repaint: impl Fn() + 'static) -> Option<Self> {
        if super::windows_build()? < 22_000 {
            return None;
        }
        let window = owner as HWND;
        let mut composition = 0;
        // SAFETY: DWM writes one BOOL into local storage.
        if unsafe { DwmIsCompositionEnabled(&raw mut composition) } < 0 || composition == 0 {
            return None;
        }
        let mut startup_client = RECT::default();
        // SAFETY: Capture the initial client before changing the non-client area.
        let has_startup_client = unsafe { GetClientRect(window, &raw mut startup_client) } != 0;
        // SAFETY: The supplied owner HWND is live on this thread.
        let maximized = unsafe { IsZoomed(window) } != 0;
        let size = metrics(window);
        if !extend_top(window, size.height_px) {
            return None;
        }
        let state = Box::new(State {
            live: Cell::new(true),
            height: Cell::new(size.height_px),
            menu_right: Cell::new(i32::MAX),
            buttons: Cell::new(size.caption_buttons_px),
            moving: Cell::new(false),
            // SAFETY: The supplied owner HWND is live on this thread.
            dpi: Cell::new(unsafe { GetDpiForWindow(window) }),
            repaint: Box::new(repaint),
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
        let band = Self {
            window,
            state,
            startup_restore_pending: Cell::new(maximized),
        };
        if !band.refresh_frame() {
            return None;
        }
        // Winit created the standard frame with the saved client dimensions.
        // Extending it adds that frame's top inset unless the outer size is updated.
        if !maximized
            && !(has_startup_client
                && band.resize_client(startup_client.right, startup_client.bottom))
        {
            return None;
        }
        Some(band)
    }

    /// Keep a maximized launch hidden until the renderer has shown its first frame.
    pub fn finish_startup_geometry(&self, request_repaint: impl FnOnce()) -> bool {
        if !self.startup_restore_pending.get() {
            return true;
        }
        // SAFETY: The title band is attached to the live owner window on this thread.
        if unsafe { IsWindowVisible(self.window) } == 0 {
            request_repaint();
            return true;
        }
        self.startup_restore_pending.set(false);
        correct_maximized_restore_bounds(self.window)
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

    /// Whether the user is moving or resizing the window by its frame.
    pub fn moving(&self) -> bool {
        self.state.moving.get()
    }

    pub fn set_menu_right(&self, pixels: i32) {
        self.state.menu_right.set(pixels);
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

fn correct_maximized_restore_bounds(window: HWND) -> bool {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..WINDOWPLACEMENT::default()
    };
    let mut borders = RECT::default();
    // SAFETY: The live window is on its owner thread. Win32 reads and writes
    // the local, size-tagged placement and the local frame rectangle.
    unsafe {
        let style = GetWindowLongW(window, GWL_STYLE) as u32 & !WS_MAXIMIZE;
        let extended_style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
        if GetWindowPlacement(window, &raw mut placement) == 0
            || AdjustWindowRectExForDpi(
                &raw mut borders,
                style,
                (!GetMenu(window).is_null()).into(),
                extended_style,
                GetDpiForWindow(window),
            ) == 0
        {
            return false;
        }
        // Preserve the monitor, placement, and maximized state. The restored
        // size needs only the normal frame's bottom and side insets.
        let normal = &mut placement.rcNormalPosition;
        let bottom = normal.bottom.saturating_add(borders.top.min(0));
        if bottom <= normal.top {
            return false;
        }
        normal.bottom = bottom;
        SetWindowPlacement(window, &raw const placement) != 0
    }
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

/// The client size that keeps the window's size in points at a new DPI.
pub(crate) fn scaled_client(client: [i32; 2], old_dpi: u32, new_dpi: u32) -> [i32; 2] {
    if old_dpi == 0 || new_dpi == 0 {
        return client;
    }
    let ratio = f64::from(new_dpi) / f64::from(old_dpi);
    client.map(|side| (f64::from(side) * ratio).round() as i32)
}

/// Give the window this client size at the place Windows suggested for the
/// new scale.
///
/// The standard frame that winit adds after a scale change includes a
/// caption, which the extended client already contains; left alone, every
/// change of scale would make the window taller by one caption. Winit also
/// keeps the window on the monitor it was on when the message arrived. During
/// a drag that is the monitor the window is leaving, so most of the window
/// could land back there and the scale would change back. Windows' suggested
/// corner is on the new monitor.
fn place_after_scale_change(window: HWND, [width, height]: [i32; 2], suggested: RECT) {
    let mut frame = RECT::default();
    let mut client = RECT::default();
    // SAFETY: The owner thread retains the window and both output rectangles.
    unsafe {
        if width <= 0
            || height <= 0
            || GetWindowRect(window, &raw mut frame) == 0
            || GetClientRect(window, &raw mut client) == 0
        {
            return;
        }
        let outer = [
            width.saturating_add((frame.right - frame.left - client.right).max(0)),
            height.saturating_add((frame.bottom - frame.top - client.bottom).max(0)),
        ];
        if [frame.left, frame.top] == [suggested.left, suggested.top]
            && [frame.right - frame.left, frame.bottom - frame.top] == outer
        {
            return;
        }
        SetWindowPos(
            window,
            null_mut(),
            suggested.left,
            suggested.top,
            outer[0],
            outer[1],
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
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
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => (state.repaint)(),
        WM_ENTERSIZEMOVE => {
            dpi_trace(format_args!("main enter size move {}", rect_text(window)));
            state.moving.set(true)
        }
        WM_EXITSIZEMOVE => {
            dpi_trace(format_args!("main exit size move {}", rect_text(window)));
            state.moving.set(false);
            // A size that waited for the end of the move is checked now.
            (state.repaint)();
        }
        WM_DPICHANGED if lparam != 0 => {
            let mut before = RECT::default();
            // SAFETY: The client of the live window is read before the
            // default handling applies the new scale.
            let measured = unsafe { IsZoomed(window) } == 0
                && unsafe { GetClientRect(window, &raw mut before) } != 0;
            // SAFETY: lParam points to the suggested RECT until the message returns.
            let suggested = unsafe { *(lparam as *const RECT) };
            let new_dpi = u32::from(wparam as u16);
            let old_dpi = state.dpi.replace(new_dpi);
            dpi_trace(format_args!(
                "main enter {old_dpi}->{new_dpi} suggested {},{} {}x{} {} moving {}",
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                rect_text(window),
                state.moving.get()
            ));
            // SAFETY: Forward the original arguments. Winit resizes the window here.
            let result = unsafe { DefSubclassProc(window, message, wparam, lparam) };
            dpi_trace(format_args!(
                "main after winit {old_dpi}->{new_dpi} {}",
                rect_text(window)
            ));
            // Winit's resize can move most of the window back to the other
            // monitor, and the next change of scale is then handled inside
            // this one. Only the latest change places the window.
            // SAFETY: The window is live on this thread.
            if measured && unsafe { GetDpiForWindow(window) } == new_dpi {
                let size = scaled_client([before.right, before.bottom], old_dpi, new_dpi);
                place_after_scale_change(window, size, suggested);
                dpi_trace(format_args!(
                    "main placed {old_dpi}->{new_dpi} {}",
                    rect_text(window)
                ));
            } else {
                dpi_trace(format_args!(
                    "main skipped {old_dpi}->{new_dpi} measured {measured} {}",
                    rect_text(window)
                ));
            }
            return result;
        }
        WM_NCCALCSIZE if wparam != 0 && lparam != 0 => {
            let params = lparam as *mut NCCALCSIZE_PARAMS;
            // SAFETY: With wParam true, lParam points to NCCALCSIZE_PARAMS.
            let top = unsafe { (*params).rgrc[0].top };
            // SAFETY: Delegate using the original arguments. Keep the
            // system's side and bottom resize borders.
            unsafe { DefSubclassProc(window, message, wparam, lparam) };
            // SAFETY: The message storage is still valid. Exclude the
            // invisible frame from the maximized window's top edge.
            unsafe {
                let frame = if IsZoomed(window) != 0 {
                    resize_frame_height(window)
                } else {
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

#[cfg(test)]
mod tests {
    use super::scaled_client;

    #[test]
    fn a_scale_change_keeps_the_client_size_in_points() {
        // 1280 x 800 points, from 100% to 150% and back.
        assert_eq!(scaled_client([1280, 800], 96, 144), [1920, 1200]);
        assert_eq!(scaled_client([1920, 1200], 144, 96), [1280, 800]);
        assert_eq!(scaled_client([1153, 711], 96, 120), [1441, 889]);
        // No DPI known: leave the size alone.
        assert_eq!(scaled_client([1280, 800], 0, 144), [1280, 800]);
    }
}

/// Probe-only trace of scale changes.
pub(crate) fn dpi_trace(line: std::fmt::Arguments<'_>) {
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
    let mut client = RECT::default();
    unsafe {
        GetWindowRect(window, &raw mut frame);
        GetClientRect(window, &raw mut client);
    }
    format!(
        "window {},{} {}x{} client {}x{} dpi {}",
        frame.left,
        frame.top,
        frame.right - frame.left,
        frame.bottom - frame.top,
        client.right,
        client.bottom,
        unsafe { GetDpiForWindow(window) }
    )
}
