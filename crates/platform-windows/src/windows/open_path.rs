//! An owned Windows dialog with a native Unicode edit control.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::Controls::{EM_SETLIMITTEXT, EM_SETSEL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, DS_CENTER, DS_MODALFRAME, DS_SETFONT, DialogBoxIndirectParamW,
    EN_CHANGE, ES_AUTOHSCROLL, EndDialog, GetDlgItem, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowTextW, IDCANCEL, IDOK, IsWindow, SendMessageW, SetWindowLongPtrW, SetWindowTextW,
    WM_CLOSE, WM_COMMAND, WM_INITDIALOG, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_POPUP,
    WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use crate::{OpenPathAnswer, OwnerWindow};

// DWLP_USER follows the pointer-sized message result and dialog procedure.
const DWLP_USER: i32 = (2 * size_of::<isize>()) as i32;
const PATH_EDIT: i32 = 100;
const PATH_LIMIT: usize = 32_767;

/// Run the system dialog on a dialog thread. The calling window remains the
/// owner and Windows prevents it from taking input until the dialog ends.
pub fn open_path(owner: OwnerWindow, draft: &OsStr) -> Result<OpenPathAnswer, String> {
    let owner = owner as HWND;
    // SAFETY: this is an identity check on an HWND supplied by the shell.
    if owner.is_null() || unsafe { IsWindow(owner) } == 0 {
        return Err("the archive window is unavailable".into());
    }
    let template = Template::path_dialog();
    let mut state = Prompt {
        text: draft.encode_wide().take(PATH_LIMIT).chain([0]).collect(),
        answer: None,
    };
    // SAFETY: the aligned template is complete, the owner is a live HWND,
    // and both the template and state outlive the synchronous dialog proc.
    let result = unsafe {
        DialogBoxIndirectParamW(
            null_mut(),
            template.words.as_ptr().cast(),
            owner,
            Some(dialog_proc),
            (&raw mut state) as LPARAM,
        )
    };
    if result == -1 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    state
        .answer
        .ok_or_else(|| "the path dialog closed without an answer".into())
}

struct Prompt {
    text: Vec<u16>,
    answer: Option<OpenPathAnswer>,
}

unsafe extern "system" fn dialog_proc(
    dialog: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    // SAFETY: HWNDs and message parameters are local to this invocation.
    // DWLP_USER receives the caller-owned Prompt pointer at WM_INITDIALOG.
    // No Rust borrow of Prompt spans a reentrant dialog call.
    unsafe {
        if message == WM_INITDIALOG {
            if lparam == 0 {
                return 0;
            }
            SetWindowLongPtrW(dialog, DWLP_USER, lparam);
            let edit = GetDlgItem(dialog, PATH_EDIT);
            let text = (*(lparam as *const Prompt)).text.as_ptr();
            SendMessageW(edit, EM_SETLIMITTEXT, PATH_LIMIT, 0);
            SetWindowTextW(edit, text);
            update_open(dialog);
            SetFocus(edit);
            SendMessageW(edit, EM_SETSEL, 0, -1);
            // Returning false tells the dialog manager we set focus.
            return 0;
        }
        let button = (wparam & 0xffff) as i32;
        let notification = ((wparam >> 16) & 0xffff) as u32;
        if message == WM_COMMAND && button == PATH_EDIT && notification == EN_CHANGE {
            update_open(dialog);
            return 1;
        }
        if message != WM_CLOSE && !(message == WM_COMMAND && (button == IDOK || button == IDCANCEL))
        {
            return 0;
        }
        let state = GetWindowLongPtrW(dialog, DWLP_USER) as *mut Prompt;
        if state.is_null() {
            return 0;
        }
        let edit = GetDlgItem(dialog, PATH_EDIT);
        let mut text = vec![0_u16; PATH_LIMIT + 1];
        let count = GetWindowTextW(edit, text.as_mut_ptr(), text.len() as i32);
        let accepted = message == WM_COMMAND && button == IDOK;
        if accepted && count == 0 {
            return 1;
        }
        (*state).answer = Some(OpenPathAnswer {
            draft: OsString::from_wide(&text[..count.max(0) as usize]),
            accepted,
        });
        EndDialog(dialog, (if accepted { IDOK } else { IDCANCEL }) as isize);
        1
    }
}

unsafe fn update_open(dialog: HWND) {
    // SAFETY: both controls are defined by the template and belong to this dialog.
    unsafe {
        let has_path = GetWindowTextLengthW(GetDlgItem(dialog, PATH_EDIT)) > 0;
        EnableWindow(GetDlgItem(dialog, IDOK), i32::from(has_path));
    }
}

// The template starts on a DWORD boundary and each item is also aligned.
// Store UTF-16 words inside DWORD-aligned storage since Vec<u16> only
// guarantees WORD alignment. Win32 on both release targets is little-endian.
#[derive(Default)]
struct Template {
    words: Vec<u32>,
    high_word: bool,
}

impl Template {
    fn path_dialog() -> Self {
        let mut template = Self::default();
        template.dword(
            WS_POPUP
                | WS_CAPTION
                | WS_SYSMENU
                | DS_CENTER as u32
                | DS_MODALFRAME as u32
                | DS_SETFONT as u32,
        );
        template.dword(0);
        // Item count, position and dimensions in dialog units, then no menu
        // and the standard dialog class.
        template.push_words(&[4, 0, 0, 290, 76, 0, 0]);
        template.string("Open Archive by Path");
        template.push_word(9);
        template.string("Segoe UI");
        template.item(0x82, u16::MAX, [10, 10, 270, 10], 0, 0, "Archive &path");
        template.item(
            0x81,
            PATH_EDIT as u16,
            [10, 23, 270, 15],
            WS_TABSTOP | ES_AUTOHSCROLL as u32,
            WS_EX_CLIENTEDGE,
            "",
        );
        template.item(
            0x80,
            IDOK as u16,
            [167, 51, 54, 15],
            WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            0,
            "Open",
        );
        template.item(
            0x80,
            IDCANCEL as u16,
            [226, 51, 54, 15],
            WS_TABSTOP | BS_PUSHBUTTON as u32,
            0,
            "Cancel",
        );
        template
    }

    fn item(&mut self, class: u16, id: u16, rect: [u16; 4], style: u32, extended: u32, text: &str) {
        if self.high_word {
            self.push_word(0);
        }
        self.dword(WS_CHILD | WS_VISIBLE | style);
        self.dword(extended);
        self.push_words(&rect);
        self.push_words(&[id, u16::MAX, class]);
        self.string(text);
        self.push_word(0);
    }

    fn dword(&mut self, value: u32) {
        self.push_word(value as u16);
        self.push_word((value >> 16) as u16);
    }

    fn push_words(&mut self, words: &[u16]) {
        for &word in words {
            self.push_word(word);
        }
    }

    fn push_word(&mut self, word: u16) {
        if self.high_word {
            if let Some(last) = self.words.last_mut() {
                *last |= u32::from(word) << 16;
            }
        } else {
            self.words.push(u32::from(word));
        }
        self.high_word = !self.high_word;
    }

    fn string(&mut self, text: &str) {
        for word in text.encode_utf16().chain([0]) {
            self.push_word(word);
        }
    }
}
