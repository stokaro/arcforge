//! Extend the top frame of the archive window. On eligible desktops the
//! workspace draws the caption glyphs, while Win32 owns non-client input.
mod buttons;
pub use buttons::CaptionButtons;

use std::cell::Cell;
use std::mem::size_of;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMSBT_AUTO, DWMSBT_MAINWINDOW, DWMWA_CAPTION_BUTTON_BOUNDS, DWMWA_CAPTION_COLOR,
    DWMWA_COLOR_DEFAULT, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_SYSTEMBACKDROP_TYPE, DwmDefWindowProc,
    DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmIsCompositionEnabled,
    DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
    ValidateRect,
};
use windows_sys::Win32::UI::Controls::{
    MARGINS, STATE_SYSTEM_INVISIBLE, STATE_SYSTEM_OFFSCREEN, STATE_SYSTEM_UNAVAILABLE,
};
use windows_sys::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GUI_INMOVESIZE, GUITHREADINFO, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetGUIThreadInfo,
    GetMenu, GetWindowLongW, GetWindowPlacement, GetWindowRect, GetWindowThreadProcessId,
    HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON, HTMINBUTTON, HTTOP, IsWindowVisible, IsZoomed,
    NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER, SM_CXSIZE, SM_CYSIZEFRAME, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowPlacement,
    SetWindowPos, TITLEBARINFOEX, WINDOWPLACEMENT, WM_ENTERIDLE, WM_ENTERMENULOOP,
    WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_GETTITLEBARINFOEX, WM_INITMENUPOPUP, WM_KEYDOWN,
    WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_MENUSELECT, WM_NCCALCSIZE, WM_NCDESTROY,
    WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_PAINT,
    WM_RBUTTONDOWN, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE, WM_SYSKEYDOWN, WM_SYSKEYUP,
    WM_THEMECHANGED, WM_UNINITMENUPOPUP, WS_CAPTION, WS_MAXIMIZE,
};

use crate::OwnerWindow;

#[derive(Clone, Copy)]
pub struct TitleBarMetrics {
    pub height_px: i32,
    pub caption_buttons_px: i32,
    pub caption_height_px: i32,
}

struct State {
    live: Cell<bool>,
    height: Cell<i32>,
    menu_right: Cell<i32>,
    search: Cell<Option<[i32; 2]>>,
    bare_alt: Cell<bool>,
    alt_tap: Cell<bool>,
    buttons: Cell<i32>,
    controls: buttons::Buttons,
    /// Inside the system's move or size loop on the frame.
    moving: Cell<bool>,
    repaint: Box<dyn Fn()>,
}

/// Check the standard frame when ArcForge has no title band to receive
/// WM_ENTERSIZEMOVE, including on Windows 10. Several archive windows use
/// the same GUI thread, so only the window in its move loop should wait.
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

/// The title band on a composited Windows 11 window, owned by its UI thread.
pub struct TitleBar {
    window: HWND,
    state: Box<State>,
    startup_restore_pending: Cell<bool>,
    tinted: Cell<bool>,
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
            search: Cell::new(None),
            bare_alt: Cell::new(false),
            alt_tap: Cell::new(false),
            buttons: Cell::new(size.caption_buttons_px),
            controls: buttons::Buttons::default(),
            moving: Cell::new(false),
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
        // The system resolves Mica against the active theme and substitutes
        // a solid backdrop when effects are unavailable. Older DWM versions
        // reject this attribute and keep their original extended frame.
        set_backdrop(window, DWMSBT_MAINWINDOW);
        let band = Self {
            window,
            state,
            startup_restore_pending: Cell::new(maximized),
            tinted: Cell::new(false),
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

    /// Match the edge of the light document band on the DWM fallback.
    pub fn set_light_caption(&self, light: bool) {
        if !self.state.live.get() || self.tinted.replace(light) == light {
            return;
        }
        // DWM expects a COLORREF in 0x00bbggrr order.
        let color = if light {
            0x00f7_edef
        } else {
            DWMWA_COLOR_DEFAULT
        };
        // SAFETY: The owner thread holds the live window. The color is a
        // four-byte input value that DWM copies during this call.
        unsafe {
            DwmSetWindowAttribute(
                self.window,
                DWMWA_CAPTION_COLOR as u32,
                (&raw const color).cast(),
                size_of::<u32>() as u32,
            );
        }
    }

    pub fn metrics(&self) -> TitleBarMetrics {
        if self.state.live.get() {
            let size = metrics(self.window);
            self.state.buttons.set(size.caption_buttons_px);
            if self.state.height.replace(size.height_px) != size.height_px {
                extend_top(self.window, size.height_px);
            }
            return size;
        }
        TitleBarMetrics {
            height_px: self.state.height.get(),
            caption_buttons_px: self.state.buttons.get(),
            caption_height_px: self.state.height.get(),
        }
    }

    /// Use the full band for the caption only when the workspace can draw it.
    /// Fallback frames keep the unmodified DWM controls and hit testing.
    pub fn caption_buttons(&self, enabled: bool) -> Option<CaptionButtons> {
        if !self.state.live.get() {
            return None;
        }
        self.state.controls.configure(self.window, enabled)
    }

    /// Whether the user is moving or resizing the window by its frame.
    pub fn moving(&self) -> bool {
        self.state.moving.get()
    }

    /// Only a standalone Alt release toggles keyboard focus on the bar.
    pub fn take_alt_tap(&self) -> bool {
        self.state.alt_tap.take()
    }

    pub fn set_input_bounds(&self, menu_right: i32, search: Option<[i32; 2]>) {
        self.state.menu_right.set(menu_right);
        self.state.search.set(search);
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

fn set_backdrop(window: HWND, backdrop: i32) {
    // SAFETY: The subclass is live on this thread. DWM copies this 32-bit
    // attribute synchronously and never retains the pointer.
    unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            (&raw const backdrop).cast(),
            size_of::<i32>() as u32,
        );
    }
}

impl Drop for TitleBar {
    fn drop(&mut self) {
        if self.state.live.get() {
            self.state.controls.cancel(self.window);
            self.set_light_caption(false);
            set_backdrop(self.window, DWMSBT_AUTO);
            // SAFETY: Remove the callback before releasing its borrowed state.
            unsafe { RemoveWindowSubclass(self.window, Some(window_message), 0) };
            extend_top(self.window, 0);
            self.refresh_frame();
        }
    }
}

/// The height of the title row inside the client area, 0 where Windows draws
/// the standard title bar outside it.
#[cfg(feature = "winui")]
pub(super) fn extended_height(window: HWND) -> i32 {
    let mut state = 0;
    // SAFETY: Reads the data of this module's subclass on its own thread. It
    // is the `State` that a live `TitleBar` holds.
    unsafe {
        if windows_sys::Win32::UI::Shell::GetWindowSubclass(
            window,
            Some(window_message),
            0,
            &raw mut state,
        ) == 0
        {
            return 0;
        }
        (*(state as *const State)).height.get()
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
        // Reserve 48 logical pixels for the document and search field. DWM
        // supplies the group width and the fallback control height.
        let minimum = i32::try_from(dpi).unwrap_or(96) / 2;
        let width = bounds.right - bounds.left;
        TitleBarMetrics {
            height_px: minimum.max(bounds.bottom - bounds.top),
            caption_height_px: if result >= 0 && width > 0 && bounds.bottom > bounds.top {
                bounds.bottom - bounds.top
            } else {
                minimum
            },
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

/// On an extended maximized frame the default hit test can report HTCLIENT
/// over a visible button. Ask Windows for the individual screen rectangles.
/// The group bounds include padding and its buttons can have different widths.
fn maximized_button(window: HWND, screen: POINT) -> Option<LRESULT> {
    let mut bar = TITLEBARINFOEX {
        cbSize: size_of::<TITLEBARINFOEX>() as u32,
        ..Default::default()
    };
    // SAFETY: This synchronous request to the current window fills a local
    // size-tagged structure. Unreported rectangles remain empty.
    unsafe { SendMessageW(window, WM_GETTITLEBARINFOEX, 0, (&raw mut bar) as LPARAM) };
    button_at(&bar, screen)
}

fn button_at(bar: &TITLEBARINFOEX, screen: POINT) -> Option<LRESULT> {
    // TITLEBARINFOEX reserves index 1 and uses 4 for the Help button.
    let unavailable = STATE_SYSTEM_INVISIBLE | STATE_SYSTEM_OFFSCREEN | STATE_SYSTEM_UNAVAILABLE;
    [(2, HTMINBUTTON), (3, HTMAXBUTTON), (5, HTCLOSE)]
        .into_iter()
        .find_map(|(index, hit)| {
            let rect = bar.rgrect[index];
            (bar.rgstate[index] & unavailable == 0
                && (rect.left..rect.right).contains(&screen.x)
                && (rect.top..rect.bottom).contains(&screen.y))
            .then_some(hit as LRESULT)
        })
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
    // winit removes WS_CAPTION for a borderless full-screen window.
    // No resize grip or draggable band may cover the first row of controls.
    if matches!(message, WM_NCHITTEST | WM_NCCALCSIZE | WM_NCMOUSELEAVE | WM_NCMOUSEMOVE | WM_NCLBUTTONDOWN | WM_NCLBUTTONUP)
        // SAFETY: Read the current style of the subclassed window.
        && unsafe { GetWindowLongW(window, GWL_STYLE) } as u32 & WS_CAPTION == 0
    {
        // SAFETY: Pass the unmodified message to the owning window.
        return unsafe { DefSubclassProc(window, message, wparam, lparam) };
    }
    // SAFETY: Forward original window messages with the live subclass state.
    if let Some(result) = unsafe { buttons::handle(window, message, wparam, lparam, state) } {
        return result;
    }
    if matches!(
        message,
        WM_NCHITTEST | WM_NCMOUSELEAVE | WM_NCMOUSEMOVE | WM_NCLBUTTONDOWN | WM_NCLBUTTONUP
    ) {
        let mut result = 0;
        // SAFETY: Forward original non-client messages and writable result
        // storage to DWM. Give the compositor first refusal on the native controls.
        if unsafe { DwmDefWindowProc(window, message, wparam, lparam, &raw mut result) } != 0 {
            return result;
        }
    }
    match message {
        // The native menu can consume a modifier transition. Observe
        // physical Alt up/down here, without swallowing winit's events.
        WM_KEYDOWN | WM_SYSKEYDOWN if wparam == usize::from(VK_MENU) => {
            if lparam & (1 << 30) == 0 {
                // SAFETY: Query only the local queue's modifier state.
                let modified = [VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
                    .into_iter()
                    .any(|key| unsafe { GetKeyState(i32::from(key)) } < 0);
                state.bare_alt.set(!modified);
            }
        }
        WM_KEYUP | WM_SYSKEYUP if wparam == usize::from(VK_MENU) => {
            if state.bare_alt.take() {
                state.alt_tap.set(true);
                (state.repaint)();
            }
        }
        WM_KILLFOCUS | WM_ENTERMENULOOP | WM_KEYDOWN | WM_SYSKEYDOWN | WM_LBUTTONDOWN
        | WM_RBUTTONDOWN | WM_NCLBUTTONDOWN => {
            state.bare_alt.set(false);
            state.alt_tap.set(false);
        }
        WM_PAINT if super::caption_menu::between_popups(window) => {
            // SAFETY: DWM retains the composited client. A change of heading
            // requests another complete frame, even when tracking ends.
            unsafe { ValidateRect(window, std::ptr::null()) };
            return 0;
        }
        WM_ENTERIDLE | WM_INITMENUPOPUP | WM_UNINITMENUPOPUP | WM_MENUSELECT => {
            super::caption_menu::notify(window, message, wparam);
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => (state.repaint)(),
        WM_ENTERSIZEMOVE => state.moving.set(true),
        WM_EXITSIZEMOVE => {
            state.moving.set(false);
            // A size that waited for the end of the move is checked now.
            (state.repaint)();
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
            let screen = POINT {
                x: i32::from(lparam as i16),
                y: i32::from((lparam >> 16) as i16),
            };
            let mut point = screen;
            let mut client = RECT::default();
            // SAFETY: Coordinates and bounds are local writable storage.
            if unsafe { ScreenToClient(window, &raw mut point) } != 0
                && unsafe { GetClientRect(window, &raw mut client) } != 0
                && (0..state.height.get()).contains(&point.y)
                && (0..client.right).contains(&point.x)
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
                let maximized = unsafe { IsZoomed(window) } != 0;
                if !maximized && point.y < resize_frame_height(window) {
                    return HTTOP as LRESULT;
                }
                if point.x < client.right - state.buttons.get() {
                    let in_search = state
                        .search
                        .get()
                        .is_some_and(|[left, right]| (left..right).contains(&point.x));
                    return if point.x >= state.menu_right.get() && !in_search {
                        HTCAPTION
                    } else {
                        HTCLIENT
                    } as LRESULT;
                }
                if maximized && let Some(hit) = maximized_button(window, screen) {
                    return hit;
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
    let _menu = super::menu_bar::SystemMenu::track(message, wparam, lparam);
    // SAFETY: Forward unhandled messages using their original arguments.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow, WS_OVERLAPPEDWINDOW,
    };

    use super::*;

    #[test]
    fn caption_targets_use_the_system_edges_and_skip_unavailable_buttons() {
        let mut bar = TITLEBARINFOEX::default();
        let point = |x| POINT { x, y: -21 };
        assert_eq!(button_at(&bar, point(-1)), None);
        // Unequal widths at 150%, translated to a monitor above and left.
        for (i, left, right) in [(2, -213, -142), (3, -142, -72), (5, -72, 0)] {
            bar.rgrect[i] = RECT {
                left,
                right,
                top: -43,
                bottom: 0,
            };
        }
        for (x, expected) in [
            (-214, None),
            (-213, Some(HTMINBUTTON)),
            (-143, Some(HTMINBUTTON)),
            (-142, Some(HTMAXBUTTON)),
            (-73, Some(HTMAXBUTTON)),
            (-72, Some(HTCLOSE)),
            (-1, Some(HTCLOSE)),
            (0, None),
        ] {
            assert_eq!(
                button_at(&bar, point(x)),
                expected.map(|hit| hit as LRESULT)
            );
        }
        assert_eq!(button_at(&bar, POINT { x: -72, y: 0 }), None);
        for state in [
            STATE_SYSTEM_INVISIBLE,
            STATE_SYSTEM_OFFSCREEN,
            STATE_SYSTEM_UNAVAILABLE,
        ] {
            bar.rgstate[5] = state;
            assert_eq!(button_at(&bar, point(-1)), None);
        }
    }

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
