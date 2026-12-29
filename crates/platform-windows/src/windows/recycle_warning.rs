//! Keep Enter safe on the shell's permanent-delete question.
//! Only the thread performing this one SHFileOperation can receive the
//! callback. Leave the shell in charge of recycling, Undo and confirmation.

use std::ptr::null_mut;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CWPRETSTRUCT, CallNextHookEx, DM_SETDEFID, GetDlgItem, HC_ACTION, HHOOK, IDCANCEL, IDYES,
    SendMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_CALLWNDPROCRET, WM_INITDIALOG,
    WM_NEXTDLGCTL, WM_SHOWWINDOW,
};

fn trace(t: String) {
    use std::io::Write;
    if let Some(p) = std::env::var_os("AF_TEST_RECYCLE_LOG") {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(p)
        {
            let _ = writeln!(f, "{t}");
        }
    }
}

pub(super) struct RecycleWarning(HHOOK);

impl RecycleWarning {
    pub(super) fn watch() -> Result<Self, String> {
        // SAFETY: this is our own worker thread, never a desktop-wide
        // subscription. The procedure resides in this executable.
        trace(format!("start {}", unsafe { GetCurrentThreadId() }));
        let handle = unsafe {
            SetWindowsHookExW(
                WH_CALLWNDPROCRET,
                Some(after_dialog_init),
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

unsafe extern "system" fn after_dialog_init(code: i32, w: usize, l: isize) -> isize {
    if code == HC_ACTION as i32 && l != 0 {
        // SAFETY: the dialog manager provides this return record during
        // WH_CALLWNDPROCRET. Copy before any nested SendMessage calls.
        let record = unsafe { *(l as *const CWPRETSTRUCT) };
        if matches!(record.message, 0x0110 | 0x0018 | 7 | 0x0401 | 0x28) {
            trace(format!(
                "window {} message {:x} wparam {} yes {} no {}",
                record.hwnd as usize,
                record.message,
                record.wParam,
                unsafe { GetDlgItem(record.hwnd, IDYES) } as usize,
                unsafe { GetDlgItem(record.hwnd, IDCANCEL) } as usize
            ));
        }
        if record.message == WM_INITDIALOG
            || (record.message == WM_SHOWWINDOW && record.wParam != 0)
        {
            // SAFETY: look up both standard choices in this dialog only.
            // Neither message clicks a button or approves a deletion.
            unsafe {
                let no = GetDlgItem(record.hwnd, IDCANCEL);
                if !no.is_null() && !GetDlgItem(record.hwnd, IDYES).is_null() {
                    SendMessageW(record.hwnd, DM_SETDEFID, IDCANCEL as usize, 0);
                    SendMessageW(record.hwnd, WM_NEXTDLGCTL, no as usize, 1);
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(no);
                    trace(format!(
                        "after setter {}",
                        windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() as usize
                    ));
                }
            }
        }
    }
    // SAFETY: forward the untouched parameters to the next procedure.
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}
