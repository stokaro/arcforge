//! Keep Enter safe on the shell's permanent-delete question.
//! Only the thread performing this one SHFileOperationW can receive the
//! callback. Leave the shell in charge of recycling, Undo and confirmation.

use std::ptr::null_mut;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CWPRETSTRUCT, CallNextHookEx, DM_SETDEFID, GetDlgItem, HC_ACTION, HHOOK, IDCANCEL, IDNO, IDYES,
    SendMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_CALLWNDPROCRET, WM_NEXTDLGCTL,
    WM_SHOWWINDOW,
};

pub(super) struct RecycleWarning(HHOOK);

impl RecycleWarning {
    pub(super) fn watch() -> Result<Self, String> {
        // SAFETY: this is our own worker thread, never a desktop-wide
        // subscription. The procedure resides in this executable.
        let handle = unsafe {
            SetWindowsHookExW(
                WH_CALLWNDPROCRET,
                Some(after_dialog_show),
                null_mut(),
                GetCurrentThreadId(),
            )
        };
        if handle.is_null() {
            Err("Could not prepare the Recycle Bin confirmation.".into())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for RecycleWarning {
    fn drop(&mut self) {
        // SAFETY: this non-Send guard owns the successful registration.
        unsafe { UnhookWindowsHookEx(self.0) };
    }
}

unsafe extern "system" fn after_dialog_show(code: i32, w: usize, l: isize) -> isize {
    if code == HC_ACTION as i32 && l != 0 {
        // SAFETY: the dialog manager provides this return record during
        // WH_CALLWNDPROCRET. Copy before any nested SendMessage calls.
        let record = unsafe { *(l as *const CWPRETSTRUCT) };
        // The shell can set focus back to Yes after WM_INITDIALOG.
        // Set the initial choice as the dialog is shown, before user input.
        if record.message == WM_SHOWWINDOW && record.wParam != 0 {
            // SAFETY: look up both standard choices in this dialog only.
            // Neither message clicks a button or approves a deletion.
            unsafe {
                // The shell may give its “No” button IDCANCEL so that Esc also declines.
                let id = if GetDlgItem(record.hwnd, IDCANCEL).is_null() {
                    IDNO
                } else {
                    IDCANCEL
                };
                let no = GetDlgItem(record.hwnd, id);
                if !no.is_null() && !GetDlgItem(record.hwnd, IDYES).is_null() {
                    SendMessageW(record.hwnd, DM_SETDEFID, id as usize, 0);
                    SendMessageW(record.hwnd, WM_NEXTDLGCTL, no as usize, 1);
                }
            }
        }
    }
    // SAFETY: forward the untouched parameters to the next procedure.
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}
