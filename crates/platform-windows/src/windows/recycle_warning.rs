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

#[cfg(test)]
mod tests {
    use super::super::dialog_template::Template;
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BS_DEFPUSHBUTTON, CreateDialogIndirectParamW, DM_GETDEFID, DestroyWindow, IDOK, WS_TABSTOP,
    };

    // Exercise the real dialog manager and the thread-local registration,
    // without touching the shell, showing a window or deleting any files.
    fn default_button(accept: i32, decline: i32) -> i32 {
        let mut template = Template::new("Test", [120, 35], 2);
        template.item(
            0x80,
            accept as u16,
            [5, 5, 50, 15],
            WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            0,
            "A",
        );
        template.item(0x80, decline as u16, [60, 5, 50, 15], WS_TABSTOP, 0, "B");
        // SAFETY: The aligned template is live during creation. We own
        // this hidden modeless dialog and destroy it on the same thread.
        unsafe {
            let window = CreateDialogIndirectParamW(
                null_mut(),
                template.words().as_ptr().cast(),
                null_mut(),
                None,
                0,
            );
            assert!(!window.is_null());
            SendMessageW(window, WM_SHOWWINDOW, 1, 0);
            let default = SendMessageW(window, DM_GETDEFID, 0, 0);
            DestroyWindow(window);
            (default & 0xffff) as i32
        }
    }

    #[test]
    fn only_a_recycle_warning_defaults_to_decline() {
        let guard = RecycleWarning::watch().unwrap();
        assert_eq!(default_button(IDYES, IDCANCEL), IDCANCEL);
        assert_eq!(default_button(IDYES, IDNO), IDNO);
        assert_eq!(default_button(IDOK, IDCANCEL), IDOK);
        drop(guard);
        assert_eq!(default_button(IDYES, IDCANCEL), IDYES);
    }
}
