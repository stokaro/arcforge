//! Turn dialog controls off without losing the keyboard.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, IsWindowEnabled, SetFocus,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_NEXTDLGCTL};

/// Enable or disable `control`. Windows leaves no window focused when the
/// focused one is disabled, and the dialog then ignores every key. The focus
/// moves to `next` first. When `next` is off too, the dialog picks a control.
///
/// # Safety
///
/// Call this on the dialog's thread. `control` and `next` must be controls of
/// the live `dialog`.
pub(super) unsafe fn enable(dialog: HWND, control: HWND, enabled: bool, next: HWND) {
    // SAFETY: The caller provides live handles that belong to this thread.
    unsafe {
        let focused = !enabled && GetFocus() == control;
        let next_is_on = IsWindowEnabled(next) != 0;
        if focused && next_is_on {
            // The dialog manager also moves the default button's border.
            SendMessageW(dialog, WM_NEXTDLGCTL, next as usize, 1);
        }
        EnableWindow(control, i32::from(enabled));
        if focused && !next_is_on {
            SetFocus(dialog);
        }
    }
}
