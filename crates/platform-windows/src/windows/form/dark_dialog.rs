//! The dark appearance of the dialogs that are made from a template: Open by
//! Path, the options, conflicts and progress of an extraction, and the
//! passwords. They use the controls and colors of the form windows.

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::UI::Controls::{
    CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_NOTIFYITEMDRAW, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
    NMLVCUSTOMDRAW,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, BS_TYPEMASK, GetClassNameW, WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLOREDIT,
    WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_NCDESTROY, WM_NOTIFY,
};

use super::controls::{BUTTON, Control, LIST_VIEW};
use super::dark;

/// Make `dialog` dark when ArcForge is. Call this while the dialog starts,
/// once it has its controls. It keeps its look until it closes.
pub(in crate::windows) fn dress(dialog: HWND) {
    if !dark::is_on() {
        return;
    }
    dark::set_caption(dialog, true);
    for control in Control(dialog).children() {
        dark::dress(control, true);
    }
    // SAFETY: The procedure keeps no state and goes with its window, which
    // belongs to this thread.
    unsafe { SetWindowSubclass(dialog, Some(dialog_proc), 1, 0) };
}

/// Answers for the dialog when its controls ask for colors.
unsafe extern "system" fn dialog_proc(
    dialog: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    match message {
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            return dark::paint(wparam as HDC, dark::TEXT, dark::BACK);
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            return dark::paint(wparam as HDC, dark::TEXT, dark::FIELD);
        }
        // SAFETY: Every such message points to an NMHDR.
        WM_NOTIFY if unsafe { (*(lparam as *const NMHDR)).code } == NM_CUSTOMDRAW => {
            // SAFETY: This code comes with an NMCUSTOMDRAW.
            if let Some(answer) = unsafe { draw(lparam) } {
                return answer as LRESULT;
            }
        }
        // SAFETY: Takes this procedure off the window that goes away.
        WM_NCDESTROY => unsafe {
            RemoveWindowSubclass(dialog, Some(dialog_proc), id);
        },
        _ => {}
    }
    // SAFETY: Passes on the arguments of the window's own message.
    unsafe { DefSubclassProc(dialog, message, wparam, lparam) }
}

/// Draw what the dark theme leaves out of a check box or a list.
///
/// # Safety
///
/// `lparam` must be that of an `NM_CUSTOMDRAW` report.
unsafe fn draw(lparam: LPARAM) -> Option<u32> {
    // SAFETY: The report starts with an NMHDR, and the buffer has the stated
    // length.
    let (from, class) = unsafe {
        let from = (*(lparam as *const NMHDR)).hwndFrom;
        let mut name = [0_u16; 32];
        let length = GetClassNameW(from, name.as_mut_ptr(), name.len() as i32);
        let length = usize::try_from(length).unwrap_or(0);
        (Control(from), String::from_utf16_lossy(&name[..length]))
    };
    if class.eq_ignore_ascii_case(BUTTON)
        && from.style() & BS_TYPEMASK as u32 == BS_AUTOCHECKBOX as u32
    {
        // SAFETY: A button sends an NMCUSTOMDRAW.
        return Some(dark::draw_check_box(from, unsafe {
            &*(lparam as *const NMCUSTOMDRAW)
        }));
    }
    if class.eq_ignore_ascii_case(LIST_VIEW) {
        // SAFETY: A list sends an NMLVCUSTOMDRAW.
        let draw = unsafe { &mut *(lparam as *mut NMLVCUSTOMDRAW) };
        if draw.nmcd.dwDrawStage == CDDS_PREPAINT {
            return Some(CDRF_NOTIFYITEMDRAW);
        }
        dark::color_row(from, draw);
        return Some(CDRF_DODEFAULT);
    }
    None
}
