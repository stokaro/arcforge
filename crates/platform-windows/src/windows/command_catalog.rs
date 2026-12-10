//! An owned, read-only command catalog composed of standard Windows controls.

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, DialogBoxIndirectParamW, ES_MULTILINE, ES_READONLY, EndDialog, GetDlgItem,
    IDCANCEL, IDOK, IsWindow, SendMessageW, SetWindowTextW, WM_CLOSE, WM_COMMAND, WM_INITDIALOG,
    WS_EX_CLIENTEDGE, WS_TABSTOP, WS_VSCROLL,
};

use super::dialog_template::Template;
use crate::OwnerWindow;

const CATALOG_TEXT: u16 = 100;
const TEXT_UNAVAILABLE: isize = -2;

pub fn show_command_catalog(
    owner: OwnerWindow,
    title: &str,
    summary: &str,
    entries: &str,
) -> Result<(), String> {
    let owner = owner as HWND;
    // SAFETY: this validates the window handle passed by the desktop shell.
    if owner.is_null() || unsafe { IsWindow(owner) } == 0 {
        return Err("the archive window is unavailable".into());
    }
    let template = catalog_dialog(title, summary);
    let text: Vec<u16> = entries
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: the aligned template, the live owner and the terminated UTF-16
    // text meet the dialog API contract. WM_INITDIALOG reads text synchronously.
    let result = unsafe {
        DialogBoxIndirectParamW(
            null_mut(),
            template.words().as_ptr().cast(),
            owner,
            Some(dialog_proc),
            text.as_ptr() as LPARAM,
        )
    };
    match result {
        -1 => Err(std::io::Error::last_os_error().to_string()),
        TEXT_UNAVAILABLE => Err("the command catalog text is unavailable".into()),
        _ => Ok(()),
    }
}

fn catalog_dialog(title: &str, summary: &str) -> Template {
    let mut template = Template::new(title, [360, 248], 3);
    template.item(0x82, u16::MAX, [10, 10, 340, 12], 0, 0, summary);
    template.item(
        0x81,
        CATALOG_TEXT,
        [10, 28, 340, 185],
        WS_TABSTOP | WS_VSCROLL | ES_MULTILINE as u32 | ES_READONLY as u32,
        WS_EX_CLIENTEDGE,
        "",
    );
    template.item(
        0x80,
        IDOK as u16,
        [290, 223, 60, 15],
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        0,
        "Close",
    );
    template
}

unsafe extern "system" fn dialog_proc(
    dialog: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    let button = (wparam & 0xffff) as i32;
    // SAFETY: only the dialog manager invokes this procedure. The controls
    // belong to this dialog and the UTF-16 pointer is valid during initialization.
    unsafe {
        if message == WM_INITDIALOG {
            let edit = GetDlgItem(dialog, i32::from(CATALOG_TEXT));
            if lparam == 0 || SetWindowTextW(edit, lparam as *const u16) == 0 {
                EndDialog(dialog, TEXT_UNAVAILABLE);
                return 1;
            }
            SetFocus(edit);
            SendMessageW(edit, EM_SETSEL, 0, 0);
            // The dialog already focused the edit. The default focus route
            // selects the whole contents of a newly focused edit control.
            return 0;
        }
        if message == WM_CLOSE || (message == WM_COMMAND && (button == IDOK || button == IDCANCEL))
        {
            EndDialog(dialog, IDOK as isize);
            return 1;
        }
    }
    0
}
