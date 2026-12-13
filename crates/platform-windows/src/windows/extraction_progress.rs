//! Owned Windows extraction progress using the system progress-bar control.

use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, TryRecvError};

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::Controls::{
    ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx, PBM_SETMARQUEE, PBM_SETPOS,
    PBM_SETRANGE32, PBS_MARQUEE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, DialogBoxIndirectParamW, EndDialog, GWL_STYLE, GetDlgItem, GetWindowLongPtrW,
    IDCANCEL, IsWindow, SW_HIDE, SW_SHOWNA, SendMessageW, SetTimer, SetWindowLongPtrW,
    SetWindowTextW, ShowWindow, WM_CLOSE, WM_COMMAND, WM_INITDIALOG, WM_TIMER, WS_TABSTOP,
};

#[cfg(feature = "native-capture")]
use windows_sys::Win32::UI::WindowsAndMessaging::{GW_OWNER, GetWindow};

use super::dialog_template::Template;
use crate::OwnerWindow;

const DWLP_USER: i32 = (2 * size_of::<isize>()) as i32;
const UPDATE_TIMER: usize = 1;
const HEADING: u16 = 100;
const DESTINATION: u16 = 101;
pub(super) const PHASE: u16 = 102;
pub(super) const PROGRESS: u16 = 103;
const COUNTS: u16 = 104;
const ITEM: u16 = 105;
const NOTICE: u16 = 106;
pub(super) const BACKGROUND: u16 = 107;
const SS_NOPREFIX: u32 = crate::password_dialog::SS_NOPREFIX;
const SS_PATHELLIPSIS: u32 = 0x8000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractionProgressForm {
    pub heading: &'static str,
    pub destination: String,
    pub phase: &'static str,
    pub fraction: Option<u16>,
    pub counts: Option<String>,
    pub item: Option<String>,
    pub notice: &'static str,
    pub can_cancel: bool,
    pub can_background: bool,
}

pub enum ExtractionProgressEvent {
    Cancel,
    Background,
    #[cfg(feature = "native-capture")]
    Opened {
        window: OwnerWindow,
        owner: OwnerWindow,
    },
}

struct Session<'a> {
    initial: ExtractionProgressForm,
    updates: Receiver<ExtractionProgressForm>,
    notify: &'a dyn Fn(ExtractionProgressEvent) -> bool,
    request_sent: Cell<bool>,
    marquee: Cell<bool>,
}

/// The Cancel button requests that the worker stop. The workspace closes the
/// dialog only after the stage changes or returns an extraction result.
pub fn show_extraction_progress(
    owner: OwnerWindow,
    initial: ExtractionProgressForm,
    updates: Receiver<ExtractionProgressForm>,
    notify: impl Fn(ExtractionProgressEvent) -> bool,
) -> Result<(), String> {
    let owner = owner as HWND;
    // SAFETY: Validate the handle and register a system control class before
    // entering the modal loop. The template and session outlive that call.
    unsafe {
        if owner.is_null() || IsWindow(owner) == 0 {
            return Err("the archive window is unavailable".into());
        }
        let classes = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        if InitCommonControlsEx(&classes) == 0 {
            return Err("Windows could not register the progress control".into());
        }
        let template = progress_template();
        let state = Session {
            initial,
            updates,
            notify: &notify,
            request_sent: Cell::new(false),
            marquee: Cell::new(false),
        };
        match DialogBoxIndirectParamW(
            null_mut(),
            template.words().as_ptr().cast(),
            owner,
            Some(dialog_proc),
            (&raw const state) as LPARAM,
        ) {
            -1 => Err(std::io::Error::last_os_error().to_string()),
            -2 => Err("Windows could not initialize the extraction progress dialog".into()),
            _ => Ok(()),
        }
    }
}

unsafe extern "system" fn dialog_proc(
    dialog: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    // SAFETY: The documented dialog messages provide the current window and
    // its live Session pointer. Progress controls are accessed on this thread.
    unsafe {
        if message == WM_INITDIALOG {
            SetWindowLongPtrW(dialog, DWLP_USER, lparam);
        }
        let Some(state) = (GetWindowLongPtrW(dialog, DWLP_USER) as *const Session<'_>).as_ref()
        else {
            return 0;
        };
        match message {
            WM_INITDIALOG => {
                let progress = control(dialog, PROGRESS);
                SendMessageW(progress, PBM_SETRANGE32, 0, 1000);
                render(dialog, state, &state.initial);
                super::form::dark_dialog::dress(dialog);
                let first = if state.initial.can_cancel {
                    IDCANCEL as u16
                } else {
                    PHASE
                };
                SetFocus(control(dialog, first));
                if SetTimer(dialog, UPDATE_TIMER, 30, None) == 0 {
                    EndDialog(dialog, -2);
                    return 0;
                }
                #[cfg(feature = "native-capture")]
                if !(state.notify)(ExtractionProgressEvent::Opened {
                    window: dialog as OwnerWindow,
                    owner: GetWindow(dialog, GW_OWNER) as OwnerWindow,
                }) {
                    EndDialog(dialog, 0);
                }
                0
            }
            WM_COMMAND
                if (wparam & 0xffff) == IDCANCEL as WPARAM
                    && ((wparam >> 16) & 0xffff) == BN_CLICKED as WPARAM =>
            {
                request_action(
                    dialog,
                    state,
                    IDCANCEL as u16,
                    ExtractionProgressEvent::Cancel,
                );
                1
            }
            WM_COMMAND
                if (wparam & 0xffff) == WPARAM::from(BACKGROUND)
                    && ((wparam >> 16) & 0xffff) == BN_CLICKED as WPARAM =>
            {
                request_action(
                    dialog,
                    state,
                    BACKGROUND,
                    ExtractionProgressEvent::Background,
                );
                1
            }
            WM_CLOSE => {
                request_action(
                    dialog,
                    state,
                    IDCANCEL as u16,
                    ExtractionProgressEvent::Cancel,
                );
                1
            }
            WM_TIMER if wparam == UPDATE_TIMER => {
                let mut latest = None;
                loop {
                    match state.updates.try_recv() {
                        Ok(view) => latest = Some(view),
                        Err(TryRecvError::Disconnected) => {
                            EndDialog(dialog, 0);
                            return 1;
                        }
                        Err(TryRecvError::Empty) => break,
                    }
                }
                if let Some(view) = latest {
                    render(dialog, state, &view);
                }
                1
            }
            _ => 0,
        }
    }
}

unsafe fn request_action(
    dialog: HWND,
    state: &Session<'_>,
    button_id: u16,
    action: ExtractionProgressEvent,
) {
    // SAFETY: Both actions belong to this dialog on its own thread. The
    // callback posts a request while the dialog continues pumping updates.
    unsafe {
        if IsWindowEnabled(control(dialog, button_id)) == 0 || state.request_sent.replace(true) {
            return;
        }
        allow_background(dialog, false);
        allow_cancel(dialog, false);
        if !(state.notify)(action) {
            EndDialog(dialog, 0);
        }
    }
}

unsafe fn render(dialog: HWND, state: &Session<'_>, view: &ExtractionProgressForm) {
    for (id, value) in [
        (HEADING, view.heading),
        (DESTINATION, &view.destination),
        (PHASE, view.phase),
        (COUNTS, view.counts.as_deref().unwrap_or_default()),
        (ITEM, view.item.as_deref().unwrap_or_default()),
        (NOTICE, view.notice),
    ] {
        let text: Vec<u16> = value.encode_utf16().chain([0]).collect();
        // SAFETY: The native control consumes the terminated text before returning.
        unsafe { SetWindowTextW(control(dialog, id), text.as_ptr()) };
    }
    // SAFETY: The template owns this Windows progress bar. Change its
    // marquee mode before setting any determinate position.
    unsafe {
        let bar = control(dialog, PROGRESS);
        let marquee = view.fraction.is_none();
        if state.marquee.replace(marquee) != marquee {
            if !marquee {
                SendMessageW(bar, PBM_SETMARQUEE, 0, 0);
            }
            let style = GetWindowLongPtrW(bar, GWL_STYLE);
            let mode = PBS_MARQUEE as isize;
            let style = if marquee { style | mode } else { style & !mode };
            SetWindowLongPtrW(bar, GWL_STYLE, style);
            if marquee {
                SendMessageW(bar, PBM_SETMARQUEE, 1, 0);
            }
        }
        if let Some(value) = view.fraction {
            SendMessageW(bar, PBM_SETPOS, WPARAM::from(value), 0);
        }
        let background = control(dialog, BACKGROUND);
        allow_background(dialog, view.can_background && !state.request_sent.get());
        ShowWindow(
            background,
            if view.can_background {
                SW_SHOWNA
            } else {
                SW_HIDE
            },
        );
        allow_cancel(dialog, view.can_cancel && !state.request_sent.get());
    }
}

/// If neither action is available the phase line keeps focus and context.
unsafe fn allow_cancel(dialog: HWND, allow: bool) {
    let cancel = control(dialog, IDCANCEL as u16);
    let phase = control(dialog, PHASE);
    // SAFETY: The controls belong to this dialog, and this is its thread.
    unsafe {
        super::dialog_focus::enable(dialog, cancel, allow, phase);
        if allow && GetFocus() == phase {
            SetFocus(cancel);
        }
    }
}

unsafe fn allow_background(dialog: HWND, allow: bool) {
    // SAFETY: Both buttons are controls of the live dialog on its own thread.
    unsafe {
        super::dialog_focus::enable(
            dialog,
            control(dialog, BACKGROUND),
            allow,
            control(dialog, IDCANCEL as u16),
        );
    }
}

fn control(dialog: HWND, id: u16) -> HWND {
    // SAFETY: GetDlgItem looks up an ID in the live dialog template.
    unsafe { GetDlgItem(dialog, i32::from(id)) }
}

fn progress_template() -> Template {
    let mut template = Template::new("Extract archive", [310, 154], 9);
    for (id, rect, style) in [
        (HEADING, [10, 10, 290, 12], 0),
        (DESTINATION, [10, 26, 290, 12], SS_PATHELLIPSIS),
        (PHASE, [10, 46, 290, 12], 0),
        (COUNTS, [10, 76, 290, 12], 0),
        (ITEM, [10, 91, 290, 12], SS_PATHELLIPSIS),
        (NOTICE, [10, 108, 290, 20], 0),
    ] {
        template.item(0x82, id, rect, SS_NOPREFIX | style, 0, "");
    }
    template.named_item("msctls_progress32", PROGRESS, [10, 61, 290, 9], 0);
    template.item(
        0x80,
        BACKGROUND,
        [100, 132, 109, 14],
        WS_TABSTOP,
        0,
        "Continue in background",
    );
    template.item(
        0x80,
        IDCANCEL as u16,
        [215, 132, 85, 14],
        WS_TABSTOP,
        0,
        "Cancel extraction",
    );
    template
}
