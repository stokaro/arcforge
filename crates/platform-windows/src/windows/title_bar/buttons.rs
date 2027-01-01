//! Window commands in the 48 DIP document band. Keep the standard HT codes,
//! the resize edge and the system menu. The shorter DWM track cannot finish a
//! click in the lower part of this band, so capture the entire gesture here.
use super::{State, resize_frame_height};
use std::cell::Cell;
use std::mem::size_of;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows_sys::Win32::UI::Controls::STATE_SYSTEM_PRESSED;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, IsWindowEnabled, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT,
    TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows_sys::Win32::UI::Shell::DefSubclassProc;
use windows_sys::Win32::UI::WindowsAndMessaging::STATE_SYSTEM_HOTTRACKED;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClientRect, GetSystemMetrics, GetWindowLongW, HTCLOSE, HTMAXBUTTON, HTMINBUTTON,
    HTTOP, IsZoomed, PostMessageW, SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE,
    SM_REMOTESESSION, TITLEBARINFOEX, WM_CANCELMODE, WM_CAPTURECHANGED, WM_GETTITLEBARINFOEX,
    WM_KILLFOCUS, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN,
    WM_NCMOUSELEAVE, WM_NCMOUSEMOVE, WM_SYSCOMMAND, WS_CAPTION, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
    WS_SYSMENU,
};

const HITS: [u32; 3] = [HTMINBUTTON, HTMAXBUTTON, HTCLOSE];

#[derive(Default)]
pub(super) struct Buttons {
    enabled: Cell<bool>,
    hover: Cell<Option<usize>>,
    down: Cell<Option<usize>>,
}

/// The visual state of the three non-client controls, left to right.
#[derive(Clone, Copy)]
pub struct CaptionButtons {
    pub maximized: bool,
    pub hovered: Option<usize>,
    pub pressed: bool,
}

impl Buttons {
    pub(super) fn configure(&self, window: HWND, enabled: bool) -> Option<CaptionButtons> {
        const REQUIRED: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
        // SAFETY: Live frame on its owner thread. Read only scalar window state.
        let supported = enabled
            && unsafe {
                GetSystemMetrics(SM_REMOTESESSION) == 0
                    && GetWindowLongW(window, GWL_STYLE) as u32 & REQUIRED == REQUIRED
            };
        if !supported {
            if self.enabled.replace(false) {
                self.cancel(window);
            }
            return None;
        }
        self.enabled.set(true);
        let down = self.down.get();
        Some(CaptionButtons {
            // SAFETY: Read the current show state on the window thread.
            maximized: unsafe { IsZoomed(window) != 0 },
            hovered: self.hover.get().filter(|h| down.is_none_or(|d| d == *h)),
            pressed: down.is_some(),
        })
    }

    pub(super) fn cancel(&self, window: HWND) {
        self.hover.set(None);
        // Clear our state before ReleaseCapture sends WM_CAPTURECHANGED.
        // SAFETY: Never release capture held by another window or gesture.
        if self.down.take().is_some() && unsafe { GetCapture() == window } {
            // SAFETY: The current thread holds capture for this press.
            unsafe { ReleaseCapture() };
        }
    }

    fn set_hover(&self, state: &State, hover: Option<usize>) {
        if self.hover.replace(hover) != hover {
            (state.repaint)();
        }
    }
}

struct Layout {
    right: i32,
    width: i32,
    height: i32,
    grip: i32,
}

impl Layout {
    fn get(window: HWND, state: &State) -> Option<Self> {
        let mut client = RECT::default();
        let width = state.buttons.get();
        // SAFETY: The frame is live and the output is a writable local.
        if width < 3 || unsafe { GetClientRect(window, &raw mut client) } == 0 {
            return None;
        }
        // SAFETY: Read the current show state of the owner window.
        let grip = if unsafe { IsZoomed(window) } != 0 {
            0
        } else {
            // Leave a narrow strip to resize above the controls, as in DWM.
            (resize_frame_height(window) / 3).max(1)
        };
        Some(Self {
            right: client.right,
            width,
            height: state.height.get(),
            grip,
        })
    }

    fn rect(&self, index: usize) -> RECT {
        let edge = |i: usize| self.right - self.width + (self.width * i as i32 + 1) / 3;
        RECT {
            left: edge(index),
            top: self.grip,
            right: edge(index + 1),
            bottom: self.height,
        }
    }

    fn describe(&self, bar: &mut TITLEBARINFOEX, origin: POINT, controls: &Buttons) {
        bar.rcTitleBar = RECT {
            left: origin.x,
            top: origin.y,
            right: origin.x + self.right,
            bottom: origin.y + self.height,
        };
        // Keep the system's availability and visibility flags and leave
        // the reserved slot (1) and Help (4) alone.
        for (i, slot) in [2, 3, 5].into_iter().enumerate() {
            let r = self.rect(i);
            bar.rgrect[slot] = RECT {
                left: r.left + origin.x,
                right: r.right + origin.x,
                top: r.top + origin.y,
                bottom: r.bottom + origin.y,
            };
            bar.rgstate[slot] &= !(STATE_SYSTEM_HOTTRACKED | STATE_SYSTEM_PRESSED);
            if controls.hover.get() == Some(i) {
                match controls.down.get() {
                    Some(down) if down == i => bar.rgstate[slot] |= STATE_SYSTEM_PRESSED,
                    None => bar.rgstate[slot] |= STATE_SYSTEM_HOTTRACKED,
                    _ => {}
                }
            }
        }
    }

    fn hit(&self, point: POINT) -> Option<u32> {
        if !(self.right - self.width..self.right).contains(&point.x)
            || !(0..self.height).contains(&point.y)
        {
            return None;
        }
        if point.y < self.grip {
            return Some(HTTOP);
        }
        HITS.into_iter()
            .enumerate()
            .find_map(|(i, hit)| (point.x < self.rect(i).right).then_some(hit))
    }
}

fn index(hit: u32) -> Option<usize> {
    HITS.iter().position(|&value| value == hit)
}

fn action(pressed: usize, released: Option<usize>, zoomed: bool) -> Option<u32> {
    if Some(pressed) != released {
        return None;
    }
    match pressed {
        0 => Some(SC_MINIMIZE),
        1 if zoomed => Some(SC_RESTORE),
        1 => Some(SC_MAXIMIZE),
        2 => Some(SC_CLOSE),
        _ => None,
    }
}

/// # Safety
/// Called only from the registered window subclass with original message data.
pub(super) unsafe fn handle(
    window: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    state: &State,
) -> Option<LRESULT> {
    let controls = &state.controls;
    if !controls.enabled.get() {
        return None;
    }
    let mut point = POINT {
        x: i32::from(lp as i16),
        y: i32::from((lp >> 16) as i16),
    };
    match message {
        WM_NCHITTEST => {
            // SAFETY: Translate the signed screen point into a writable local.
            if unsafe { ScreenToClient(window, &raw mut point) } != 0 {
                return Layout::get(window, state)?.hit(point).map(|h| h as LRESULT);
            }
        }
        WM_GETTITLEBARINFOEX if lp != 0 => {
            let layout = Layout::get(window, state)?;
            let mut p = POINT::default();
            // SAFETY: Translate the client origin of the live frame.
            if unsafe { ClientToScreen(window, &raw mut p) } == 0 {
                return None;
            }
            // SAFETY: Preserve native accessibility state and the reserved slots.
            // This message supplies a caller-owned TITLEBARINFOEX for this call.
            let result = unsafe { DefSubclassProc(window, message, wp, lp) };
            let bar = lp as *mut TITLEBARINFOEX;
            // SAFETY: Check the size tag before writing the three button rectangles.
            if unsafe { (*bar).cbSize } as usize == size_of::<TITLEBARINFOEX>() {
                // SAFETY: The original message's size-tagged structure remains
                // writable for the duration of this synchronous call.
                layout.describe(unsafe { &mut *bar }, p, controls);
            }
            return Some(result);
        }
        WM_NCMOUSEMOVE => {
            let hover = index(wp as u32);
            if hover.is_some() && controls.hover.get().is_none() {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE | TME_NONCLIENT,
                    hwndTrack: window,
                    dwHoverTime: 0,
                };
                // SAFETY: The request is local, size-tagged and used synchronously.
                unsafe { TrackMouseEvent(&raw mut track) };
            }
            controls.set_hover(state, hover);
            // Continue to DWM. Windows owns the Snap layout flyout.
        }
        WM_NCMOUSELEAVE => controls.set_hover(state, None),
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            let i = index(wp as u32)?;
            state.bare_alt.set(false);
            state.alt_tap.set(false);
            // SAFETY: The non-client press belongs to this live, enabled HWND.
            if unsafe { IsWindowEnabled(window) != 0 && GetCapture().is_null() } {
                // SAFETY: Capture routes the rest of this press to this thread.
                unsafe { SetCapture(window) };
                // SAFETY: Confirm capture succeeded before remembering a press.
                if unsafe { GetCapture() == window } {
                    controls.down.set(Some(i));
                    controls.hover.set(Some(i));
                    (state.repaint)();
                }
            }
            return Some(0);
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if controls.down.get().is_some() => {
            let hover = Layout::get(window, state)
                .and_then(|l| l.hit(point))
                .and_then(index);
            controls.set_hover(state, hover);
            if message == WM_LBUTTONUP {
                let pressed = controls.down.get()?;
                // SAFETY: Read scalar state before giving up capture.
                let command = unsafe {
                    if GetCapture() == window && IsWindowEnabled(window) != 0 {
                        action(pressed, hover, IsZoomed(window) != 0)
                    } else {
                        None
                    }
                };
                controls.cancel(window);
                (state.repaint)();
                if let Some(command) = command {
                    // SAFETY: Queue the same command as the system menu. No
                    // borrowed data or pointer crosses the message boundary.
                    unsafe { PostMessageW(window, WM_SYSCOMMAND, command as WPARAM, 0) };
                }
            }
            return Some(0);
        }
        WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS if controls.down.get().is_some() => {
            controls.cancel(window);
            (state.repaint)();
        }
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn button_and_accessibility_edges_include_the_lower_part_of_the_title() {
        for (height, width, grip) in [
            (48, 146, 2),
            (60, 184, 3),
            (72, 220, 4),
            (96, 294, 6),
            (72, 220, 0),
        ] {
            let l = Layout {
                right: 1534,
                width,
                height,
                grip,
            };
            assert_eq!(
                l.hit(POINT {
                    x: 1534 - width - 1,
                    y: height / 2
                }),
                None
            );
            for (i, hit) in HITS.into_iter().enumerate() {
                let r = l.rect(i);
                for x in r.left..r.right {
                    if grip > 0 {
                        assert_eq!(l.hit(POINT { x, y: grip - 1 }), Some(HTTOP));
                    }
                    for y in [grip, height / 2, height - 1] {
                        assert_eq!(l.hit(POINT { x, y }), Some(hit));
                    }
                    assert_eq!(l.hit(POINT { x, y: height }), None);
                }
            }
        }
    }
    #[test]
    fn accessible_buttons_follow_the_captured_press_and_keep_native_flags() {
        let l = Layout {
            right: 1534,
            width: 220,
            height: 72,
            grip: 4,
        };
        let origin = POINT { x: -1710, y: -63 };
        let controls = Buttons::default();
        let mut info = TITLEBARINFOEX::default();
        info.rgstate[2] = super::super::STATE_SYSTEM_UNAVAILABLE;
        info.rgstate[4] = super::super::STATE_SYSTEM_INVISIBLE;
        controls.down.set(Some(1));
        controls.hover.set(Some(1));
        l.describe(&mut info, origin, &controls);
        assert_eq!(info.rcTitleBar.bottom, 9);
        assert_eq!(info.rgrect[3].bottom, info.rcTitleBar.bottom);
        assert_eq!(info.rgrect[3].top, -59);
        assert_eq!(info.rgstate[3], STATE_SYSTEM_PRESSED);
        assert_eq!(info.rgstate[2], super::super::STATE_SYSTEM_UNAVAILABLE);
        assert_eq!(info.rgstate[4], super::super::STATE_SYSTEM_INVISIBLE);
        controls.hover.set(Some(2));
        l.describe(&mut info, origin, &controls);
        assert_eq!(info.rgstate[3], 0);
        assert_eq!(info.rgstate[5], 0);
        controls.down.set(None);
        l.describe(&mut info, origin, &controls);
        assert_eq!(info.rgstate[5], STATE_SYSTEM_HOTTRACKED);
    }

    #[test]
    fn release_must_match_the_original_button() {
        for i in 0..3 {
            assert_eq!(action(i, None, false), None);
            assert_eq!(action(i, Some((i + 1) % 3), false), None);
        }
        assert_eq!(action(0, Some(0), false), Some(SC_MINIMIZE));
        assert_eq!(action(1, Some(1), false), Some(SC_MAXIMIZE));
        assert_eq!(action(1, Some(1), true), Some(SC_RESTORE));
        assert_eq!(action(2, Some(2), false), Some(SC_CLOSE));
    }
}
