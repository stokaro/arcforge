//! A child window between the ArcForge window and an island.
//!
//! The WinUI runtime subclasses the parent of an island. When that window
//! gets the keyboard, the runtime moves it into the island at once. In the
//! ArcForge window the keyboard could never leave the island again, so the
//! runtime gets this window as the parent.

use std::cell::Cell;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, SWP_NOACTIVATE, SWP_NOZORDER,
    SetWindowPos, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_CONTROLPARENT,
    WS_EX_NOREDIRECTIONBITMAP, WS_VISIBLE,
};

use crate::windows::wide;

const CLASS: &str = "ArcForge.WinUI";

/// A new one is above the others, so a dialog covers the strip.
pub(super) struct Holder {
    window: HWND,
    place: Cell<[i32; 4]>,
}

impl Holder {
    pub(super) fn new(owner: HWND) -> Option<Self> {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        let class = wide(CLASS);
        // SAFETY: The handle of this program.
        let program = unsafe { GetModuleHandleW(std::ptr::null()) };
        let registered = *REGISTERED.get_or_init(|| {
            let definition = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: program,
                lpszClassName: class.as_ptr(),
                // No brush: ArcForge's own content shows through.
                // SAFETY: Zero is valid for the remaining members.
                ..unsafe { std::mem::zeroed() }
            };
            // SAFETY: The definition and its name live for the call.
            unsafe { RegisterClassExW(&raw const definition) != 0 }
        });
        if !registered {
            return None;
        }
        // SAFETY: A registered class and a live parent on this thread.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_CONTROLPARENT | WS_EX_NOREDIRECTIONBITMAP,
                class.as_ptr(),
                std::ptr::null(),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                owner,
                std::ptr::null_mut(),
                program,
                std::ptr::null(),
            )
        };
        (!window.is_null()).then(|| Self {
            window,
            place: Cell::new([0; 4]),
        })
    }

    pub(super) fn window(&self) -> HWND {
        self.window
    }

    /// Put the window at `place`, in client pixels of its parent.
    /// Returns false when it is there already.
    pub(super) fn place(&self, place: RECT) -> bool {
        let RECT {
            left,
            top,
            right,
            bottom,
        } = place;
        let area = [left, top, (right - left).max(1), (bottom - top).max(1)];
        if self.place.replace(area) == area {
            return false;
        }
        let [x, y, width, height] = area;
        // SAFETY: A window of this thread.
        unsafe {
            SetWindowPos(
                self.window,
                std::ptr::null_mut(),
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        };
        true
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        // SAFETY: The window belongs to this thread. The call fails when the
        // parent has destroyed it.
        unsafe { DestroyWindow(self.window) };
    }
}
