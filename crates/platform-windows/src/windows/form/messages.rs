//! The messages of the form window and of the pane in it.

use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_3DFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetSysColor,
    GetSysColorBrush, HDC, SetBkColor, SetTextColor,
};
use windows_sys::Win32::UI::Shell::HDROP;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowLongPtrW, GetWindowRect, IsWindow, MINMAXINFO, PostMessageW,
    SetWindowLongPtrW, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLOREDIT,
    WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES,
    WM_GETMINMAXINFO, WM_HSCROLL, WM_INITDIALOG, WM_MOUSEWHEEL, WM_NCDESTROY, WM_NOTIFY, WM_SIZE,
    WM_SYSCOLORCHANGE, WM_TIMER, WM_VSCROLL,
};

use super::WM_MAIL;
use super::controls::Control;
use super::dark;
use super::rows::Kind;
use super::session::{OWNER_TIMER, ROWS, Session, WM_SELECTION};
use super::steps::dropped_files;
use crate::system_contrast_colors;

const DWLP_MSGRESULT: i32 = 0;
const DWLP_USER: i32 = (2 * size_of::<isize>()) as i32;

/// Windows has changed the fonts of the window.
const WM_FONTS: u32 = WM_MAIL + 2;

/// The least window sizes in dialog units, without the frame.
const MIN_PAGES: [i32; 2] = [290, 170];
const MIN_ONE: [i32; 2] = [220, 160];
const MIN_BRIEF: [i32; 2] = [300, 150];
const MIN_STEPS: [i32; 2] = [400, 230];

impl Session<'_> {
    fn least_size(&self, info: &mut MINMAXINFO) {
        let dialog = self.dialog.get();
        if dialog.is_null() {
            return;
        }
        let ruler = self.ruler();
        let [width, height] = {
            let form = self.form.borrow();
            if form.brief().is_some() {
                MIN_BRIEF
            } else if form.assistant.is_some() {
                MIN_STEPS
            } else if form.pages.len() > 1 {
                MIN_PAGES
            } else {
                MIN_ONE
            }
        };
        let mut window = RECT::default();
        let mut client = RECT::default();
        // SAFETY: Reads two rectangles of this thread's window.
        unsafe {
            GetWindowRect(dialog, &raw mut window);
            GetClientRect(dialog, &raw mut client);
        }
        info.ptMinTrackSize.x = ruler.x(width) + window.right - window.left - client.right;
        info.ptMinTrackSize.y = ruler.y(height) + window.bottom - window.top - client.bottom;
    }

    /// Color the line of explanation and the text of an empty list, and
    /// everything in a dark window. The answer is the brush behind the text,
    /// or zero for the usual colors.
    fn colors(&self, message: u32, dc: HDC, control: Control) -> isize {
        let rows = self.rows();
        let explains = control == self.steps.status.get()
            || rows
                .controls
                .iter()
                .any(|row| row.detail == control || explains(&row.kind, control));
        let is_wrong = rows.controls.iter().any(|row| match &row.kind {
            Kind::Password(password) => password.line == control && password.differs(),
            _ => false,
        });
        let empty = rows.tables().any(|(_, table)| table.empty == control);
        if self.dark.get() {
            let field = empty || matches!(message, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX);
            return dark::paint(
                dc,
                if is_wrong {
                    dark::WRONG
                } else if explains || empty {
                    dark::MUTED
                } else {
                    dark::TEXT
                },
                if field { dark::FIELD } else { dark::BACK },
            );
        }
        let (text, back) = if explains {
            (COLOR_BTNTEXT, COLOR_3DFACE)
        } else if empty {
            (COLOR_WINDOWTEXT, COLOR_WINDOW)
        } else {
            return 0;
        };
        // A contrast theme keeps its gray for controls that are off.
        let text = if system_contrast_colors().is_some() {
            text
        } else {
            COLOR_GRAYTEXT
        };
        let wrong = (is_wrong && system_contrast_colors().is_none()).then_some(dark::WRONG_LIGHT);
        // SAFETY: The DC belongs to this paint. System brushes are shared.
        unsafe {
            SetTextColor(dc, wrong.unwrap_or(GetSysColor(text)));
            SetBkColor(dc, GetSysColor(back));
            GetSysColorBrush(back) as isize
        }
    }
}

/// Whether `control` is a line that explains a part of the row.
fn explains(kind: &Kind, control: Control) -> bool {
    match kind {
        Kind::Radio { options, .. } => options.iter().any(|(_, detail)| *detail == control),
        Kind::Scale { value, ends, .. } => *value == control || ends.contains(&control),
        Kind::Password(password) => password.line == control,
        _ => false,
    }
}

/// The session that `window` belongs to, from its first message on.
///
/// # Safety
///
/// `window`, `message` and `lparam` must come from a procedure of this module.
unsafe fn session<'a>(window: HWND, message: u32, lparam: LPARAM) -> Option<&'a Session<'a>> {
    // SAFETY: `create` passes the session to both dialogs. It outlives them,
    // and they forget it with their last message.
    unsafe {
        if message == WM_INITDIALOG {
            SetWindowLongPtrW(window, DWLP_USER, lparam);
        }
        let session = GetWindowLongPtrW(window, DWLP_USER) as *const Session<'a>;
        if message == WM_NCDESTROY {
            SetWindowLongPtrW(window, DWLP_USER, 0);
        }
        session.as_ref()
    }
}

/// The control, its ID and its notification code in a `WM_COMMAND`.
fn report(wparam: WPARAM, lparam: LPARAM) -> (Control, usize, u32) {
    let code = ((wparam >> 16) & 0xffff) as u32;
    (Control(lparam as HWND), wparam & 0xffff, code)
}

/// Answer a report of a control in `dialog`.
///
/// # Safety
///
/// `lparam` must be that of a `WM_NOTIFY` message to `dialog`.
unsafe fn answer(session: &Session<'_>, dialog: HWND, lparam: LPARAM) -> isize {
    // SAFETY: The caller vouches for `lparam`. The answer goes where the
    // dialog manager looks for it.
    unsafe {
        let Some(answer) = session.notice(lparam) else {
            return 0;
        };
        SetWindowLongPtrW(dialog, DWLP_MSGRESULT, answer);
    }
    1
}

pub(super) unsafe extern "system" fn frame_proc(
    dialog: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    // SAFETY: Windows passes the arguments of the dialog's own message.
    let Some(session) = (unsafe { session(dialog, message, lparam) }) else {
        return 0;
    };
    match message {
        WM_COMMAND => {
            let (control, id, code) = report(wparam, lparam);
            session.command(control, id, code);
        }
        WM_MAIL => session.read_mail(),
        WM_SELECTION => {
            session.flush_page();
            session.flush_selections();
        }
        WM_NOTIFY if lparam != 0 => {
            // SAFETY: As for the pane.
            return unsafe { answer(session, dialog, lparam) };
        }
        WM_TIMER if wparam == OWNER_TIMER => {
            // SAFETY: Checks a handle.
            if unsafe { IsWindow(session.owner) } == 0 {
                session.close();
            } else {
                session.follow_appearance();
                session.release();
            }
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT
        | WM_CTLCOLORLISTBOX => {
            return session.colors(message, wparam as HDC, Control(lparam as HWND));
        }
        WM_SIZE => session.arrange(),
        WM_GETMINMAXINFO if lparam != 0 => {
            // SAFETY: The message points to this structure.
            session.least_size(unsafe { &mut *(lparam as *mut MINMAXINFO) });
        }
        WM_DPICHANGED => {
            // The dialog manager changes the size and the fonts after this.
            // SAFETY: Posts a message without parameters.
            unsafe { PostMessageW(dialog, WM_FONTS, 0, 0) };
            return 0;
        }
        WM_FONTS => {
            let _quiet = session.quiet();
            session.set_fonts();
            session.arrange();
        }
        WM_SYSCOLORCHANGE => {
            session.follow_colors();
            return 0;
        }
        WM_DROPFILES => {
            // SAFETY: This message comes with the files, which this ends.
            session.files_dropped(unsafe { dropped_files(wparam as HDROP) });
        }
        WM_CLOSE => session.close(),
        WM_DESTROY => {
            session.gone();
            return 0;
        }
        WM_NCDESTROY => {
            session.dialog.set(null_mut());
            session.pane.set(null_mut());
            return 0;
        }
        // No control takes the focus yet, so the dialog manager must not
        // choose one: `open` does.
        _ => return 0,
    }
    1
}

pub(super) unsafe extern "system" fn pane_proc(
    pane: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    // SAFETY: Windows passes the arguments of the dialog's own message.
    let Some(session) = (unsafe { session(pane, message, lparam) }) else {
        return 0;
    };
    match message {
        WM_COMMAND => {
            let (control, id, code) = report(wparam, lparam);
            if id >= ROWS {
                session.command(control, id, code);
            }
        }
        WM_NOTIFY if lparam != 0 => {
            // SAFETY: `lparam` is that of this WM_NOTIFY.
            return unsafe { answer(session, pane, lparam) };
        }
        WM_VSCROLL => session.scroll_by_bar((wparam & 0xffff) as i32),
        // A slider reports to its parent as a scroll bar does.
        WM_HSCROLL => session.slide(Control(lparam as HWND)),
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xffff) as u16;
            session.scroll_by_wheel(i32::from(delta.cast_signed()));
        }
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT
        | WM_CTLCOLORLISTBOX => {
            return session.colors(message, wparam as HDC, Control(lparam as HWND));
        }
        // A field with several lines sends this when it gets Escape.
        WM_CLOSE => {}
        _ => return 0,
    }
    1
}
