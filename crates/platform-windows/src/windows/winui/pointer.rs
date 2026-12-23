//! Mouse input of the ArcForge window while WinUI runs.
//!
//! WinUI calls `EnableMouseInPointer` for the whole process. The mouse then
//! sends `WM_POINTER` messages, which winit takes for a touch: a right click
//! becomes a tap. `DefWindowProc` makes the usual mouse messages from them.

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::Pointer::GetPointerType;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, PT_MOUSE, WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE,
};

const ID: usize = 0x7a32;

/// Send mouse input to `owner` as mouse messages. Every surface calls this;
/// the window keeps one subclass.
pub(super) fn keep_mouse_messages(owner: HWND) {
    // SAFETY: A window of this thread and a procedure without data. Windows
    // removes the subclass with the window.
    unsafe { SetWindowSubclass(owner, Some(on_message), ID, 0) };
}

/// Whether a `WM_POINTER` message comes from a mouse.
pub(super) fn is_mouse(wparam: WPARAM) -> bool {
    let mut kind = 0;
    // SAFETY: The low word of `wparam` is the pointer ID.
    unsafe { GetPointerType((wparam & 0xffff) as u32, &raw mut kind) != 0 && kind == PT_MOUSE }
}

unsafe extern "system" fn on_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: The arguments that Windows passed.
    unsafe {
        if matches!(message, WM_POINTERDOWN | WM_POINTERUP | WM_POINTERUPDATE) && is_mouse(wparam) {
            DefWindowProcW(window, message, wparam, lparam)
        } else {
            DefSubclassProc(window, message, wparam, lparam)
        }
    }
}
