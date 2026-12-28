//! Owned Win32 extraction options. The workspace validates each edited draft.

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, TryRecvError};

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED, EM_SETLIMITTEXT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, CB_ADDSTRING,
    CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CBN_SELCHANGE, CBS_DROPDOWNLIST,
    DialogBoxIndirectParamW, EN_CHANGE, ES_AUTOHSCROLL, EndDialog, GW_OWNER, GetDlgItem, GetWindow,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, IDCANCEL, IDOK, IsWindow, SW_HIDE,
    SW_SHOWNA, SendMessageW, SetTimer, SetWindowLongPtrW, SetWindowTextW, ShowWindow, WM_CLOSE,
    WM_COMMAND, WM_INITDIALOG, WM_TIMER, WS_EX_CLIENTEDGE, WS_TABSTOP, WS_VSCROLL,
};

use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, MapDialogRect, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetWindowPos,
};

use super::dialog_template::Template;
use crate::OwnerWindow;

// Win32 STATIC styles. The path style preserves the final path component.
const SS_NOPREFIX: u32 = crate::password_dialog::SS_NOPREFIX;
const SS_PATHELLIPSIS: u32 = 0x8000;

const DWLP_USER: i32 = (2 * size_of::<isize>()) as i32;
const HEADING: u16 = 100;
const SCOPE: u16 = 101;
const DESTINATION: u16 = 102;
const CHOOSE: u16 = 103;
const PLACEMENT: u16 = 104;
pub(super) const NAME: u16 = 105;
const FLATTEN: u16 = 106;
const SKIP_EMPTY: u16 = 107;
const POLICY_LABELS: [u16; 2] = [108, 110];
const POLICIES: [u16; 2] = [109, 111];
const NOTE: u16 = 112;
const LIMITS_TOGGLE: u16 = 113;
const LIMITS: u16 = 114;
const OPTIONS: u16 = 115;
const SCOPE_LABEL: u16 = 116;
const EDIT_LIMIT: usize = 32_767;
const UPDATE_TIMER: usize = 1;
const FOOTER_Y: u16 = 221;
const BOTTOM: u16 = 22;
const COLLAPSED_HEIGHT: u16 = FOOTER_Y + BOTTOM;
const FOOTER_BUTTONS: [(u16, u16); 2] = [(IDOK as u16, 213), (IDCANCEL as u16, 276)];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractionPolicyControl {
    pub key: usize,
    pub label: &'static str,
    pub choices: Vec<&'static str>,
    pub selected: usize,
}

/// A snapshot of the form after the workspace has applied `revision` edits.
/// Display paths are strings, and the workspace retains the actual path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExtractionForm {
    pub expanded: bool,
    pub revision: u64,
    pub heading: String,
    pub destination: String,
    pub destination_name: String,
    pub selected: usize,
    pub total: usize,
    pub all: bool,
    pub new_folder: bool,
    pub folder_name: String,
    pub flatten: bool,
    pub skip_empty: bool,
    pub policies: Vec<ExtractionPolicyControl>,
    pub note: String,
    pub limits: String,
    pub action: &'static str,
    pub can_continue: bool,
}

pub enum ExtractionFormChange {
    Options(bool),
    All(bool),
    NewFolder(bool),
    FolderName(String),
    Flatten(bool),
    SkipEmpty(bool),
    Policy { key: usize, choice: usize },
}

pub enum ExtractionFormEvent {
    Opened {
        window: OwnerWindow,
        owner: OwnerWindow,
    },
    Edited {
        revision: u64,
        change: ExtractionFormChange,
    },
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ExtractionFormExit {
    #[default]
    Cancel,
    ChooseDestination,
    Continue,
}

struct Session<'a> {
    shown: RefCell<ExtractionForm>,
    requested: Cell<u64>,
    updating: Cell<bool>,
    updates: Receiver<ExtractionForm>,
    notify: &'a dyn Fn(ExtractionFormEvent) -> bool,
    exit: Cell<ExtractionFormExit>,
    exit_after_validation: Cell<Option<ExtractionFormExit>>,
}

/// Run on a dialog thread. The answer becomes available after Windows closes
/// the dialog and restores its owner. Dropping the update sender dismisses it.
pub fn show_extraction_form(
    owner: OwnerWindow,
    initial: ExtractionForm,
    updates: Receiver<ExtractionForm>,
    notify: impl Fn(ExtractionFormEvent) -> bool,
) -> Result<ExtractionFormExit, String> {
    let owner = owner as HWND;
    // SAFETY: Validate the native handle before asking Windows to own the dialog.
    if owner.is_null() || unsafe { IsWindow(owner) } == 0 {
        return Err("the archive window is unavailable".into());
    }
    let template = extraction_template();
    let state = Session {
        requested: Cell::new(initial.revision),
        shown: RefCell::new(initial),
        updating: Cell::new(false),
        updates,
        notify: &notify,
        exit: Cell::new(ExtractionFormExit::Cancel),
        exit_after_validation: Cell::new(None),
    };
    // SAFETY: The aligned template and session outlive the synchronous Win32
    // dialog loop. The callback and session belong to this dialog thread only.
    let result = unsafe {
        DialogBoxIndirectParamW(
            null_mut(),
            template.words().as_ptr().cast(),
            owner,
            Some(dialog_proc),
            (&raw const state) as LPARAM,
        )
    };
    match result {
        -1 => Err(std::io::Error::last_os_error().to_string()),
        -2 => Err("Windows could not initialize the extraction form".into()),
        _ => Ok(state.exit.get()),
    }
}

unsafe extern "system" fn dialog_proc(
    dialog: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    // SAFETY: The dialog manager supplies the HWND and gives this proc the
    // live Session pointer at initialization. When programmatic updates cause
    // synchronous control messages, `updating` guards the shared form state.
    unsafe {
        if message == WM_INITDIALOG {
            SetWindowLongPtrW(dialog, DWLP_USER, lparam);
        }
        let Some(state) = (GetWindowLongPtrW(dialog, DWLP_USER) as *const Session<'_>).as_ref()
        else {
            return 0;
        };
        if state.updating.get() {
            return 0;
        }
        match message {
            WM_INITDIALOG => {
                SendMessageW(control(dialog, NAME), EM_SETLIMITTEXT, EDIT_LIMIT, 0);
                ShowWindow(control(dialog, LIMITS), SW_HIDE);
                render(dialog, state, None, &state.shown.borrow());
                super::form::dark_dialog::dress(dialog);
                let ready = SetTimer(dialog, UPDATE_TIMER, 30, None) != 0
                    && (state.notify)(ExtractionFormEvent::Opened {
                        window: dialog as OwnerWindow,
                        owner: GetWindow(dialog, GW_OWNER) as OwnerWindow,
                    });
                if !ready {
                    EndDialog(dialog, -2);
                }
                1
            }
            WM_TIMER if wparam == UPDATE_TIMER => {
                // Edits can outpace a repaint. A snapshot for any older edit
                // must leave the current input and default button alone.
                let mut latest = None;
                loop {
                    match state.updates.try_recv() {
                        Ok(form) => latest = Some(form),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => {
                            EndDialog(dialog, 0);
                            return 1;
                        }
                    }
                }
                if let Some(form) = latest.filter(|form| form.revision == state.requested.get()) {
                    let old = state.shown.replace(form);
                    if let Some(exit) = state.exit_after_validation.take()
                        && finish_if_allowed(dialog, state, exit)
                    {
                        return 1;
                    }
                    render(dialog, state, Some(&old), &state.shown.borrow());
                }
                1
            }
            WM_COMMAND => command(dialog, state, wparam),
            WM_CLOSE => {
                EndDialog(dialog, 0);
                1
            }
            _ => 0,
        }
    }
}

unsafe fn command(dialog: HWND, state: &Session<'_>, wparam: WPARAM) -> isize {
    let id = (wparam & 0xffff) as u16;
    let notification = ((wparam >> 16) & 0xffff) as u32;
    // SAFETY: IDs and message meanings belong to the controls defined below.
    // The RefCell borrows are read-only and never span a call that updates UI.
    unsafe {
        if notification == BN_CLICKED {
            let exit = match i32::from(id) {
                IDCANCEL => Some(ExtractionFormExit::Cancel),
                IDOK => Some(ExtractionFormExit::Continue),
                _ if id == CHOOSE => Some(ExtractionFormExit::ChooseDestination),
                _ => None,
            };
            if let Some(exit) = exit {
                if exit != ExtractionFormExit::Cancel
                    && state.requested.get() != state.shown.borrow().revision
                {
                    // Enter can follow a paste before the workspace's answer.
                    // Retain that intent only for this exact input revision.
                    state.exit_after_validation.set(Some(exit));
                } else {
                    finish_if_allowed(dialog, state, exit);
                }
                return 1;
            }
            if id == LIMITS_TOGGLE {
                size_options(dialog, &state.shown.borrow());
                return 1;
            }
        }

        let change = match (id, notification) {
            (OPTIONS, BN_CLICKED) => Some(ExtractionFormChange::Options(
                !state.shown.borrow().expanded,
            )),
            (SCOPE, CBN_SELCHANGE) => chosen(dialog, id).map(|choice| {
                ExtractionFormChange::All(choice == usize::from(state.shown.borrow().selected > 0))
            }),
            (PLACEMENT, CBN_SELCHANGE) => {
                chosen(dialog, id).map(|choice| ExtractionFormChange::NewFolder(choice == 1))
            }
            (NAME, EN_CHANGE) => Some(ExtractionFormChange::FolderName(edit_text(dialog))),
            (FLATTEN, BN_CLICKED) => Some(ExtractionFormChange::Flatten(checked(dialog, id))),
            (SKIP_EMPTY, BN_CLICKED) => Some(ExtractionFormChange::SkipEmpty(checked(dialog, id))),
            (id, CBN_SELCHANGE) => {
                let form = state.shown.borrow();
                POLICIES
                    .iter()
                    .position(|&control| control == id)
                    .and_then(|slot| form.policies.get(slot))
                    .zip(chosen(dialog, id))
                    .map(|(policy, choice)| ExtractionFormChange::Policy {
                        key: policy.key,
                        choice,
                    })
            }
            _ => None,
        };
        let Some(change) = change else { return 0 };
        let revision = state.requested.get().wrapping_add(1);
        state.requested.set(revision);
        state.exit_after_validation.set(None);
        // Keep Return usable while validation is pending. The command can
        // close the native form only after the workspace approves this edit.
        EnableWindow(control(dialog, IDOK as u16), 1);
        if !(state.notify)(ExtractionFormEvent::Edited { revision, change }) {
            EndDialog(dialog, 0);
        }
        1
    }
}

fn finish_if_allowed(dialog: HWND, state: &Session<'_>, exit: ExtractionFormExit) -> bool {
    if exit == ExtractionFormExit::Continue && !state.shown.borrow().can_continue {
        return false;
    }
    state.exit.set(exit);
    // SAFETY: This is the live, owned modal dialog on its own message thread.
    unsafe { EndDialog(dialog, 0) };
    true
}

unsafe fn render(
    dialog: HWND,
    state: &Session<'_>,
    old: Option<&ExtractionForm>,
    form: &ExtractionForm,
) {
    state.updating.set(true);
    // SAFETY: All HWNDs are dialog children. Native messages copy their short
    // string inputs synchronously. Programmatic edit notifications are ignored.
    unsafe {
        if old.is_none_or(|old| old.expanded != form.expanded) {
            set_text(
                dialog,
                OPTIONS,
                if form.expanded {
                    "&Fewer options"
                } else {
                    "&More options"
                },
            );
            let show = if form.expanded { SW_SHOWNA } else { SW_HIDE };
            for id in [SCOPE_LABEL, SCOPE, FLATTEN, SKIP_EMPTY, LIMITS_TOGGLE] {
                ShowWindow(control(dialog, id), show);
            }
            if !form.expanded {
                set_checked(dialog, LIMITS_TOGGLE, false);
            }
        }
        if old.is_none_or(|old| {
            old.expanded != form.expanded || old.policies.len() != form.policies.len()
        }) {
            size_options(dialog, form);
        }
        set_text(dialog, HEADING, &form.heading);
        set_text(dialog, DESTINATION, &form.destination);
        if old.is_none_or(|old| old.selected != form.selected || old.total != form.total) {
            let selected = format!("Selected ({})", form.selected);
            let all = format!("All entries ({})", form.total);
            let choices = [selected.as_str(), all.as_str()];
            replace_choices(dialog, SCOPE, &choices[usize::from(form.selected == 0)..]);
        }
        if old.is_none_or(|old| old.destination_name != form.destination_name) {
            let directly = format!("Directly in “{}”", form.destination_name);
            replace_choices(dialog, PLACEMENT, &[&directly, "In a new folder"]);
        }
        select(dialog, SCOPE, usize::from(form.all && form.selected > 0));
        select(dialog, PLACEMENT, usize::from(form.new_folder));
        if edit_text(dialog) != form.folder_name {
            set_text(dialog, NAME, &form.folder_name);
        }
        EnableWindow(control(dialog, NAME), i32::from(form.new_folder));
        set_checked(dialog, FLATTEN, form.flatten);
        set_checked(dialog, SKIP_EMPTY, form.skip_empty);
        EnableWindow(control(dialog, SKIP_EMPTY), i32::from(!form.flatten));
        for (slot, (label, combo)) in POLICY_LABELS.into_iter().zip(POLICIES).enumerate() {
            let policy = form.policies.get(slot);
            let show = if form.expanded && policy.is_some() {
                SW_SHOWNA
            } else {
                SW_HIDE
            };
            ShowWindow(control(dialog, label), show);
            ShowWindow(control(dialog, combo), show);
            if let Some(policy) = policy {
                set_text(dialog, label, policy.label);
                if old
                    .and_then(|old| old.policies.get(slot))
                    .is_none_or(|old| old.choices != policy.choices)
                {
                    replace_choices(dialog, combo, &policy.choices);
                }
                select(dialog, combo, policy.selected);
            }
        }
        set_text(dialog, NOTE, &form.note);
        set_text(dialog, LIMITS, &form.limits);
        set_text(dialog, IDOK as u16, form.action);
        super::dialog_focus::enable(
            dialog,
            control(dialog, IDOK as u16),
            form.can_continue,
            // The name is usually what the workspace refused.
            control(
                dialog,
                if form.new_folder {
                    NAME
                } else {
                    IDCANCEL as u16
                },
            ),
        );
    }
    state.updating.set(false);
}

fn control(dialog: HWND, id: u16) -> HWND {
    // SAFETY: This looks up a child of the live dialog supplied by the proc.
    unsafe { GetDlgItem(dialog, i32::from(id)) }
}

fn set_text(dialog: HWND, id: u16, text: &str) {
    let text = super::wide(text);
    // SAFETY: The control copies this NUL-terminated string before returning.
    unsafe { SetWindowTextW(control(dialog, id), text.as_ptr()) };
}

fn edit_text(dialog: HWND) -> String {
    let edit = control(dialog, NAME);
    // SAFETY: The edit is owned by this thread. Stay within the input bound,
    // allocate a terminator, and pass the actual length of that buffer.
    unsafe {
        let length = (GetWindowTextLengthW(edit).max(0) as usize).min(EDIT_LIMIT);
        let mut text = vec![0_u16; length + 1];
        let count = GetWindowTextW(edit, text.as_mut_ptr(), text.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&text[..count])
    }
}

fn replace_choices(dialog: HWND, id: u16, choices: &[&str]) {
    let combo = control(dialog, id);
    // SAFETY: The template defines a native combo with string storage. ADDSTRING
    // copies the temporary buffer during each call.
    unsafe {
        SendMessageW(combo, CB_RESETCONTENT, 0, 0);
        for choice in choices {
            let text = super::wide(choice);
            SendMessageW(combo, CB_ADDSTRING, 0, text.as_ptr() as LPARAM);
        }
    }
}

fn select(dialog: HWND, id: u16, choice: usize) {
    // SAFETY: The caller selects an index in the combo's current options.
    unsafe { SendMessageW(control(dialog, id), CB_SETCURSEL, choice, 0) };
}

fn chosen(dialog: HWND, id: u16) -> Option<usize> {
    // SAFETY: The result is a zero-based list index or CB_ERR.
    usize::try_from(unsafe { SendMessageW(control(dialog, id), CB_GETCURSEL, 0, 0) }).ok()
}

fn checked(dialog: HWND, id: u16) -> bool {
    // SAFETY: The control is the native check box defined in the template.
    (unsafe { SendMessageW(control(dialog, id), BM_GETCHECK, 0, 0) }) == BST_CHECKED as isize
}

fn set_checked(dialog: HWND, id: u16, value: bool) {
    let checked = if value { BST_CHECKED } else { BST_UNCHECKED };
    // SAFETY: This is a two-state native check box. The state carries no pointer.
    unsafe { SendMessageW(control(dialog, id), BM_SETCHECK, checked as usize, 0) };
}

#[derive(Debug)]
struct OptionsLayout {
    note: u16,
    toggle: u16,
    limits: u16,
    footer: u16,
}

fn options_layout(expanded: bool, policies: usize, show_limits: bool) -> OptionsLayout {
    // All coordinates are dialog units. A platform or archive without a
    // policy does not need a blank row for its missing pop-up.
    let note = if expanded {
        135 + 18 * policies.min(POLICIES.len()) as u16
    } else {
        84
    };
    let toggle = note + 34;
    let limits = toggle + 14;
    let footer = if !expanded {
        note + 36
    } else if show_limits {
        limits + 32
    } else {
        toggle + 16
    };
    OptionsLayout {
        note,
        toggle,
        limits,
        footer,
    }
}

fn size_options(dialog: HWND, form: &ExtractionForm) {
    let details = form.expanded && checked(dialog, LIMITS_TOGGLE);
    let layout = options_layout(form.expanded, form.policies.len(), details);
    // SAFETY: All handles belong to this dialog on the callback thread.
    // Use the template's font and absolute client height. Repeated changes
    // must not accumulate rounding errors or move the footer into a control.
    unsafe {
        let mut frame = RECT::default();
        let mut client = RECT::default();
        let mut size = RECT {
            bottom: i32::from(layout.footer + BOTTOM),
            ..RECT::default()
        };
        if GetWindowRect(dialog, &mut frame) == 0
            || GetClientRect(dialog, &mut client) == 0
            || MapDialogRect(dialog, &mut size) == 0
        {
            return;
        }
        let positions = [
            (NOTE, 9, layout.note),
            (LIMITS_TOGGLE, 9, layout.toggle),
            (LIMITS, 19, layout.limits),
            (OPTIONS, 9, layout.footer),
        ]
        .into_iter()
        .chain(FOOTER_BUTTONS.map(|(id, x)| (id, x, layout.footer)));
        for (id, x, y) in positions {
            let mut area = RECT {
                left: i32::from(x),
                top: i32::from(y),
                ..RECT::default()
            };
            if MapDialogRect(dialog, &mut area) != 0 {
                SetWindowPos(
                    control(dialog, id),
                    null_mut(),
                    area.left,
                    area.top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        SetWindowPos(
            dialog,
            null_mut(),
            0,
            0,
            frame.right - frame.left,
            frame.bottom - frame.top - client.bottom + size.bottom,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        ShowWindow(
            control(dialog, LIMITS),
            if details { SW_SHOWNA } else { SW_HIDE },
        );
    }
}

fn extraction_template() -> Template {
    let mut template = Template::new("Extract archive", [342, COLLAPSED_HEIGHT], 22);
    template.item(0x82, HEADING, [9, 8, 324, 13], SS_NOPREFIX, 0, "");
    let combo = WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32;
    template.item(0x82, u16::MAX, [9, 29, 90, 12], 0, 0, "Destination");
    template.item(
        0x82,
        DESTINATION,
        [103, 29, 164, 12],
        SS_NOPREFIX | SS_PATHELLIPSIS,
        0,
        "",
    );
    template.item(0x80, CHOOSE, [271, 26, 62, 14], WS_TABSTOP, 0, "&Choose…");
    template.item(0x82, u16::MAX, [9, 49, 90, 12], 0, 0, "&Placement");
    template.item(0x85, PLACEMENT, [103, 46, 230, 110], combo, 0, "");
    template.item(0x82, u16::MAX, [9, 69, 90, 12], 0, 0, "Folder &name");
    template.item(
        0x81,
        NAME,
        [103, 66, 230, 14],
        WS_TABSTOP | ES_AUTOHSCROLL as u32,
        WS_EX_CLIENTEDGE,
        "",
    );
    template.item(0x82, SCOPE_LABEL, [9, 89, 90, 12], 0, 0, "&Scope");
    template.item(0x85, SCOPE, [103, 86, 230, 110], combo, 0, "");
    let check = WS_TABSTOP | BS_AUTOCHECKBOX as u32;
    template.item(
        0x80,
        FLATTEN,
        [103, 104, 230, 12],
        check,
        0,
        "Leave out the archive’s &folders",
    );
    template.item(
        0x80,
        SKIP_EMPTY,
        [103, 119, 230, 12],
        check,
        0,
        "Leave out &empty folders",
    );
    for ((label, id), y) in POLICY_LABELS.into_iter().zip(POLICIES).zip([134, 152]) {
        template.item(0x82, label, [9, y + 3, 90, 12], 0, 0, "");
        template.item(0x85, id, [103, y, 230, 110], combo, 0, "");
    }
    template.item(0x82, NOTE, [9, 171, 324, 31], SS_NOPREFIX, 0, "");
    template.item(
        0x80,
        LIMITS_TOGGLE,
        [9, 205, 200, 12],
        check,
        0,
        "Show extraction &limits",
    );
    template.item(0x82, LIMITS, [19, 219, 314, 28], SS_NOPREFIX, 0, "");
    template.item(
        0x80,
        OPTIONS,
        [9, FOOTER_Y, 94, 14],
        WS_TABSTOP,
        0,
        "&More options",
    );
    template.item(
        0x80,
        IDOK as u16,
        [FOOTER_BUTTONS[0].1, FOOTER_Y, 57, 14],
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        0,
        "Continue…",
    );
    template.item(
        0x80,
        IDCANCEL as u16,
        [FOOTER_BUTTONS[1].1, FOOTER_Y, 57, 14],
        WS_TABSTOP,
        0,
        "Cancel",
    );
    template
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_limits_and_actions_never_share_a_row() {
        let brief = options_layout(false, 2, true);
        assert!(brief.note > 80 && brief.footer > brief.note + 31);
        for count in 0..=2 {
            let plain = options_layout(true, count, false);
            let limits = options_layout(true, count, true);
            assert!(plain.note >= 135 + count as u16 * 18);
            assert!(plain.toggle > plain.note + 31);
            assert!(plain.footer > plain.toggle + 12);
            assert!(limits.limits > limits.toggle + 12);
            assert!(limits.footer > limits.limits + 28);
            assert_eq!(plain.footer + 30, limits.footer);
        }
        assert_eq!(options_layout(true, 2, false).footer, FOOTER_Y);
    }
}
