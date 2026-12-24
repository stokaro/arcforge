//! Owned, virtualized Win32 review of files already at the extraction destination.

use std::cell::Cell;
use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, TryRecvError};

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::Controls::{
    ICC_LISTVIEW_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, LVCF_TEXT, LVCF_WIDTH,
    LVCOLUMNW, LVIF_TEXT, LVIS_FOCUSED, LVIS_SELECTED, LVITEMW, LVM_GETNEXTITEM, LVM_INSERTCOLUMNW,
    LVM_REDRAWITEMS, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMCOUNT, LVM_SETITEMSTATE,
    LVN_GETDISPINFOW, LVN_ITEMCHANGED, LVNI_SELECTED, LVS_EX_FULLROWSELECT, LVS_EX_LABELTIP,
    LVS_NOSORTHEADER, LVS_OWNERDATA, LVS_REPORT, LVS_SHOWSELALWAYS, LVS_SINGLESEL, NMHDR,
    NMLISTVIEW, NMLVDISPINFOW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, BS_DEFPUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_GETDROPPEDSTATE, CB_GETITEMDATA,
    CB_RESETCONTENT, CB_SETCURSEL, CB_SETITEMDATA, CBN_CLOSEUP, CBN_DROPDOWN, CBN_SELCHANGE,
    CBN_SELENDCANCEL, CBN_SELENDOK, CBS_DROPDOWNLIST, DialogBoxIndirectParamW, ES_AUTOVSCROLL,
    ES_MULTILINE, ES_READONLY, EndDialog, GW_OWNER, GetDlgItem, GetWindow, GetWindowLongPtrW,
    IDCANCEL, IDOK, IsWindow, MapDialogRect, SendMessageW, SetTimer, SetWindowLongPtrW,
    SetWindowTextW, WM_CLOSE, WM_COMMAND, WM_INITDIALOG, WM_NOTIFY, WM_TIMER, WS_EX_CLIENTEDGE,
    WS_TABSTOP, WS_VSCROLL,
};

use super::dialog_template::Template;
use crate::OwnerWindow;

const DWLP_USER: i32 = (2 * size_of::<isize>()) as i32;
const UPDATE_TIMER: usize = 1;
const HEADING: u16 = 100;
const DESTINATION: u16 = 101;
const SUMMARY: u16 = 102;
const NOTICE: u16 = 103;
const LIST: u16 = 104;
pub(super) const ROW_ACTION: u16 = 106;
pub(super) const BULK_ACTION: u16 = 108;
pub(super) const APPLY: u16 = 109;
const BACK: u16 = 110;
const NOTICE_LABEL: u16 = 111;
const SS_NOPREFIX: u32 = crate::password_dialog::SS_NOPREFIX;
const SS_PATHELLIPSIS: u32 = 0x8000;
const SS_ENDELLIPSIS: u32 = 0x4000;

#[derive(Clone, Copy)]
pub struct ExtractionConflictChoice {
    pub key: u8,
    pub label: &'static str,
}

pub struct ExtractionConflictRow {
    pub path: String,
    /// Why the item needs a choice.
    pub reason: &'static str,
    pub allowed: Vec<ExtractionConflictChoice>,
    pub choice: Option<ExtractionConflictChoice>,
}

pub struct ExtractionConflictForm {
    pub heading: String,
    pub destination: String,
    pub summary: String,
    pub notice: String,
    pub count: usize,
    pub row: Box<dyn Fn(usize) -> Option<ExtractionConflictRow> + Send>,
    pub bulk_choices: Vec<ExtractionConflictChoice>,
    pub update: ExtractionConflictUpdate,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ExtractionConflictUpdate {
    pub revision: u64,
    pub chosen: usize,
    pub can_continue: bool,
    pub action: &'static str,
}

pub enum ExtractionConflictChange {
    Choose { row: usize, key: u8 },
    ApplyToAll(u8),
}

pub enum ExtractionConflictEvent {
    Opened {
        window: OwnerWindow,
        owner: OwnerWindow,
    },
    Edited {
        revision: u64,
        change: ExtractionConflictChange,
    },
}

#[derive(Clone, Copy, Default)]
pub enum ExtractionConflictExit {
    #[default]
    Cancel,
    Back,
    Continue,
}

struct Session<'a> {
    form: ExtractionConflictForm,
    shown: Cell<ExtractionConflictUpdate>,
    pending: PendingActions,
    updates: Receiver<ExtractionConflictUpdate>,
    notify: &'a dyn Fn(ExtractionConflictEvent) -> bool,
    exit: Cell<ExtractionConflictExit>,
    /// The entry of the list for all items when it was opened.
    bulk_before: Cell<isize>,
}

#[derive(Default)]
struct PendingActions {
    requested: Cell<u64>,
    continue_on: Cell<Option<u64>>,
}

impl PendingActions {
    fn record_edit(&self) -> u64 {
        let revision = self.requested.get().wrapping_add(1);
        self.requested.set(revision);
        revision
    }

    fn defer_continue(&self) {
        self.continue_on.set(Some(self.requested.get()));
    }

    fn accepts_continue(&self, update: ExtractionConflictUpdate) -> bool {
        self.continue_on.take() == Some(update.revision) && update.can_continue
    }
}

/// Run the modal dialog on its worker thread. Closing the update channel
/// dismisses a review that is no longer current in the workspace.
pub fn show_extraction_conflicts(
    owner: OwnerWindow,
    form: ExtractionConflictForm,
    updates: Receiver<ExtractionConflictUpdate>,
    notify: impl Fn(ExtractionConflictEvent) -> bool,
) -> Result<ExtractionConflictExit, String> {
    let owner = owner as HWND;
    // SAFETY: Only test the supplied window handle and register a system control
    // class before passing an aligned template to the synchronous dialog loop.
    unsafe {
        if owner.is_null() || IsWindow(owner) == 0 {
            return Err("the archive window is unavailable".into());
        }
        let classes = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        };
        if InitCommonControlsEx(&classes) == 0 {
            return Err("Windows could not register the conflict list control".into());
        }
        let template = conflict_template();
        let state = Session {
            shown: Cell::new(form.update),
            pending: PendingActions {
                requested: Cell::new(form.update.revision),
                ..PendingActions::default()
            },
            form,
            updates,
            notify: &notify,
            exit: Cell::default(),
            bulk_before: Cell::default(),
        };
        // The template, callback, and state remain live on this thread until
        // DialogBoxIndirectParamW returns.
        match DialogBoxIndirectParamW(
            null_mut(),
            template.words().as_ptr().cast(),
            owner,
            Some(dialog_proc),
            (&raw const state) as LPARAM,
        ) {
            -1 => Err(std::io::Error::last_os_error().to_string()),
            -2 => Err("Windows could not initialize the extraction conflict review".into()),
            _ => Ok(state.exit.get()),
        }
    }
}

unsafe extern "system" fn dialog_proc(
    dialog: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    // SAFETY: The dialog manager provides this window and its Session pointer.
    // The controls and notifications below belong to this dialog only.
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
                if !initialize(dialog, state) {
                    EndDialog(dialog, -2);
                }
                super::form::dark_dialog::dress(dialog);
                // Initialization put keyboard focus on the list.
                0
            }
            WM_NOTIFY => {
                list_notification(dialog, state, lparam);
                0
            }
            WM_COMMAND => {
                command(dialog, state, wparam);
                1
            }
            WM_TIMER if wparam == UPDATE_TIMER => {
                refresh(dialog, state);
                1
            }
            WM_CLOSE => {
                EndDialog(dialog, 0);
                1
            }
            _ => 0,
        }
    }
}

unsafe fn initialize(dialog: HWND, state: &Session<'_>) -> bool {
    // SAFETY: Control IDs belong to the template. The list copies the column
    // text and selection structure before the synchronous messages return.
    unsafe {
        let form = &state.form;
        set_text(control(dialog, HEADING), &form.heading);
        set_text(control(dialog, DESTINATION), &form.destination);
        set_text(control(dialog, NOTICE), &form.notice.replace('\n', "\r\n"));
        let list = control(dialog, LIST);
        let style = LVS_EX_FULLROWSELECT | LVS_EX_LABELTIP;
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            style as usize,
            style as LPARAM,
        );
        for (index, (heading, width)) in [("Path", 183), ("Reason", 85), ("Action", 97)]
            .into_iter()
            .enumerate()
        {
            let mut extent = windows_sys::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: 0,
            };
            if MapDialogRect(dialog, &raw mut extent) == 0 {
                return false;
            }
            let mut heading = wide(heading);
            let mut column = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH,
                cx: extent.right,
                pszText: heading.as_mut_ptr(),
                ..Default::default()
            };
            if SendMessageW(list, LVM_INSERTCOLUMNW, index, (&raw mut column) as LPARAM) == -1 {
                return false;
            }
        }
        if SendMessageW(list, LVM_SETITEMCOUNT, form.count, 0) == 0 {
            return false;
        }
        let bulk = control(dialog, BULK_ACTION);
        populate_choices(bulk, "Choose an action", &form.bulk_choices, None);
        EnableWindow(bulk, i32::from(!form.bulk_choices.is_empty()));
        EnableWindow(control(dialog, APPLY), 0);
        if form.count > 0 {
            let item = LVITEMW {
                state: LVIS_SELECTED | LVIS_FOCUSED,
                stateMask: LVIS_SELECTED | LVIS_FOCUSED,
                ..Default::default()
            };
            SendMessageW(list, LVM_SETITEMSTATE, 0, (&raw const item) as LPARAM);
        }
        show_selected_row(dialog, state);
        show_progress(dialog, state);
        SetFocus(if form.count == 0 {
            control(dialog, BACK)
        } else {
            list
        });
        SetTimer(dialog, UPDATE_TIMER, 30, None) != 0
            && (state.notify)(ExtractionConflictEvent::Opened {
                window: dialog as OwnerWindow,
                owner: GetWindow(dialog, GW_OWNER) as OwnerWindow,
            })
    }
}

unsafe fn list_notification(dialog: HWND, state: &Session<'_>, lparam: LPARAM) {
    // SAFETY: WM_NOTIFY provides an NMHDR. Only the matching control and
    // notification codes are interpreted as their documented larger types.
    unsafe {
        let Some(header) = (lparam as *const NMHDR).as_ref() else {
            return;
        };
        if header.idFrom != usize::from(LIST) {
            return;
        }
        match header.code {
            LVN_GETDISPINFOW => {
                let info = &mut *(lparam as *mut NMLVDISPINFOW);
                let item = &mut info.item;
                if item.mask & LVIF_TEXT == 0 || item.pszText.is_null() || item.cchTextMax <= 0 {
                    return;
                }
                let row = usize::try_from(item.iItem)
                    .ok()
                    .and_then(|row| (state.form.row)(row));
                let text = row.as_ref().map_or("", |row| match item.iSubItem {
                    0 => &row.path,
                    1 => row.reason,
                    2 => row.choice.map_or("Choose an action", |choice| choice.label),
                    _ => "",
                });
                let capacity = usize::try_from(item.cchTextMax).unwrap_or_default();
                let buffer = std::slice::from_raw_parts_mut(item.pszText, capacity);
                let mut len = 0;
                for ch in text.chars() {
                    let end = len + ch.len_utf16();
                    if end >= capacity {
                        break;
                    }
                    ch.encode_utf16(&mut buffer[len..end]);
                    len = end;
                }
                buffer[len] = 0;
            }
            LVN_ITEMCHANGED => {
                let change = &*(lparam as *const NMLISTVIEW);
                if (change.uNewState ^ change.uOldState) & LVIS_SELECTED != 0 {
                    show_selected_row(dialog, state);
                }
            }
            _ => {}
        }
    }
}

unsafe fn command(dialog: HWND, state: &Session<'_>, wparam: WPARAM) {
    let id = (wparam & 0xffff) as u16;
    let notification = ((wparam >> 16) & 0xffff) as u32;
    // SAFETY: Only use the declared controls and their documented messages.
    unsafe {
        match (id, notification) {
            (id, BN_CLICKED) if i32::from(id) == IDCANCEL => {
                EndDialog(dialog, 0);
            }
            (BACK, BN_CLICKED) => finish(dialog, state, ExtractionConflictExit::Back),
            (id, BN_CLICKED) if i32::from(id) == IDOK => {
                if state.pending.requested.get() != state.shown.get().revision {
                    state.pending.defer_continue();
                } else if state.shown.get().can_continue {
                    finish(dialog, state, ExtractionConflictExit::Continue);
                }
            }
            (ROW_ACTION, CBN_SELCHANGE | CBN_SELENDOK) => {
                // A collapsed combo changes directly via arrow keys. Commit an
                // open dropdown only when the user confirms its selection.
                let combo = control(dialog, ROW_ACTION);
                if (notification == CBN_SELENDOK
                    || SendMessageW(combo, CB_GETDROPPEDSTATE, 0, 0) == 0)
                    && let (Some(row), Some(key)) = (selected_row(dialog), choice_key(combo))
                {
                    post(dialog, state, ExtractionConflictChange::Choose { row, key });
                }
            }
            // A canceled list keeps the highlighted entry in the closed box.
            // Show what applies again, also when an update arrived while the
            // list was open. A confirmed choice waits for its own update.
            (ROW_ACTION, CBN_CLOSEUP)
                if state.pending.requested.get() == state.shown.get().revision =>
            {
                show_selected_row(dialog, state);
            }
            (BULK_ACTION, CBN_DROPDOWN) => {
                let combo = control(dialog, BULK_ACTION);
                state
                    .bulk_before
                    .set(SendMessageW(combo, CB_GETCURSEL, 0, 0));
            }
            (BULK_ACTION, CBN_SELENDCANCEL) => {
                let combo = control(dialog, BULK_ACTION);
                SendMessageW(combo, CB_SETCURSEL, state.bulk_before.get() as usize, 0);
            }
            (BULK_ACTION, CBN_SELCHANGE | CBN_SELENDOK) => {
                if notification == CBN_SELENDOK
                    || SendMessageW(control(dialog, BULK_ACTION), CB_GETDROPPEDSTATE, 0, 0) == 0
                {
                    let available = choice_key(control(dialog, BULK_ACTION)).is_some();
                    EnableWindow(control(dialog, APPLY), i32::from(available));
                }
            }
            (APPLY, BN_CLICKED) => {
                let combo = control(dialog, BULK_ACTION);
                if let Some(key) = choice_key(combo) {
                    post(dialog, state, ExtractionConflictChange::ApplyToAll(key));
                    SendMessageW(combo, CB_SETCURSEL, 0, 0);
                    // Do not disable the focus owner when Apply was pressed.
                    SetFocus(combo);
                    EnableWindow(control(dialog, APPLY), 0);
                }
            }
            _ => {}
        }
    }
}

unsafe fn post(dialog: HWND, state: &Session<'_>, change: ExtractionConflictChange) {
    let revision = state.pending.record_edit();
    // SAFETY: A disconnected workspace cannot receive the result. Close the
    // current dialog and let Windows release its owner.
    unsafe {
        if !(state.notify)(ExtractionConflictEvent::Edited { revision, change }) {
            EndDialog(dialog, 0);
        }
    }
}

unsafe fn refresh(dialog: HWND, state: &Session<'_>) {
    // SAFETY: This timer belongs to the current modal dialog. All control
    // updates run on the same thread, without Rust borrows across callbacks.
    unsafe {
        let mut latest = None;
        loop {
            match state.updates.try_recv() {
                Ok(update) => latest = Some(update),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    EndDialog(dialog, 0);
                    return;
                }
            }
        }
        if let Some(update) =
            latest.filter(|update| update.revision == state.pending.requested.get())
        {
            state.shown.set(update);
            if state.pending.accepts_continue(update) {
                finish(dialog, state, ExtractionConflictExit::Continue);
                return;
            }
            if state.form.count > 0 {
                SendMessageW(
                    control(dialog, LIST),
                    LVM_REDRAWITEMS,
                    0,
                    (state.form.count - 1) as LPARAM,
                );
            }
            if SendMessageW(control(dialog, ROW_ACTION), CB_GETDROPPEDSTATE, 0, 0) == 0 {
                show_selected_row(dialog, state);
            }
            show_progress(dialog, state);
        }
    }
}

unsafe fn show_progress(dialog: HWND, state: &Session<'_>) {
    let update = state.shown.get();
    // SAFETY: Set text and state only on existing template controls.
    unsafe {
        let summary = format!(
            "{} · {} of {} chosen",
            state.form.summary, update.chosen, state.form.count
        );
        set_text(control(dialog, SUMMARY), &summary);
        let action = control(dialog, IDOK as u16);
        set_text(action, update.action);
        super::dialog_focus::enable(dialog, action, update.can_continue, control(dialog, LIST));
    }
}

unsafe fn show_selected_row(dialog: HWND, state: &Session<'_>) {
    // SAFETY: The list selection is queried on the owning thread, and the
    // combo copies each label before the command returns.
    unsafe {
        let combo = control(dialog, ROW_ACTION);
        let row = selected_row(dialog).and_then(|row| (state.form.row)(row));
        if let Some(row) = row {
            populate_choices(
                combo,
                "Choose an action",
                &row.allowed,
                row.choice.map(|choice| choice.key),
            );
            EnableWindow(combo, 1);
        } else {
            populate_choices(combo, "Select an item", &[], None);
            EnableWindow(combo, 0);
        }
    }
}

unsafe fn selected_row(dialog: HWND) -> Option<usize> {
    // SAFETY: -1 starts the documented selected-item search at the first row.
    usize::try_from(unsafe {
        SendMessageW(
            control(dialog, LIST),
            LVM_GETNEXTITEM,
            usize::MAX,
            LVNI_SELECTED as LPARAM,
        )
    })
    .ok()
}

unsafe fn populate_choices(
    combo: HWND,
    placeholder: &str,
    choices: &[ExtractionConflictChoice],
    selected: Option<u8>,
) {
    // SAFETY: The non-owner-drawn combo copies the UTF-16 strings. Item data
    // is an integer key, with the placeholder left with its zero item data.
    unsafe {
        SendMessageW(combo, CB_RESETCONTENT, 0, 0);
        // A placeholder is not a conflict decision. Once the model has a
        // choice, every selectable entry must represent an actual action.
        if selected.is_none() {
            SendMessageW(combo, CB_ADDSTRING, 0, wide(placeholder).as_ptr() as LPARAM);
        }
        let mut position = 0;
        for choice in choices {
            let index = SendMessageW(
                combo,
                CB_ADDSTRING,
                0,
                wide(choice.label).as_ptr() as LPARAM,
            );
            if let Ok(index) = usize::try_from(index) {
                SendMessageW(combo, CB_SETITEMDATA, index, LPARAM::from(choice.key) + 1);
                if selected == Some(choice.key) {
                    position = index;
                }
            }
        }
        SendMessageW(combo, CB_SETCURSEL, position, 0);
    }
}

unsafe fn choice_key(combo: HWND) -> Option<u8> {
    // SAFETY: The data is the integer key stored by populate_choices.
    unsafe {
        let selected = usize::try_from(SendMessageW(combo, CB_GETCURSEL, 0, 0)).ok()?;
        u8::try_from(SendMessageW(combo, CB_GETITEMDATA, selected, 0) - 1).ok()
    }
}

unsafe fn finish(dialog: HWND, state: &Session<'_>, exit: ExtractionConflictExit) {
    state.exit.set(exit);
    // SAFETY: End the current synchronous modal session on its own thread.
    unsafe { EndDialog(dialog, 0) };
}

fn control(dialog: HWND, id: u16) -> HWND {
    // SAFETY: GetDlgItem only looks up an ID in the live dialog template.
    unsafe { GetDlgItem(dialog, i32::from(id)) }
}

fn set_text(window: HWND, text: &str) {
    // SAFETY: SetWindowTextW consumes the nul-terminated string synchronously.
    unsafe { SetWindowTextW(window, wide(text).as_ptr()) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn conflict_template() -> Template {
    let mut template = Template::new("Items that need a choice", [386, 256], 14);
    for (id, rect, style) in [
        (HEADING, [10, 10, 366, 13], SS_ENDELLIPSIS),
        (DESTINATION, [10, 25, 366, 12], SS_PATHELLIPSIS),
        (SUMMARY, [10, 41, 366, 12], SS_ENDELLIPSIS),
    ] {
        template.item(0x82, id, rect, SS_NOPREFIX | style, 0, "");
    }
    template.item(0x82, NOTICE_LABEL, [10, 58, 48, 12], 0, 0, "Review &notes");
    template.item(
        0x81,
        NOTICE,
        [60, 55, 316, 23],
        ES_AUTOVSCROLL as u32 | ES_MULTILINE as u32 | ES_READONLY as u32 | WS_VSCROLL | WS_TABSTOP,
        WS_EX_CLIENTEDGE,
        "",
    );
    template.named_item(
        "SysListView32",
        LIST,
        [10, 81, 366, 103],
        LVS_REPORT
            | LVS_OWNERDATA
            | LVS_SINGLESEL
            | LVS_SHOWSELALWAYS
            | LVS_NOSORTHEADER
            | WS_TABSTOP,
    );
    let combo = CBS_DROPDOWNLIST as u32 | WS_TABSTOP | WS_VSCROLL;
    template.item(0x82, 105, [10, 194, 74, 12], 0, 0, "For selected &item");
    template.item(0x85, ROW_ACTION, [86, 191, 170, 83], combo, 0, "");
    template.item(0x82, 107, [10, 215, 74, 12], 0, 0, "For &all items");
    template.item(0x85, BULK_ACTION, [86, 212, 170, 83], combo, 0, "");
    template.item(
        0x80,
        APPLY,
        [266, 212, 66, 14],
        WS_TABSTOP,
        0,
        "Appl&y to all",
    );
    template.item(0x80, BACK, [10, 234, 58, 14], WS_TABSTOP, 0, "&Back");
    // Windows puts Cancel last. The template's order is also the Tab order.
    template.item(
        0x80,
        IDOK as u16,
        [246, 234, 64, 14],
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        0,
        "",
    );
    template.item(
        0x80,
        IDCANCEL as u16,
        [318, 234, 58, 14],
        WS_TABSTOP,
        0,
        "Cancel",
    );
    template
}

#[cfg(test)]
mod tests {
    use super::{ExtractionConflictUpdate, PendingActions};

    #[test]
    fn deferred_extract_requires_the_exact_choice_revision() {
        let actions = PendingActions::default();
        let first = actions.record_edit();
        actions.defer_continue();
        let first_update = ExtractionConflictUpdate {
            revision: first,
            chosen: 2,
            can_continue: true,
            action: "Extract",
        };
        assert!(actions.accepts_continue(first_update));
        assert!(!actions.accepts_continue(first_update));

        actions.record_edit();
        actions.defer_continue();
        let later_edit = actions.record_edit();
        let later_update = ExtractionConflictUpdate {
            revision: later_edit,
            ..first_update
        };
        assert!(!actions.accepts_continue(later_update));
        actions.defer_continue();
        assert!(!actions.accepts_continue(ExtractionConflictUpdate {
            can_continue: false,
            ..later_update
        }));
    }
}
