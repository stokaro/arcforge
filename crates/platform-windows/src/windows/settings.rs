//! Settings window with system tabs, selection controls, and keyboard navigation.

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_3DFACE, COLOR_WINDOWTEXT, CreateCompatibleBitmap, CreateCompatibleDC, CreatePatternBrush,
    DeleteDC, DeleteObject, FillRect, GetDC, GetSysColor, GetSysColorBrush, HBITMAP, HBRUSH, HDC,
    LPtoDP, MapWindowPoints, ReleaseDC, SelectObject, SetBkMode, SetBrushOrgEx, SetTextColor,
    TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, CheckRadioButton, ICC_TAB_CLASSES, INITCOMMONCONTROLSEX,
    InitCommonControlsEx, NMHDR, TCIF_TEXT, TCITEMW, TCM_GETCURSEL, TCM_INSERTITEMW, TCM_SETCURSEL,
    TCN_SELCHANGE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON, BS_DEFPUSHBUTTON,
    CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE, CBS_DROPDOWNLIST,
    DialogBoxIndirectParamW, EndDialog, GetClientRect, GetDlgCtrlID, GetDlgItem, GetWindowLongPtrW,
    GetWindowRect, HWND_BOTTOM, IDCANCEL, IDOK, IsWindow, LB_ADDSTRING, LB_GETCURSEL,
    LB_RESETCONTENT, LB_SETCURSEL, LBN_SELCHANGE, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, MINMAXINFO,
    MapDialogRect, PRF_CLIENT, PRF_ERASEBKGND, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetWindowLongPtrW, SetWindowPos, SetWindowTextW,
    ShowWindow, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_GETMINMAXINFO, WM_INITDIALOG,
    WM_NOTIFY, WM_PRINTCLIENT, WM_SIZE, WM_SYSCOLORCHANGE, WM_THEMECHANGED, WS_CLIPSIBLINGS,
    WS_EX_CLIENTEDGE, WS_GROUP, WS_TABSTOP, WS_THICKFRAME, WS_VSCROLL,
};

use super::dialog_template::Template;
use crate::OwnerWindow;

const DWLP_USER: i32 = (2 * size_of::<isize>()) as i32;
const TABS: u16 = 100;
const ENCODING_LABEL: u16 = 101;
const ENCODING: u16 = 102;
const RECOVERY: u16 = 103;
const REVIEW: u16 = 104;
const COMMANDS: u16 = 105;
const RESET: u16 = 106;
const LABEL_MODES: u16 = 110;
const AUTOMATIC: u16 = 111;
const ICONS: u16 = 112;
const ICONS_AND_TEXT: u16 = 113;
const TEXT: u16 = 114;
const ORDER_LABEL: u16 = 115;
const ORDER: u16 = 116;
const SHOW_ITEM: u16 = 117;
const MOVE_UP: u16 = 118;
const MOVE_DOWN: u16 = 119;
const RESTORE: u16 = 120;

const GENERAL_CONTROLS: &[u16] = &[ENCODING_LABEL, ENCODING, RECOVERY, REVIEW, COMMANDS, RESET];
const TOOLBAR_CONTROLS: &[u16] = &[
    LABEL_MODES,
    AUTOMATIC,
    ICONS,
    ICONS_AND_TEXT,
    TEXT,
    ORDER_LABEL,
    ORDER,
    SHOW_ITEM,
    MOVE_UP,
    MOVE_DOWN,
    RESTORE,
];
/// Labels, check boxes and radio buttons on the tab pages. They fill their
/// rectangles with the tab body, as on a property sheet page.
const ON_PAGE_BODY: &[u16] = &[
    ENCODING_LABEL,
    RECOVERY,
    LABEL_MODES,
    AUTOMATIC,
    ICONS,
    ICONS_AND_TEXT,
    TEXT,
    ORDER_LABEL,
    SHOW_ITEM,
];
const SIZE: [u16; 2] = [296, 216];
const MIN_SIZE: [i32; 2] = [206, 177];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsLabelMode {
    #[default]
    Automatic,
    Icons,
    IconsAndText,
    Text,
}

impl SettingsLabelMode {
    fn control(self) -> u16 {
        match self {
            Self::Automatic => AUTOMATIC,
            Self::Icons => ICONS,
            Self::IconsAndText => ICONS_AND_TEXT,
            Self::Text => TEXT,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SettingsToolbarItem {
    /// Opaque key from the host, independent of the displayed order.
    pub key: usize,
    pub name: &'static str,
    pub visible: bool,
}

pub struct SettingsDialog<'a> {
    pub toolbar_page: bool,
    pub encoding_options: &'a [&'a str],
    pub encoding: usize,
    pub recovery: bool,
    pub can_choose_encoding: bool,
    pub labels: SettingsLabelMode,
    pub toolbar: &'a [SettingsToolbarItem],
    pub defaults: &'a [SettingsToolbarItem],
    pub selected_toolbar_key: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsToolbarChange {
    Labels(SettingsLabelMode),
    Show(usize, bool),
    Select(usize),
    Move { key: usize, earlier: bool },
    RestoreDefaults,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SettingsExit {
    #[default]
    Close,
    ReviewFilename {
        option: usize,
        recovery: bool,
    },
    CommandAvailability,
    ResetWorkspace,
}

struct State<'a> {
    spec: &'a SettingsDialog<'a>,
    notify: &'a dyn Fn(SettingsToolbarChange),
    items: RefCell<Vec<SettingsToolbarItem>>,
    answer: Cell<SettingsExit>,
    page: PageBody,
}

/// The tab control's body as it paints it, for the page controls that sit on
/// top of it. The controls are children of the dialog, whose default answer
/// to `WM_CTLCOLORSTATIC` is the dialog face. Built on first use, and again
/// after a resize or a theme or system color change.
#[derive(Default)]
struct PageBody {
    bitmap: Cell<HBITMAP>,
    brush: Cell<HBRUSH>,
}

impl PageBody {
    fn brush(&self, tabs: HWND) -> HBRUSH {
        if self.brush.get().is_null() {
            self.paint(tabs);
        }
        self.brush.get()
    }

    fn paint(&self, tabs: HWND) {
        let mut rect = RECT::default();
        // SAFETY: `tabs` is the dialog's tab control. The memory DC and
        // bitmap are released here or kept until `release`; the screen DC
        // is returned before the control paints into the memory DC.
        unsafe {
            if GetClientRect(tabs, &mut rect) == 0 || rect.right <= 0 || rect.bottom <= 0 {
                return;
            }
            let screen = GetDC(tabs);
            if screen.is_null() {
                return;
            }
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, rect.right, rect.bottom);
            ReleaseDC(tabs, screen);
            if memory.is_null() || bitmap.is_null() {
                if !memory.is_null() {
                    DeleteDC(memory);
                }
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                return;
            }
            let previous = SelectObject(memory, bitmap);
            FillRect(memory, &rect, GetSysColorBrush(COLOR_3DFACE));
            SendMessageW(
                tabs,
                WM_PRINTCLIENT,
                memory as WPARAM,
                (PRF_CLIENT | PRF_ERASEBKGND) as LPARAM,
            );
            SelectObject(memory, previous);
            DeleteDC(memory);
            let brush = CreatePatternBrush(bitmap);
            if brush.is_null() {
                DeleteObject(bitmap);
                return;
            }
            self.bitmap.set(bitmap);
            self.brush.set(brush);
        }
    }

    fn release(&self) {
        let brush = self.brush.replace(null_mut());
        let bitmap = self.bitmap.replace(null_mut());
        // SAFETY: Both objects were created by `paint`, are owned here, and
        // are not selected into any device context between paints.
        unsafe {
            if !brush.is_null() {
                DeleteObject(brush);
            }
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
        }
    }
}

impl Drop for PageBody {
    fn drop(&mut self) {
        self.release();
    }
}

/// Run the owned dialog. Live toolbar choices travel back to the host without
/// blocking this window. The final choice is returned once it is closed.
pub fn show_settings(
    owner: OwnerWindow,
    spec: &SettingsDialog<'_>,
    notify: impl Fn(SettingsToolbarChange),
) -> Result<SettingsExit, String> {
    let owner = owner as HWND;
    // SAFETY: Validate the window passed by the shell and load the common tab class.
    if owner.is_null() || unsafe { IsWindow(owner) } == 0 {
        return Err("the archive window is unavailable".into());
    }
    let controls = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_TAB_CLASSES,
    };
    if unsafe { InitCommonControlsEx(&controls) } == 0 {
        return Err("Windows could not load the Settings tab control".into());
    }
    let template = settings_template();
    let state = State {
        spec,
        notify: &notify,
        items: RefCell::new(spec.toolbar.to_vec()),
        answer: Cell::new(SettingsExit::Close),
        page: PageBody::default(),
    };
    // SAFETY: The aligned template and stack-owned state live through the
    // synchronous modal loop. The window callback runs on this thread only.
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
        -2 => Err("Windows could not initialize the Settings controls".into()),
        _ => Ok(state.answer.get()),
    }
}

fn settings_template() -> Template {
    let mut template = Template::with_style(
        "ArcForge Settings",
        SIZE,
        (GENERAL_CONTROLS.len() + TOOLBAR_CONTROLS.len() + 2) as u16,
        WS_THICKFRAME | WS_CLIPSIBLINGS,
    );
    template.named_item(
        "SysTabControl32",
        TABS,
        [8, 8, 280, 182],
        WS_TABSTOP | WS_CLIPSIBLINGS,
    );
    template.item(
        0x82,
        ENCODING_LABEL,
        [17, 34, 160, 12],
        0,
        0,
        "Archive filename &fallback",
    );
    template.item(
        0x85,
        ENCODING,
        [17, 50, 261, 120],
        WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
        0,
        "",
    );
    template.item(
        0x80,
        RECOVERY,
        [17, 72, 254, 14],
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        0,
        "Recovery: ignore filename metadata",
    );
    button(&mut template, REVIEW, [17, 90, 72, 15], "&Review…");
    button(
        &mut template,
        COMMANDS,
        [17, 113, 120, 15],
        "Command availability…",
    );
    button(
        &mut template,
        RESET,
        [17, 133, 120, 15],
        "Reset workspace settings…",
    );

    template.item(0x82, LABEL_MODES, [17, 34, 140, 11], 0, 0, "Button labels");
    for (id, x, y, label) in [
        (AUTOMATIC, 17, 48, "Automatic"),
        (ICONS, 102, 48, "Icons only"),
        (ICONS_AND_TEXT, 17, 62, "Icons and text"),
        (TEXT, 102, 62, "Text only"),
    ] {
        let navigation = if id == AUTOMATIC {
            WS_GROUP | WS_TABSTOP
        } else {
            0
        };
        template.item(
            0x80,
            id,
            [x, y, 81, 13],
            navigation | BS_AUTORADIOBUTTON as u32,
            0,
            label,
        );
    }
    template.item(
        0x82,
        ORDER_LABEL,
        [17, 79, 120, 11],
        WS_GROUP,
        0,
        "&Command order",
    );
    template.item(
        0x83,
        ORDER,
        [17, 92, 161, 87],
        WS_TABSTOP | WS_VSCROLL | LBS_NOTIFY as u32 | LBS_NOINTEGRALHEIGHT as u32,
        WS_EX_CLIENTEDGE,
        "",
    );
    template.item(
        0x80,
        SHOW_ITEM,
        [187, 92, 94, 14],
        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        0,
        "Show command",
    );
    button(&mut template, MOVE_UP, [187, 107, 94, 13], "Move up");
    button(&mut template, MOVE_DOWN, [187, 121, 94, 13], "Move down");
    button(
        &mut template,
        RESTORE,
        [187, 135, 94, 13],
        "Restore defaults",
    );
    template.item(
        0x80,
        IDOK as u16,
        [228, 194, 60, 15],
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        0,
        "Close",
    );
    template
}

fn button(template: &mut Template, id: u16, rect: [u16; 4], caption: &str) {
    template.item(0x80, id, rect, WS_TABSTOP, 0, caption);
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe extern "system" fn dialog_proc(
    dialog: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    // SAFETY: HWNDs and message pointers come from the dialog manager. The
    // modal owner retains State, and helpers release any borrow before sending
    // window messages that can reenter this callback.
    unsafe {
        if message == WM_INITDIALOG {
            if lparam == 0 {
                EndDialog(dialog, -2);
                return 1;
            }
            SetWindowLongPtrW(dialog, DWLP_USER, lparam);
            let state = &*(lparam as *const State<'_>);
            if !initialize(dialog, state) {
                EndDialog(dialog, -2);
                return 1;
            }
            let tabs = GetDlgItem(dialog, i32::from(TABS));
            SetFocus(tabs);
            return 0;
        }
        let state = GetWindowLongPtrW(dialog, DWLP_USER) as *const State<'_>;
        if state.is_null() {
            return 0;
        }
        let state = &*state;
        match message {
            WM_CLOSE => {
                EndDialog(dialog, 0);
                1
            }
            WM_COMMAND => command(dialog, state, wparam),
            WM_NOTIFY if lparam != 0 => {
                let header = &*(lparam as *const NMHDR);
                if header.idFrom == usize::from(TABS) && header.code == TCN_SELCHANGE {
                    let toolbar = SendMessageW(header.hwndFrom, TCM_GETCURSEL, 0, 0) == 1;
                    show_page(dialog, toolbar);
                    1
                } else {
                    0
                }
            }
            WM_SIZE => {
                resize(dialog);
                state.page.release();
                1
            }
            WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
                state.page.release();
                0
            }
            WM_CTLCOLORSTATIC => page_colors(dialog, state, wparam as HDC, lparam as HWND),
            WM_GETMINMAXINFO if lparam != 0 => {
                let info = &mut *(lparam as *mut MINMAXINFO);
                let mut window = RECT::default();
                let mut client = RECT::default();
                let mut min = RECT {
                    right: MIN_SIZE[0],
                    bottom: MIN_SIZE[1],
                    ..RECT::default()
                };
                if GetWindowRect(dialog, &mut window) != 0
                    && GetClientRect(dialog, &mut client) != 0
                    && MapDialogRect(dialog, &mut min) != 0
                {
                    info.ptMinTrackSize.x = min.right + window.right - window.left - client.right;
                    info.ptMinTrackSize.y = min.bottom + window.bottom - window.top - client.bottom;
                }
                1
            }
            _ => 0,
        }
    }
}

unsafe fn initialize(dialog: HWND, state: &State<'_>) -> bool {
    // SAFETY: Controls belong to this dialog. The messages copy terminated
    // strings synchronously before their local buffers are dropped.
    unsafe {
        let tabs = GetDlgItem(dialog, i32::from(TABS));
        let encoding = GetDlgItem(dialog, i32::from(ENCODING));
        let list = GetDlgItem(dialog, i32::from(ORDER));
        if tabs.is_null() || encoding.is_null() || list.is_null() {
            return false;
        }
        SetWindowPos(
            tabs,
            HWND_BOTTOM,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        for (index, label) in ["General", "Toolbar"].into_iter().enumerate() {
            let mut label = wide(label);
            let item = TCITEMW {
                mask: TCIF_TEXT,
                pszText: label.as_mut_ptr(),
                ..TCITEMW::default()
            };
            if SendMessageW(tabs, TCM_INSERTITEMW, index, (&raw const item) as LPARAM) == -1 {
                return false;
            }
        }
        for label in state.spec.encoding_options {
            if SendMessageW(encoding, CB_ADDSTRING, 0, wide(label).as_ptr() as LPARAM) < 0 {
                return false;
            }
        }
        SendMessageW(encoding, CB_SETCURSEL, state.spec.encoding, 0);
        set_checked(dialog, RECOVERY, state.spec.recovery);
        EnableWindow(encoding, i32::from(state.spec.can_choose_encoding));
        EnableWindow(
            GetDlgItem(dialog, i32::from(REVIEW)),
            i32::from(state.spec.can_choose_encoding),
        );
        update_recovery(dialog, state.spec.can_choose_encoding);
        CheckRadioButton(
            dialog,
            i32::from(AUTOMATIC),
            i32::from(TEXT),
            i32::from(state.spec.labels.control()),
        );
        populate_toolbar(dialog, state, state.spec.selected_toolbar_key);
        SendMessageW(tabs, TCM_SETCURSEL, usize::from(state.spec.toolbar_page), 0);
        show_page(dialog, state.spec.toolbar_page);
        resize(dialog);
    }
    true
}

unsafe fn command(dialog: HWND, state: &State<'_>, wparam: WPARAM) -> isize {
    let id = (wparam & 0xffff) as u16;
    let notification = ((wparam >> 16) & 0xffff) as u32;
    // SAFETY: Items and IDs come from the template. The state belongs to this
    // dialog; no borrow of the mutable item list spans a Win32 call.
    let exit = unsafe {
        if id == ENCODING && notification == CBN_SELCHANGE {
            update_recovery(dialog, state.spec.can_choose_encoding);
            return 1;
        }
        if id == ORDER && notification == LBN_SELCHANGE {
            if let Some((_, entry)) = selected_toolbar_item(dialog, state) {
                (state.notify)(SettingsToolbarChange::Select(entry.key));
            }
            update_toolbar_controls(dialog, state);
            return 1;
        }
        if notification != BN_CLICKED {
            return 0;
        }
        match id {
            AUTOMATIC | ICONS | ICONS_AND_TEXT | TEXT => {
                let labels = match id {
                    AUTOMATIC => SettingsLabelMode::Automatic,
                    ICONS => SettingsLabelMode::Icons,
                    ICONS_AND_TEXT => SettingsLabelMode::IconsAndText,
                    _ => SettingsLabelMode::Text,
                };
                (state.notify)(SettingsToolbarChange::Labels(labels));
                return 1;
            }
            SHOW_ITEM | MOVE_UP | MOVE_DOWN => {
                change_selected_item(dialog, state, id);
                return 1;
            }
            RESTORE => {
                let selected = selected_toolbar_item(dialog, state)
                    .map_or(state.spec.selected_toolbar_key, |(_, item)| item.key);
                state.items.replace(state.spec.defaults.to_vec());
                CheckRadioButton(
                    dialog,
                    i32::from(AUTOMATIC),
                    i32::from(TEXT),
                    i32::from(AUTOMATIC),
                );
                (state.notify)(SettingsToolbarChange::RestoreDefaults);
                populate_toolbar(dialog, state, selected);
                return 1;
            }
            REVIEW if state.spec.can_choose_encoding => {
                let combo = GetDlgItem(dialog, i32::from(ENCODING));
                let Some(option) = usize::try_from(SendMessageW(combo, CB_GETCURSEL, 0, 0))
                    .ok()
                    .filter(|&index| index < state.spec.encoding_options.len())
                else {
                    return 1;
                };
                SettingsExit::ReviewFilename {
                    option,
                    recovery: option != 0 && checked(dialog, RECOVERY),
                }
            }
            COMMANDS => SettingsExit::CommandAvailability,
            RESET => SettingsExit::ResetWorkspace,
            id if id == IDOK as u16 || id == IDCANCEL as u16 => SettingsExit::Close,
            _ => return 0,
        }
    };
    state.answer.set(exit);
    // SAFETY: The dialog is owned by the active modal loop.
    unsafe { EndDialog(dialog, 0) };
    1
}

unsafe fn change_selected_item(dialog: HWND, state: &State<'_>, id: u16) {
    // SAFETY: Controls belong to this dialog. Read or mutate copies of item
    // data before sending a control message.
    unsafe {
        let Some((index, item)) = selected_toolbar_item(dialog, state) else {
            return;
        };
        let change = if id == SHOW_ITEM {
            let visible = checked(dialog, SHOW_ITEM);
            state.items.borrow_mut()[index].visible = visible;
            SettingsToolbarChange::Show(item.key, visible)
        } else {
            let earlier = id == MOVE_UP;
            let len = state.items.borrow().len();
            let Some(target) = index
                .checked_add_signed(if earlier { -1 } else { 1 })
                .filter(|&target| target < len)
            else {
                return;
            };
            state.items.borrow_mut().swap(index, target);
            SettingsToolbarChange::Move {
                key: item.key,
                earlier,
            }
        };
        (state.notify)(change);
        populate_toolbar(dialog, state, item.key);
        if id != SHOW_ITEM && !move_available(state, item.key, id == MOVE_UP) {
            SetFocus(GetDlgItem(dialog, i32::from(ORDER)));
        }
    }
}

fn move_available(state: &State<'_>, key: usize, earlier: bool) -> bool {
    let items = state.items.borrow();
    items
        .iter()
        .position(|item| item.key == key)
        .is_some_and(|index| {
            if earlier {
                index != 0
            } else {
                index + 1 < items.len()
            }
        })
}

unsafe fn selected_toolbar_item(
    dialog: HWND,
    state: &State<'_>,
) -> Option<(usize, SettingsToolbarItem)> {
    // SAFETY: Read the current index from the native list box.
    let index = usize::try_from(unsafe {
        SendMessageW(GetDlgItem(dialog, i32::from(ORDER)), LB_GETCURSEL, 0, 0)
    })
    .ok()?;
    Some((index, *state.items.borrow().get(index)?))
}

unsafe fn populate_toolbar(dialog: HWND, state: &State<'_>, selected: usize) {
    let items = state.items.borrow().clone();
    let select = items
        .iter()
        .position(|item| item.key == selected)
        .unwrap_or(0);
    // SAFETY: The list owns a copy of every inserted string. LB_SETCURSEL
    // is programmatic and does not send LBN_SELCHANGE.
    unsafe {
        let list = GetDlgItem(dialog, i32::from(ORDER));
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        for item in items {
            let label = if item.visible {
                item.name.to_owned()
            } else {
                format!("{} (hidden)", item.name)
            };
            SendMessageW(list, LB_ADDSTRING, 0, wide(&label).as_ptr() as LPARAM);
        }
        SendMessageW(list, LB_SETCURSEL, select, 0);
        update_toolbar_controls(dialog, state);
    }
}

unsafe fn update_toolbar_controls(dialog: HWND, state: &State<'_>) {
    // SAFETY: Each control comes from this dialog template.
    unsafe {
        let selected = selected_toolbar_item(dialog, state).map(|(_, item)| item);
        let show = GetDlgItem(dialog, i32::from(SHOW_ITEM));
        if let Some(item) = selected {
            SetWindowTextW(show, wide(&format!("Show {}", item.name)).as_ptr());
            set_checked(dialog, SHOW_ITEM, item.visible);
        }
        EnableWindow(show, i32::from(selected.is_some()));
        for (id, earlier) in [(MOVE_UP, true), (MOVE_DOWN, false)] {
            let enabled = selected.is_some_and(|item| move_available(state, item.key, earlier));
            EnableWindow(GetDlgItem(dialog, i32::from(id)), i32::from(enabled));
        }
    }
}

unsafe fn show_page(dialog: HWND, toolbar: bool) {
    // SAFETY: IDs name children of this dialog; hidden controls leave its tab order.
    for (controls, visible) in [(GENERAL_CONTROLS, !toolbar), (TOOLBAR_CONTROLS, toolbar)] {
        for &id in controls {
            unsafe {
                ShowWindow(
                    GetDlgItem(dialog, i32::from(id)),
                    if visible { SW_SHOW } else { SW_HIDE },
                )
            };
        }
    }
}

unsafe fn update_recovery(dialog: HWND, can_choose: bool) {
    // SAFETY: These two controls are part of the General page.
    unsafe {
        let enabled = can_choose
            && SendMessageW(GetDlgItem(dialog, i32::from(ENCODING)), CB_GETCURSEL, 0, 0) > 0;
        EnableWindow(GetDlgItem(dialog, i32::from(RECOVERY)), i32::from(enabled));
        if !enabled {
            set_checked(dialog, RECOVERY, false);
        }
    }
}

/// Let a label or option on a tab page show the tab body behind it.
unsafe fn page_colors(dialog: HWND, state: &State<'_>, dc: HDC, control: HWND) -> isize {
    // SAFETY: The dialog manager passes the control and its paint DC. The
    // brush stays alive until the next resize or theme change, which cannot
    // happen during this paint.
    unsafe {
        let id = GetDlgCtrlID(control);
        if !ON_PAGE_BODY.iter().any(|&page| i32::from(page) == id) {
            return 0;
        }
        let tabs = GetDlgItem(dialog, i32::from(TABS));
        let brush = state.page.brush(tabs);
        if brush.is_null() {
            return 0;
        }
        let mut origin = POINT::default();
        MapWindowPoints(control, tabs, &mut origin, 1);
        let mut align = POINT {
            x: -origin.x,
            y: -origin.y,
        };
        LPtoDP(dc, &mut align, 1);
        SetBrushOrgEx(dc, align.x, align.y, null_mut());
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, GetSysColor(COLOR_WINDOWTEXT));
        brush as isize
    }
}

unsafe fn checked(dialog: HWND, id: u16) -> bool {
    // SAFETY: The item is an auto checkbox in this dialog.
    unsafe {
        SendMessageW(GetDlgItem(dialog, i32::from(id)), BM_GETCHECK, 0, 0) == BST_CHECKED as isize
    }
}

unsafe fn set_checked(dialog: HWND, id: u16, checked: bool) {
    let check = if checked { BST_CHECKED } else { BST_UNCHECKED };
    // SAFETY: The item is an auto checkbox in this dialog.
    unsafe {
        SendMessageW(
            GetDlgItem(dialog, i32::from(id)),
            BM_SETCHECK,
            check as usize,
            0,
        )
    };
}

unsafe fn resize(dialog: HWND) {
    // SAFETY: Map rectangles using the actual dialog font; resize only its
    // child controls. The minimum size keeps both pages usable.
    unsafe {
        let mut client = RECT::default();
        let mut base = RECT {
            right: i32::from(SIZE[0]),
            bottom: i32::from(SIZE[1]),
            ..RECT::default()
        };
        if GetClientRect(dialog, &mut client) == 0 || MapDialogRect(dialog, &mut base) == 0 {
            return;
        }
        let dw = client.right - base.right;
        let dh = client.bottom - base.bottom;
        for (id, [x, y, w, h], [dx, dy, grow_x, grow_y]) in [
            (TABS, [8, 8, 280, 182], [0, 0, dw, dh]),
            (ENCODING, [17, 50, 261, 120], [0, 0, dw, 0]),
            (RECOVERY, [17, 72, 254, 14], [0, 0, dw, 0]),
            (ORDER, [17, 92, 161, 87], [0, 0, dw, dh]),
            (SHOW_ITEM, [187, 92, 94, 14], [dw, 0, 0, 0]),
            (MOVE_UP, [187, 107, 94, 13], [dw, 0, 0, 0]),
            (MOVE_DOWN, [187, 121, 94, 13], [dw, 0, 0, 0]),
            (RESTORE, [187, 135, 94, 13], [dw, 0, 0, 0]),
            (IDOK as u16, [228, 194, 60, 15], [dw, dh, 0, 0]),
        ] {
            let mut rect = RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            if MapDialogRect(dialog, &mut rect) != 0 {
                SetWindowPos(
                    GetDlgItem(dialog, i32::from(id)),
                    null_mut(),
                    rect.left + dx,
                    rect.top + dy,
                    (rect.right - rect.left + grow_x).max(1),
                    (rect.bottom - rect.top + grow_y).max(1),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }
}
