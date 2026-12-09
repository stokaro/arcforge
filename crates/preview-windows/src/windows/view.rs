//! The preview's child window and its native controls.
//!
//! - A virtual report-view list (`SysListView32`, `LVS_OWNERDATA`) in the
//!   Explorer visual style shows the outline: indentation by depth, the
//!   tree's own expand glyphs as state images, the Shell's small icons, and
//!   the columns Name, Date modified and Size, with Type, Packed size and
//!   Ratio in the header's context menu. It asks for cell text only for
//!   the rows it draws, so a large archive costs nothing up front.
//!   Rows are as tall as Explorer's details view: the Shell's icons are
//!   copied into a private image list whose cells have the row's height.
//!   Name, Date modified and Size fit a narrow pane: the other columns are
//!   as wide as their text, Name takes the rest down to a minimum, Date
//!   modified then shows the short date without the time rather than cut
//!   it, and past that the list scrolls sideways.
//! - A status bar line under it: the summary on the left and the "Show
//!   hidden items" check box on the right, as Explorer's own status bar.
//!   When both do not fit on one line, the check box moves under the
//!   summary, which wraps rather than being cut.
//! - Centered static texts in the list's place for loading, empty and
//!   failure states: a semibold title and a plain body.
//!
//! Every menu is a native popup menu. The only painting of a platform
//! control is the check box in dark mode: Common Controls 6 draws a check
//! box's label in black on any background, so dark mode draws the themed
//! box and the label itself, through the check box's custom-draw
//! notification.
//!
//! All of it runs on the host's thread. The view is reference counted from
//! the window, so a call that re-enters during a menu or a COM call cannot
//! free it under the caller, and its state is borrowed only between
//! messages it sends to the controls.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use arcforge_core::archive::{ArchivePreviewModel, PreviewState, PreviewTicket};
use windows_api::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_api::Win32::Graphics::Gdi::{
    CreateSolidBrush, DT_CALCRECT, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
    DeleteObject, DrawFocusRect, DrawTextW, FillRect, GetDC, GetTextExtentPoint32W,
    GetTextMetricsW, HBRUSH, HDC, HGDIOBJ, InvalidateRect, PtInRect, ReleaseDC, ScreenToClient,
    SelectObject, SetBkColor, SetBkMode, SetTextColor, TEXTMETRICW, TRANSPARENT,
};
use windows_api::Win32::System::SystemServices::{SS_CENTER, SS_LEFT, SS_NOPREFIX};
use windows_api::Win32::UI::Controls::{
    BCM_GETIDEALSIZE, BP_CHECKBOX, BST_CHECKED, BST_UNCHECKED, CBS_UNCHECKEDDISABLED,
    CBS_UNCHECKEDHOT, CBS_UNCHECKEDNORMAL, CBS_UNCHECKEDPRESSED, CDDS_ITEMPREPAINT, CDDS_PREPAINT,
    CDIS_DISABLED, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED, CDIS_SHOWKEYBOARDCUES, CDRF_DODEFAULT,
    CDRF_NOTIFYITEMDRAW, CDRF_SKIPDEFAULT, CloseThemeData, DrawThemeBackground, GetThemePartSize,
    HDF_SORTDOWN, HDF_SORTUP, HDI_FORMAT, HDITEMW, HDM_GETITEMW, HDM_SETITEMW,
    HDN_DIVIDERDBLCLICKW, HDN_ENDTRACKW, HDN_ITEMCHANGEDW, ICC_LISTVIEW_CLASSES,
    ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, LIST_VIEW_ITEM_STATE_FLAGS,
    LVCF_FMT, LVCF_SUBITEM, LVCF_TEXT, LVCF_WIDTH, LVCFMT_LEFT, LVCFMT_RIGHT, LVCOLUMNW,
    LVFI_PARTIAL, LVFI_STRING, LVFI_SUBSTRING, LVHITTESTINFO, LVHT_ONITEMSTATEICON, LVIF_IMAGE,
    LVIF_INDENT, LVIF_STATE, LVIF_TEXT, LVIR_BOUNDS, LVIS_FOCUSED, LVIS_SELECTED,
    LVIS_STATEIMAGEMASK, LVITEMW, LVM_DELETECOLUMN, LVM_ENSUREVISIBLE, LVM_GETCOLUMNWIDTH,
    LVM_GETHEADER, LVM_GETITEMRECT, LVM_GETITEMSPACING, LVM_GETNEXTITEM, LVM_INSERTCOLUMNW,
    LVM_SETBKCOLOR, LVM_SETCALLBACKMASK, LVM_SETCOLUMNWIDTH, LVM_SETEXTENDEDLISTVIEWSTYLE,
    LVM_SETIMAGELIST, LVM_SETITEMCOUNT, LVM_SETITEMSTATE, LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR,
    LVM_SUBITEMHITTEST, LVN_COLUMNCLICK, LVN_GETDISPINFOW, LVN_ODFINDITEMW, LVNI_FOCUSED,
    LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT, LVS_EX_LABELTIP, LVS_OWNERDATA, LVS_REPORT,
    LVS_SHAREIMAGELISTS, LVS_SHOWSELALWAYS, LVS_SINGLESEL, LVSCW_AUTOSIZE_USEHEADER,
    LVSICF_NOSCROLL, LVSIL_SMALL, LVSIL_STATE, NM_CLICK, NM_CUSTOMDRAW, NM_DBLCLK, NMCUSTOMDRAW,
    NMHDR, NMHEADERW, NMITEMACTIVATE, NMLISTVIEW, NMLVDISPINFOW, NMLVFINDITEMW, OpenThemeData,
    SetWindowTheme, TS_DRAW, WC_BUTTONW, WC_LISTVIEWW, WC_STATICW,
};
use windows_api::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_HOSTING_BEHAVIOR_MIXED, GetDpiForWindow,
    SetThreadDpiAwarenessContext, SetThreadDpiHostingBehavior,
};
use windows_api::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, GetFocus, GetKeyState, IsWindowEnabled, SetFocus, VK_ADD, VK_CONTROL,
    VK_LEFT, VK_MENU, VK_MULTIPLY, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_SUBTRACT, VK_TAB,
};
use windows_api::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_api::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, CS_DBLCLKS, CheckMenuRadioItem,
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, GWL_STYLE,
    GWLP_USERDATA, GetClientRect, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextW, HMENU, IDC_ARROW, IsWindow, KillTimer, LoadCursorW, MF_CHECKED, MF_GRAYED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, PostMessageW, RegisterClassExW, SM_MENUDROPALIGNMENT,
    SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetMenuDefaultItem, SetParent, SetTimer,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TrackPopupMenuEx, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    WM_CHAR, WM_COMMAND, WM_CONTEXTMENU, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC,
    WM_DPICHANGED_AFTERPARENT, WM_ERASEBKGND, WM_KEYDOWN, WM_NCDESTROY, WM_NOTIFY, WM_SETFOCUS,
    WM_SETFONT, WM_SIZE, WM_THEMECHANGED, WM_TIMER, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_EX_CONTROLPARENT, WS_TABSTOP, WS_VISIBLE,
};
use windows_api::core::{PCWSTR, PWSTR, w};

use crate::columns::{self, Column, ColumnSet, ColumnText, DateForm};
use crate::outline::{Change, Key, Outline, Sort};
use crate::text;

use super::module;
use super::shell::{Shell, system_small_icons, wide};
use super::stream::{Delivered, Mailbox};
use super::theme::{self, Activation, Font, ImageList, Palette, RowIcons, Visuals, scale};
use crate::text::{Message, Source};

/// The worker posts this when the mailbox holds an outcome.
pub(super) const WM_PREVIEW_LOADED: u32 = WM_APP + 0x41;

/// Tell `window` that its worker's outcome is in the mailbox.
pub(super) fn post_loaded(window: HWND) {
    // SAFETY: PostMessageW only queues the message. A window that is gone
    // makes it fail, and nothing else depends on it.
    let _ = unsafe { PostMessageW(Some(window), WM_PREVIEW_LOADED, WPARAM(0), LPARAM(0)) };
}

const CLASS_NAME: PCWSTR = w!("ArcForgeArchivePreview");
const ID_LIST: usize = 100;
const ID_HIDDEN: usize = 101;
const ID_SUMMARY: usize = 102;
const ID_STATUS: usize = 103;
const ID_TITLE: usize = 104;
const TIMER_LOADING: usize = 1;
/// A quick preview shows no loading text at all.
const LOADING_DELAY_MS: u32 = 250;
const SUBCLASS_ID: usize = 1;

// Menu commands.
const CMD_COLUMN: u32 = 1000;
const CMD_SORT: u32 = 1100;
const CMD_ASCENDING: u32 = 1200;
const CMD_DESCENDING: u32 = 1201;
const CMD_HIDDEN: u32 = 1300;
const CMD_EXPAND_ALL: u32 = 1301;
const CMD_COLLAPSE_ALL: u32 = 1302;
const CMD_TOGGLE: u32 = 1303;
const CMD_FIT: u32 = 1304;

/// The view settings every preview in the host process shares, so moving
/// from one archive to the next keeps them. They are not saved: the host
/// runs at low integrity and the handler writes nothing.
struct Preferences {
    show_hidden: bool,
    columns: ColumnSet,
    sort: Sort,
}

static PREFERENCES: Mutex<Preferences> = Mutex::new(Preferences {
    show_hidden: false,
    columns: ColumnSet::DEFAULT,
    sort: Sort {
        column: Column::Name,
        ascending: true,
    },
});

fn preferences<T>(read: impl FnOnce(&mut Preferences) -> T) -> T {
    read(&mut PREFERENCES.lock().unwrap_or_else(PoisonError::into_inner))
}

/// What `create` returns to the handler.
pub(super) struct Created {
    pub window: HWND,
    pub mailbox: Mailbox,
}

/// Send a message whose parameters are plain values.
fn send(window: HWND, message: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: Neither parameter is a pointer, so the receiver reads no
    // memory of ours; a destroyed window makes the call return 0.
    unsafe { SendMessageW(window, message, Some(WPARAM(wparam)), Some(LPARAM(lparam))) }.0
}

/// Send a message whose `lparam` points to `data`.
fn send_with<T>(window: HWND, message: u32, wparam: usize, data: &mut T) -> isize {
    // SAFETY: `data` is a live, exclusively borrowed structure of the type
    // `message` expects; the control reads or fills it before returning.
    unsafe {
        SendMessageW(
            window,
            message,
            Some(WPARAM(wparam)),
            Some(LPARAM(std::ptr::from_mut(data) as isize)),
        )
    }
    .0
}

use windows_api::Win32::UI::WindowsAndMessaging::SendMessageW;

fn set_text(window: HWND, value: &str) {
    let value = wide(value);
    // SAFETY: A NUL-terminated string, copied by the control.
    let _ = unsafe { SetWindowTextW(window, PCWSTR(value.as_ptr())) };
}

fn show(window: HWND, visible: bool) {
    // SAFETY: ShowWindow on a window of this view.
    let _ = unsafe { ShowWindow(window, if visible { SW_SHOW } else { SW_HIDE }) };
}

/// Whether `window` itself is shown, whatever its ancestors are. The
/// preview host can still hide its own window when the result arrives,
/// and `IsWindowVisible` would then call every control hidden.
fn visible(window: HWND) -> bool {
    // SAFETY: Reads the window's style.
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32;
    style & WS_VISIBLE.0 != 0
}

fn place(window: HWND, x: i32, y: i32, width: i32, height: i32) {
    // SAFETY: Moves a window of this view.
    let _ = unsafe {
        SetWindowPos(
            window,
            None,
            x,
            y,
            width.max(0),
            height.max(0),
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
}

fn client(window: HWND) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: A writable RECT.
    let _ = unsafe { GetClientRect(window, &mut rect) };
    rect
}

/// Run `measure` with a DC of `window` that has `font` selected.
fn with_font(window: HWND, font: &Font, measure: impl FnOnce(HDC)) {
    // SAFETY: A DC of `window`, released below, with `font` selected only
    // while measuring.
    unsafe {
        let dc = GetDC(Some(window));
        let old = SelectObject(dc, HGDIOBJ(font.0.0));
        measure(dc);
        SelectObject(dc, old);
        ReleaseDC(Some(window), dc);
    }
}

/// The width of `value` on one line in the font selected into `dc`.
fn text_width(dc: HDC, value: &str) -> i32 {
    if value.is_empty() {
        return 0;
    }
    let value: Vec<u16> = value.encode_utf16().collect();
    let mut size = SIZE::default();
    // SAFETY: Reads `value` and writes `size`.
    let _ = unsafe { GetTextExtentPoint32W(dc, &value, &mut size) };
    size.cx
}

/// The text of `column` for `node`, with Date modified in `form`.
fn cell_text(
    node: &arcforge_core::archive::PreviewNode,
    column: Column,
    form: DateForm,
    shell: &Shell,
) -> String {
    match column {
        Column::Modified => text::modified(node, form, shell),
        _ => text::cell(node, column, shell),
    }
}

/// The text of a control.
fn window_text(window: HWND) -> String {
    let mut buffer = [0_u16; 512];
    // SAFETY: The buffer is writable for its length.
    let length = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..usize::try_from(length).unwrap_or(0).min(buffer.len())])
}

fn key_down(key: windows_api::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    // SAFETY: GetKeyState reads this thread's keyboard state.
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

/// A brush the view owns.
struct Brush(HBRUSH);

impl Brush {
    fn new(color: COLORREF) -> Self {
        // SAFETY: Creates a brush deleted in Drop.
        Self(unsafe { CreateSolidBrush(color) })
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        // SAFETY: The brush from `new`, no longer handed out: a
        // replacement is stored first.
        let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
    }
}

struct Loaded {
    model: ArchivePreviewModel,
    diagnostic: Option<String>,
    source: Source,
}

struct State {
    visuals: Visuals,
    palette: Palette,
    dpi: u32,
    font: Option<Font>,
    /// The semibold face for a message's title.
    title_font: Option<Font>,
    font_height: i32,
    glyphs: Option<ImageList>,
    brush: Brush,
    loaded: Option<Loaded>,
    outline: Outline,
    /// The columns as inserted, by sub-item index.
    columns: Vec<Column>,
    /// Column widths in pixels at `dpi`, once known.
    widths: HashMap<Column, i32>,
    /// The columns fit the pane until the user sizes one.
    user_sized: bool,
    /// The widest text of each column but Name in the rows that show, in
    /// pixels of the list's font, and Date modified's in each form, until
    /// the rows change.
    text_widths: HashMap<(Column, DateForm), i32>,
    /// Each node's text width in a column and form, by node index, -1
    /// until measured, kept for the model and font.
    cell_widths: HashMap<(Column, DateForm), Vec<i32>>,
    /// What Date modified shows in its width: the date and time, or the
    /// date alone when the time no longer fits.
    date_form: DateForm,
    loading_shown: bool,
    /// The status line under the list shows.
    bar: bool,
    /// The message in the list's place, when one shows.
    message: Option<Message>,
}

struct View {
    window: HWND,
    list: HWND,
    header: HWND,
    hidden: HWND,
    summary: HWND,
    /// A message's title, above `status`, its body.
    title: HWND,
    status: HWND,
    ticket: PreviewTicket,
    mailbox: Mailbox,
    shell: Shell,
    state: RefCell<State>,
    /// The character a handled key would still produce.
    swallow: Cell<Option<u16>>,
    /// A panic stopped the view; it shows that and nothing else.
    failed: Cell<bool>,
    /// When the list last asked for a type-ahead match.
    searched: Cell<Option<Instant>>,
    /// The Shell's image list of small icons, which the view copies from.
    system_icons: Option<windows_api::Win32::UI::Controls::HIMAGELIST>,
    /// The icons copied into row-height cells, which the list draws.
    icons: RefCell<Option<RowIcons>>,
}

/// The view behind `window`, kept alive for the caller.
fn view_of(window: HWND) -> Option<Rc<View>> {
    // SAFETY: Reads this class's user data, which holds a pointer from
    // Rc::into_raw or null.
    let raw = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const View;
    if raw.is_null() {
        return None;
    }
    // SAFETY: The window holds one strong count, released only in
    // WM_NCDESTROY on this thread; adding one here and taking it with
    // from_raw gives the caller its own count.
    unsafe {
        Rc::increment_strong_count(raw);
        Some(Rc::from_raw(raw))
    }
}

fn register_class() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(window_proc),
            hInstance: HINSTANCE(module().0),
            // SAFETY: Loads a shared system cursor.
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..WNDCLASSEXW::default()
        };
        // SAFETY: A complete class description whose procedure lives as
        // long as the DLL, which `pin` keeps loaded.
        unsafe { RegisterClassExW(&class) };
    });
}

/// Create the view in `parent` at `rect` and start waiting for `ticket`.
pub(super) fn create(
    parent: HWND,
    rect: RECT,
    visuals: Visuals,
    ticket: PreviewTicket,
) -> windows_core::Result<Created> {
    let _activation = Activation::enter();
    let controls = INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES | ICC_STANDARD_CLASSES,
    };
    // SAFETY: A complete structure; registers the version 6 classes the
    // activation context selects.
    let _ = unsafe { InitCommonControlsEx(&controls) };
    register_class();

    // Ask for per-monitor DPI awareness for this window even if the host
    // process runs without it, so text and glyphs stay crisp; the system
    // keeps the parent's awareness if it refuses.
    // SAFETY: Both calls change this thread's settings and return the old
    // ones, restored below.
    let (old_hosting, old_awareness) = unsafe {
        (
            SetThreadDpiHostingBehavior(DPI_HOSTING_BEHAVIOR_MIXED),
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2),
        )
    };
    let window = make_window(parent, rect);
    // SAFETY: Restores what the calls above returned.
    unsafe {
        if !old_awareness.is_invalid() {
            SetThreadDpiAwarenessContext(old_awareness);
        }
        SetThreadDpiHostingBehavior(old_hosting);
    }
    let window = match window {
        Ok(window) => window,
        Err(_) => make_window(parent, rect)?,
    };
    match build(window, visuals, ticket) {
        Ok(created) => Ok(created),
        Err(error) => {
            // SAFETY: The window created above, with no view attached.
            let _ = unsafe { DestroyWindow(window) };
            Err(error)
        }
    }
}

fn make_window(parent: HWND, rect: RECT) -> windows_core::Result<HWND> {
    // SAFETY: A registered class and a live parent; the window starts
    // without user data, so its procedure only forwards to DefWindowProc
    // until `build` attaches the view.
    unsafe {
        CreateWindowExW(
            WS_EX_CONTROLPARENT,
            CLASS_NAME,
            w!("ArcForge archive preview"),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
            Some(parent),
            None,
            Some(HINSTANCE(module().0)),
            None,
        )
    }
}

fn child(
    parent: HWND,
    class: PCWSTR,
    text: PCWSTR,
    style: WINDOW_STYLE,
    id: usize,
) -> windows_core::Result<HWND> {
    // SAFETY: A system control class, a live parent and a control ID.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            text,
            WS_CHILD | WS_CLIPSIBLINGS | style,
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(id as *mut c_void)),
            Some(HINSTANCE(module().0)),
            None,
        )
    }
}

fn build(window: HWND, visuals: Visuals, ticket: PreviewTicket) -> windows_core::Result<Created> {
    let list = child(
        window,
        WC_LISTVIEWW,
        w!("Archive contents"),
        WS_TABSTOP
            | WINDOW_STYLE(
                LVS_REPORT
                    | LVS_OWNERDATA
                    | LVS_SINGLESEL
                    | LVS_SHOWSELALWAYS
                    | LVS_SHAREIMAGELISTS,
            ),
        ID_LIST,
    )?;
    let hidden = child(
        window,
        WC_BUTTONW,
        w!("Show &hidden items"),
        WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        ID_HIDDEN,
    )?;
    // The summary wraps when the bar is too narrow for it; it is never cut.
    let summary = child(
        window,
        WC_STATICW,
        w!(""),
        WINDOW_STYLE(SS_LEFT.0 | SS_NOPREFIX.0),
        ID_SUMMARY,
    )?;
    let title = child(
        window,
        WC_STATICW,
        w!(""),
        WINDOW_STYLE(SS_CENTER.0 | SS_NOPREFIX.0),
        ID_TITLE,
    )?;
    let status = child(
        window,
        WC_STATICW,
        w!(""),
        WINDOW_STYLE(SS_CENTER.0 | SS_NOPREFIX.0),
        ID_STATUS,
    )?;
    let styles = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP;
    send(
        list,
        LVM_SETEXTENDEDLISTVIEWSTYLE,
        styles as usize,
        styles as isize,
    );
    send(list, LVM_SETCALLBACKMASK, LVIS_STATEIMAGEMASK.0 as usize, 0);
    let header = HWND(send(list, LVM_GETHEADER, 0, 0) as *mut c_void);

    // SAFETY: Reads the window's DPI.
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    let palette = theme::palette(&visuals);
    let show_hidden = preferences(|preferences| preferences.show_hidden);
    let sort = preferences(|preferences| preferences.sort);
    let mailbox: Mailbox = Arc::new(Mutex::new(None));
    let view = Rc::new(View {
        window,
        list,
        header,
        hidden,
        summary,
        title,
        status,
        ticket,
        mailbox: Arc::clone(&mailbox),
        shell: Shell::default(),
        state: RefCell::new(State {
            visuals,
            palette,
            dpi,
            font: None,
            title_font: None,
            font_height: 16,
            glyphs: None,
            brush: Brush::new(palette.background),
            loaded: None,
            outline: Outline::new(show_hidden, sort),
            columns: Vec::new(),
            widths: HashMap::new(),
            user_sized: false,
            text_widths: HashMap::new(),
            cell_widths: HashMap::new(),
            date_form: DateForm::DateAndTime,
            loading_shown: false,
            bar: false,
            message: None,
        }),
        swallow: Cell::new(None),
        failed: Cell::new(false),
        searched: Cell::new(None),
        system_icons: system_small_icons(),
        icons: RefCell::new(None),
    });
    send(
        hidden,
        BM_SETCHECK,
        if show_hidden {
            BST_CHECKED
        } else {
            BST_UNCHECKED
        }
        .0 as usize,
        0,
    );
    // SAFETY: The window owns one strong count from here until
    // WM_NCDESTROY takes it back.
    unsafe {
        SetWindowLongPtrW(
            window,
            GWLP_USERDATA,
            Rc::into_raw(Rc::clone(&view)) as isize,
        )
    };
    // SAFETY: The list is alive; the reference data is the view's window,
    // looked up on each message.
    let _ = unsafe { SetWindowSubclass(list, Some(list_proc), SUBCLASS_ID, window.0 as usize) };
    view.apply_style();
    view.rebuild_columns();
    view.refresh_content();
    // SAFETY: A timer on this view's window, killed when it fires or when
    // the outcome arrives.
    unsafe { SetTimer(Some(window), TIMER_LOADING, LOADING_DELAY_MS, None) };
    Ok(Created { window, mailbox })
}

pub(super) fn destroy(window: HWND) {
    // SAFETY: IsWindow and DestroyWindow on the view's own window, on the
    // thread that created it.
    unsafe {
        if IsWindow(Some(window)).as_bool() {
            let _ = DestroyWindow(window);
        }
    }
}

pub(super) fn reparent(window: HWND, parent: HWND, rect: RECT) {
    // SAFETY: Moves the view's window under the host's new parent.
    let _ = unsafe { SetParent(window, Some(parent)) };
    move_to(window, rect);
}

pub(super) fn move_to(window: HWND, rect: RECT) {
    place(
        window,
        rect.left,
        rect.top,
        rect.right - rect.left,
        rect.bottom - rect.top,
    );
    if let Some(view) = view_of(window) {
        view.check_dpi();
    }
}

pub(super) fn set_visuals(window: HWND, visuals: Visuals) {
    if let Some(view) = view_of(window) {
        if let Ok(mut state) = view.state.try_borrow_mut() {
            state.visuals = visuals;
        }
        view.apply_style();
    }
}

/// Focus the first control, or the last one when Shift is down because
/// Shift+Tab brought focus in from the host.
pub(super) fn focus(window: HWND) {
    let Some(view) = view_of(window) else {
        return;
    };
    let stops = view.tab_stops();
    let target = if key_down(VK_SHIFT) {
        stops.last()
    } else {
        stops.first()
    };
    // SAFETY: Focuses a window of this view on its thread.
    let _ = unsafe { SetFocus(Some(target.copied().unwrap_or(window))) };
}

/// Move focus between the view's controls on Tab. False when the key
/// leaves the view, for the host's frame to take.
pub(super) fn tab(window: HWND, message: &MSG) -> bool {
    if message.message != WM_KEYDOWN
        || message.wParam.0 != usize::from(VK_TAB.0)
        || key_down(VK_CONTROL)
        || key_down(VK_MENU)
    {
        return false;
    }
    let Some(view) = view_of(window) else {
        return false;
    };
    let stops = view.tab_stops();
    // SAFETY: Reads this thread's focus.
    let focus = unsafe { GetFocus() };
    let backward = key_down(VK_SHIFT);
    let next = match stops.iter().position(|stop| *stop == focus) {
        Some(index) if backward => index.checked_sub(1),
        Some(index) => Some(index + 1).filter(|next| *next < stops.len()),
        None if backward => stops.len().checked_sub(1),
        None => (!stops.is_empty()).then_some(0),
    };
    let Some(next) = next else {
        return false;
    };
    // SAFETY: Focuses a window of this view.
    let _ = unsafe { SetFocus(Some(stops[next])) };
    true
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if message == WM_NCDESTROY {
            release(window);
            return None;
        }
        view_of(window)?.message(message, wparam, lparam)
    }));
    match handled {
        Ok(Some(result)) => result,
        Ok(None) => {
            // SAFETY: The default procedure for this window's message.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        Err(_) => {
            stopped(window);
            // SAFETY: As above.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
    }
}

/// Show that a panic stopped the view in `window`, once.
fn stopped(window: HWND) {
    let detail = super::take_panic().unwrap_or_default();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Some(view) = view_of(window) {
            view.stop(&detail);
        }
    }));
}

/// Take back the window's strong count. Callers still running keep theirs.
fn release(window: HWND) {
    // SAFETY: Clears the user data and returns the pointer it held.
    let raw = unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, 0) } as *const View;
    if !raw.is_null() {
        // SAFETY: The count `build` stored with Rc::into_raw.
        drop(unsafe { Rc::from_raw(raw) });
    }
}

unsafe extern "system" fn list_proc(
    list: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    owner: usize,
) -> LRESULT {
    let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if message == WM_NCDESTROY {
            // SAFETY: Removes this procedure from the list being destroyed.
            let _ = unsafe { RemoveWindowSubclass(list, Some(list_proc), SUBCLASS_ID) };
            return None;
        }
        view_of(HWND(owner as *mut c_void))?.list_message(message, wparam, lparam)
    }));
    match handled {
        Ok(Some(result)) => result,
        Ok(None) => {
            // SAFETY: The list's own procedure for its message.
            unsafe { DefSubclassProc(list, message, wparam, lparam) }
        }
        Err(_) => {
            stopped(HWND(owner as *mut c_void));
            // SAFETY: As above.
            unsafe { DefSubclassProc(list, message, wparam, lparam) }
        }
    }
}

impl View {
    fn message(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match message {
            WM_SIZE => {
                self.layout();
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => {
                let state = self.state.try_borrow().ok()?;
                let rect = client(self.window);
                // SAFETY: The DC the system passed for this window.
                unsafe { FillRect(HDC(wparam.0 as *mut c_void), &rect, state.brush.0) };
                Some(LRESULT(1))
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let state = self.state.try_borrow().ok()?;
                let control = HWND(lparam.0 as *mut c_void);
                // The title reads in the text color; the body and the
                // summary in the secondary one.
                let color = if control == self.summary || control == self.status {
                    state.palette.secondary
                } else {
                    state.palette.text
                };
                let dc = HDC(wparam.0 as *mut c_void);
                // SAFETY: The control's DC for this paint.
                unsafe {
                    SetTextColor(dc, color);
                    SetBkColor(dc, state.palette.background);
                }
                Some(LRESULT(state.brush.0.0 as isize))
            }
            WM_SETFOCUS => {
                if let Some(first) = self.tab_stops().first() {
                    // SAFETY: Focuses a control of this view.
                    let _ = unsafe { SetFocus(Some(*first)) };
                }
                Some(LRESULT(0))
            }
            WM_TIMER if wparam.0 == TIMER_LOADING => {
                self.stop_loading_timer();
                if let Ok(mut state) = self.state.try_borrow_mut() {
                    state.loading_shown = state.loaded.is_none();
                }
                self.refresh_content();
                Some(LRESULT(0))
            }
            WM_PREVIEW_LOADED => {
                self.loaded();
                Some(LRESULT(0))
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xffff;
                let code = (wparam.0 >> 16) as u32 & 0xffff;
                if id == ID_HIDDEN && code == 0 {
                    let checked = send(self.hidden, BM_GETCHECK, 0, 0) == BST_CHECKED.0 as isize;
                    self.set_show_hidden(checked);
                    return Some(LRESULT(0));
                }
                None
            }
            WM_NOTIFY => self.notify(lparam),
            WM_CONTEXTMENU => {
                self.context_menu(HWND(wparam.0 as *mut c_void), lparam);
                Some(LRESULT(0))
            }
            WM_DPICHANGED_AFTERPARENT => {
                self.check_dpi();
                Some(LRESULT(0))
            }
            WM_THEMECHANGED => {
                self.apply_style();
                None
            }
            _ => None,
        }
    }

    fn list_message(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match message {
            WM_KEYDOWN => {
                if key_down(VK_CONTROL) || key_down(VK_MENU) {
                    return None;
                }
                let key = wparam.0 as u16;
                let (action, character) = match key {
                    _ if key == VK_LEFT.0 => (Key::Left, None),
                    _ if key == VK_RIGHT.0 => (Key::Right, None),
                    _ if key == VK_RETURN.0 => (Key::Toggle, Some(u16::from(b'\r'))),
                    _ if key == VK_SPACE.0 && !self.searching() => {
                        (Key::Toggle, Some(u16::from(b' ')))
                    }
                    _ if key == VK_MULTIPLY.0 => (Key::ExpandAll, Some(u16::from(b'*'))),
                    _ if key == VK_ADD.0 => (Key::Expand, Some(u16::from(b'+'))),
                    _ if key == VK_SUBTRACT.0 => (Key::Collapse, Some(u16::from(b'-'))),
                    _ => return None,
                };
                self.swallow.set(character);
                self.key(action);
                Some(LRESULT(0))
            }
            WM_CHAR => {
                let character = self.swallow.take()?;
                (wparam.0 == usize::from(character)).then_some(LRESULT(0))
            }
            WM_CONTEXTMENU => {
                self.context_menu(HWND(wparam.0 as *mut c_void), lparam);
                Some(LRESULT(0))
            }
            WM_NOTIFY => {
                // SAFETY: WM_NOTIFY carries an NMHDR from a child control.
                let header = unsafe { &*(lparam.0 as *const NMHDR) };
                if header.hwndFrom != self.header {
                    return None;
                }
                match header.code {
                    NM_CUSTOMDRAW => self.header_draw(lparam),
                    // Any width change, the fit's or the user's: Date
                    // modified takes the form its new width holds.
                    HDN_ITEMCHANGEDW => {
                        self.decide_date_form();
                        None
                    }
                    HDN_DIVIDERDBLCLICKW if self.is_date_column(lparam) => {
                        // The list's own sizing would measure what the
                        // column shows now, which may be the date alone;
                        // size it for the date and time instead.
                        self.size_date_column();
                        Some(LRESULT(0))
                    }
                    HDN_ENDTRACKW | HDN_DIVIDERDBLCLICKW => {
                        // The user sized a column: the widths are theirs
                        // from now on, and a resize no longer fits them.
                        if let Ok(mut state) = self.state.try_borrow_mut() {
                            state.user_sized = true;
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether the list is in the middle of a type-ahead search, when
    /// Space belongs to the search: the list asked for a match within the
    /// type-ahead timeout, twice the double-click time and at least a
    /// second. The list's own search string is not read: the message that
    /// returns it takes no buffer size.
    fn searching(&self) -> bool {
        // SAFETY: GetDoubleClickTime reads a setting.
        let double_click = u64::from(unsafe { GetDoubleClickTime() });
        let timeout = Duration::from_millis((double_click * 2).max(1000));
        self.searched
            .get()
            .is_some_and(|searched| searched.elapsed() < timeout)
    }

    /// The controls Tab visits, in order.
    fn tab_stops(&self) -> Vec<HWND> {
        [self.list, self.hidden]
            .into_iter()
            // SAFETY: Reads the control's state.
            .filter(|control| visible(*control) && unsafe { IsWindowEnabled(*control) }.as_bool())
            .collect()
    }

    /// Replace everything with the internal error message, for good.
    fn stop(&self, detail: &str) {
        if self.failed.replace(true) {
            return;
        }
        self.stop_loading_timer();
        let message = text::internal_error(detail);
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.bar = false;
            state.message = Some(message.clone());
        }
        self.show_message(Some(&message));
        show(self.list, false);
        show(self.summary, false);
        show(self.hidden, false);
        self.layout();
    }

    fn stop_loading_timer(&self) {
        // SAFETY: Kills this view's timer; a timer already gone is fine.
        let _ = unsafe { KillTimer(Some(self.window), TIMER_LOADING) };
    }

    /// Take the worker's outcome if its ticket is still current.
    fn loaded(&self) {
        let delivered = self
            .mailbox
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(Delivered { outcome, source }) = delivered else {
            return;
        };
        let Some(outcome) = self.ticket.accept(outcome) else {
            return;
        };
        let (show_hidden, sort) =
            preferences(|preferences| (preferences.show_hidden, preferences.sort));
        {
            let Ok(mut state) = self.state.try_borrow_mut() else {
                // Busy: keep the outcome and try again on a later message.
                *self.mailbox.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(Delivered { outcome, source });
                post_loaded(self.window);
                return;
            };
            self.stop_loading_timer();
            let mut outline = Outline::new(show_hidden, sort);
            outline.rebuild(&outcome.model, &self.shell);
            state.outline = outline;
            state.loaded = Some(Loaded {
                model: outcome.model,
                diagnostic: outcome.diagnostic,
                source,
            });
            state.text_widths.clear();
            state.cell_widths.clear();
        }
        self.refresh_content();
        if self.row_count() > 0 && self.focused().is_none() {
            let mut item = LVITEMW {
                stateMask: LVIS_FOCUSED,
                state: LVIS_FOCUSED,
                ..LVITEMW::default()
            };
            send_with(self.list, LVM_SETITEMSTATE, 0, &mut item);
        }
    }

    fn row_count(&self) -> usize {
        self.state
            .try_borrow()
            .map_or(0, |state| state.outline.rows().len())
    }

    /// Decide what shows, from the model and the preferences.
    fn refresh_content(&self) {
        if self.failed.get() {
            return;
        }
        let (message, summary, list, check, count) = {
            let Ok(mut state) = self.state.try_borrow_mut() else {
                return;
            };
            let count = state.outline.rows().len();
            let show_hidden = state.outline.show_hidden();
            let (message, summary, list, check) = match &state.loaded {
                None => (
                    state
                        .loading_shown
                        .then(|| {
                            text::message(
                                PreviewState::Loading,
                                None,
                                &Source::default(),
                                &self.shell,
                            )
                        })
                        .flatten(),
                    String::new(),
                    false,
                    false,
                ),
                Some(loaded) => {
                    let summary = text::summary(&loaded.model, show_hidden, &self.shell);
                    match loaded.model.state {
                        PreviewState::Complete | PreviewState::Partial(_) if count > 0 => {
                            (None, summary, true, true)
                        }
                        PreviewState::Complete | PreviewState::Partial(_) => {
                            (Some(text::all_hidden()), summary, false, true)
                        }
                        state => (
                            text::message(
                                state,
                                loaded.diagnostic.as_deref(),
                                &loaded.source,
                                &self.shell,
                            ),
                            if state == PreviewState::Empty {
                                summary
                            } else {
                                String::new()
                            },
                            false,
                            false,
                        ),
                    }
                }
            };
            state.bar = !summary.is_empty() || check;
            state.message = message.clone();
            (message, summary, list, check, count)
        };
        send(self.list, LVM_SETITEMCOUNT, count, 0);
        set_text(self.summary, &summary);
        self.show_message(message.as_ref());
        show(self.list, list);
        show(self.summary, !summary.is_empty());
        show(self.hidden, check);
        self.layout();
        // SAFETY: Repaints the list.
        let _ = unsafe { InvalidateRect(Some(self.list), None, true) };
    }

    /// Colors, fonts, glyphs and themes for the current DPI and visuals.
    fn apply_style(&self) {
        let (palette, font, title_font, dpi) = {
            let Ok(state) = self.state.try_borrow() else {
                return;
            };
            let palette = theme::palette(&state.visuals);
            let font = theme::font(&state.visuals, state.dpi);
            let title_font = theme::title_font(&state.visuals, state.dpi);
            (palette, font, title_font, state.dpi)
        };
        let (list_theme, header_theme, check_theme) = if palette.high_contrast {
            (w!("Explorer"), w!("ItemsView"), PCWSTR::null())
        } else if palette.dark {
            (
                w!("DarkMode_Explorer"),
                w!("DarkMode_ItemsView"),
                w!("DarkMode_Explorer"),
            )
        } else {
            (w!("Explorer"), w!("ItemsView"), PCWSTR::null())
        };
        // SAFETY: Visual style names for this view's controls; a name the
        // theme lacks falls back to the class's default part.
        unsafe {
            let _ = SetWindowTheme(self.list, list_theme, PCWSTR::null());
            let _ = SetWindowTheme(self.header, header_theme, PCWSTR::null());
            let _ = SetWindowTheme(self.hidden, check_theme, PCWSTR::null());
        }
        send(self.list, LVM_SETBKCOLOR, 0, palette.background.0 as isize);
        send(
            self.list,
            LVM_SETTEXTBKCOLOR,
            0,
            palette.background.0 as isize,
        );
        send(self.list, LVM_SETTEXTCOLOR, 0, palette.text.0 as isize);
        for control in [self.list, self.hidden, self.summary, self.status] {
            send(control, WM_SETFONT, font.0.0 as usize, 1);
        }
        send(self.title, WM_SETFONT, title_font.0.0 as usize, 1);
        let font_height = self.measure_font(&font);
        let (glyphs, icons) = self.fit_rows(dpi, font_height, &palette);
        // The controls use the new fonts and images now; the old ones can go.
        match self.icons.try_borrow_mut() {
            Ok(mut current) => *current = icons,
            Err(_) => std::mem::forget(icons),
        }
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.palette = palette;
            state.brush = Brush::new(palette.background);
            state.font = Some(font);
            state.title_font = Some(title_font);
            state.font_height = font_height;
            state.text_widths.clear();
            state.cell_widths.clear();
            if glyphs.is_some() {
                state.glyphs = glyphs;
            }
        } else {
            // The controls hold the new fonts and glyphs; leak them rather
            // than delete what is still drawn with.
            std::mem::forget(font);
            std::mem::forget(title_font);
            std::mem::forget(glyphs);
        }
        self.layout();
        // SAFETY: Repaints the whole view.
        let _ = unsafe { InvalidateRect(Some(self.window), None, true) };
    }

    /// Give the list its expand glyphs and icons in cells as tall as
    /// Explorer's details-view rows, where that height is known. Common
    /// Controls makes a report-view row as tall as its font or its tallest
    /// image, plus padding, and offers no other way to set it, so the
    /// images carry the height: each icon and glyph is centered in a cell
    /// of the row's height and the list keeps drawing its own rows. The
    /// cell height is adjusted until the list reports the row height, a
    /// few times at most, and never exceeds the target row.
    fn fit_rows(
        &self,
        dpi: u32,
        font_height: i32,
        palette: &Palette,
    ) -> (Option<ImageList>, Option<RowIcons>) {
        let target = theme::explorer_row(dpi, font_height);
        let mut height = 0;
        let mut applied: (Option<ImageList>, Option<RowIcons>) = (None, None);
        for _ in 0..4 {
            let glyphs = theme::glyphs(self.list, dpi, palette, height);
            let icons = self
                .system_icons
                .and_then(|system| RowIcons::new(system, height));
            if let Some(icons) = &icons {
                send(
                    self.list,
                    LVM_SETIMAGELIST,
                    LVSIL_SMALL as usize,
                    icons.handle().0,
                );
            }
            if let Some(glyphs) = &glyphs {
                send(
                    self.list,
                    LVM_SETIMAGELIST,
                    LVSIL_STATE as usize,
                    glyphs.0.0,
                );
            }
            let image = glyphs
                .as_ref()
                .map_or(0, ImageList::height)
                .max(icons.as_ref().map_or(0, RowIcons::height));
            // The list holds the new images; the previous attempt can go.
            applied = (glyphs, icons);
            let Some(target) = target else {
                break;
            };
            // HIWORD of the small-view spacing is the list's row height.
            let pitch = (send(self.list, LVM_GETITEMSPACING, 1, 0) >> 16) as i32 & 0xffff;
            if pitch == 0 || pitch == target || image == 0 {
                break;
            }
            let next = (image + target - pitch).clamp(1, target);
            if next == image {
                break;
            }
            height = next;
        }
        applied
    }

    fn measure_font(&self, font: &Font) -> i32 {
        // SAFETY: A DC of this window, released below, with our font
        // selected only while measuring.
        unsafe {
            let dc = GetDC(Some(self.window));
            let old = SelectObject(dc, HGDIOBJ(font.0.0));
            let mut metrics = TEXTMETRICW::default();
            let _ = GetTextMetricsW(dc, &mut metrics);
            SelectObject(dc, old);
            ReleaseDC(Some(self.window), dc);
            metrics.tmHeight.max(1)
        }
    }

    /// The DPI may change with the monitor; scale everything again.
    fn check_dpi(&self) {
        // SAFETY: Reads the window's DPI.
        let dpi = unsafe { GetDpiForWindow(self.window) }.max(96);
        let old = {
            let Ok(mut state) = self.state.try_borrow_mut() else {
                return;
            };
            if state.dpi == dpi {
                return;
            }
            let old = state.dpi;
            state.dpi = dpi;
            for width in state.widths.values_mut() {
                *width = (i64::from(*width) * i64::from(dpi) / i64::from(old)) as i32;
            }
            old
        };
        let _ = old;
        self.apply_style();
        self.rebuild_columns();
    }

    /// Insert the visible columns again, keeping the widths they had.
    fn rebuild_columns(&self) {
        self.remember_widths();
        let (columns, widths, sort) = {
            let Ok(mut state) = self.state.try_borrow_mut() else {
                return;
            };
            let (visible, sort) = preferences(|preferences| {
                if !preferences.columns.contains(preferences.sort.column) {
                    preferences.sort = Sort::default();
                }
                (preferences.columns.visible(), preferences.sort)
            });
            let old = state.columns.len();
            state.columns = visible.clone();
            let widths: Vec<i32> = visible
                .iter()
                .map(|column| {
                    state
                        .widths
                        .get(column)
                        .copied()
                        .unwrap_or_else(|| scale(column.width(), state.dpi))
                })
                .collect();
            ((old, visible), widths, sort)
        };
        let (old, visible) = columns;
        for _ in 0..old {
            send(self.list, LVM_DELETECOLUMN, 0, 0);
        }
        for (index, (column, width)) in visible.iter().zip(&widths).enumerate() {
            let mut title = wide(column.title());
            let mut entry = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT | LVCF_SUBITEM,
                fmt: if column.right_aligned() {
                    LVCFMT_RIGHT
                } else {
                    LVCFMT_LEFT
                },
                cx: *width,
                pszText: PWSTR(title.as_mut_ptr()),
                iSubItem: index as i32,
                ..LVCOLUMNW::default()
            };
            send_with(self.list, LVM_INSERTCOLUMNW, index, &mut entry);
        }
        self.apply_sort_arrows(sort);
        self.layout();
        // Columns the user sized are not fit again; their form still
        // follows their width.
        self.decide_date_form();
    }

    fn remember_widths(&self) {
        let columns = match self.state.try_borrow() {
            Ok(state) => state.columns.clone(),
            Err(_) => return,
        };
        let widths: Vec<(Column, i32)> = columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                (
                    *column,
                    send(self.list, LVM_GETCOLUMNWIDTH, index, 0) as i32,
                )
            })
            .filter(|(_, width)| *width > 0)
            .collect();
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.widths.extend(widths);
        }
    }

    fn apply_sort_arrows(&self, sort: Sort) {
        let columns = match self.state.try_borrow() {
            Ok(state) => state.columns.clone(),
            Err(_) => return,
        };
        for (index, column) in columns.iter().enumerate() {
            let mut item = HDITEMW {
                mask: HDI_FORMAT,
                ..HDITEMW::default()
            };
            send_with(self.header, HDM_GETITEMW, index, &mut item);
            item.fmt.0 &= !(HDF_SORTUP.0 | HDF_SORTDOWN.0);
            if *column == sort.column {
                item.fmt.0 |= if sort.ascending {
                    HDF_SORTUP.0
                } else {
                    HDF_SORTDOWN.0
                };
            }
            send_with(self.header, HDM_SETITEMW, index, &mut item);
        }
    }

    /// Show `message` in the list's place: its title and its body.
    fn show_message(&self, message: Option<&Message>) {
        let (title, body) = match message {
            Some(message) => (message.title, message.detail.as_deref().unwrap_or("")),
            None => ("", ""),
        };
        set_text(self.title, title);
        set_text(self.status, body);
        show(self.title, !title.is_empty());
        show(self.status, !body.is_empty());
    }

    /// Place the controls for the current size and DPI.
    fn layout(&self) {
        let (dpi, font_height, bar, user_sized, columns, message) = {
            let Ok(state) = self.state.try_borrow() else {
                return;
            };
            (
                state.dpi,
                state.font_height,
                state.bar,
                state.user_sized,
                state.columns.clone(),
                state.message.clone(),
            )
        };
        let area = client(self.window);
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let margin = scale(8, dpi);
        let padding = scale(6, dpi);
        let gap = scale(12, dpi);
        let inner = (width - 2 * margin).max(0);
        let check = visible(self.hidden);
        let mut ideal = SIZE::default();
        if check {
            send_with(self.hidden, BCM_GETIDEALSIZE, 0, &mut ideal);
        }
        let summary = if visible(self.summary) {
            window_text(self.summary)
        } else {
            String::new()
        };
        let summary_width = self.text_size(&summary, false, None).cx;
        let beside = if check { ideal.cx + gap } else { 0 };
        let mut list_height = height;
        if bar {
            // A pixel of slack, so the static's own line breaking cannot
            // wrap a summary that measured as fitting.
            if summary_width + scale(2, dpi) <= inner - beside {
                // One line: the summary on the left, the check box on the
                // right, as Explorer's status bar.
                let bar_height = font_height.max(ideal.cy) + 2 * padding;
                list_height = (height - bar_height).max(0);
                let check_x = width - margin - ideal.cx;
                place(
                    self.hidden,
                    check_x,
                    list_height + (bar_height - ideal.cy) / 2,
                    ideal.cx,
                    ideal.cy,
                );
                place(
                    self.summary,
                    margin,
                    list_height + (bar_height - font_height) / 2,
                    (inner - beside).max(0),
                    font_height,
                );
            } else {
                // Too narrow for both: the summary, wrapped if it must
                // be, and the check box under it. Nothing is cut.
                let summary_height = self.text_size(&summary, false, Some(inner)).cy;
                let spacing = if check && summary_height > 0 {
                    scale(4, dpi)
                } else {
                    0
                };
                let bar_height = summary_height + spacing + ideal.cy + 2 * padding;
                list_height = (height - bar_height).max(0);
                place(
                    self.summary,
                    margin,
                    list_height + padding,
                    inner,
                    summary_height,
                );
                place(
                    self.hidden,
                    margin,
                    list_height + padding + summary_height + spacing,
                    ideal.cx.min(inner),
                    ideal.cy,
                );
            }
        }
        place(self.list, 0, 0, width, list_height);
        if let Some(message) = message {
            let side = scale(24, dpi);
            let text_width = (width - 2 * side).max(scale(80, dpi));
            let title_height = self.text_size(message.title, true, Some(text_width)).cy;
            let body = message.detail.as_deref().unwrap_or("");
            let body_height = if body.is_empty() {
                0
            } else {
                self.text_size(body, false, Some(text_width)).cy
            };
            let spacing = if body_height > 0 { scale(6, dpi) } else { 0 };
            let block = title_height + spacing + body_height;
            let top = ((list_height - block) / 3).max(side);
            place(self.title, side, top, text_width, title_height);
            place(
                self.status,
                side,
                top + title_height + spacing,
                text_width,
                body_height,
            );
        }
        if !user_sized && !columns.is_empty() {
            self.fit_widths(&columns, dpi);
        }
    }

    /// Fit the columns to the list's width and the rows that show; see
    /// [`columns::fit_widths`].
    fn fit_widths(&self, columns: &[Column], dpi: u32) {
        let titles = self.text_widths_of(columns.iter().map(|column| column.title()));
        let texts: Vec<ColumnText> = columns
            .iter()
            .zip(titles)
            .map(|(column, title)| self.column_text(*column, title))
            .collect();
        // Widths past the list's width bring a horizontal scroll bar, which
        // can bring a vertical one, and a scroll bar narrows the list: fit
        // again to the width that is left, a few times at most.
        for _ in 0..3 {
            let available = client(self.list).right;
            let fit = columns::fit_widths(available, &texts, dpi);
            for (index, width) in fit.widths.into_iter().enumerate() {
                if send(self.list, LVM_GETCOLUMNWIDTH, index, 0) as i32 != width {
                    send(self.list, LVM_SETCOLUMNWIDTH, index, width as isize);
                }
            }
            self.set_date_form(fit.date_form);
            if client(self.list).right == available {
                break;
            }
        }
    }

    /// `column`'s widest text in the rows that show, and Date modified's
    /// widest date alone, with the title's width `title`.
    fn column_text(&self, column: Column, title: i32) -> ColumnText {
        let widest = self.widest_text(column, DateForm::DateAndTime);
        let widest_date = if column == Column::Modified {
            self.widest_text(column, DateForm::Date)
        } else {
            widest
        };
        ColumnText {
            column,
            widest,
            widest_date,
            title,
        }
    }

    /// Show Date modified in `form`, and draw the rows again when it
    /// changes.
    fn set_date_form(&self, form: DateForm) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        if state.date_form == form {
            return;
        }
        state.date_form = form;
        drop(state);
        // SAFETY: Repaints the list.
        let _ = unsafe { InvalidateRect(Some(self.list), None, false) };
    }

    /// The sub-item index of Date modified, when it shows.
    fn date_column(&self) -> Option<usize> {
        let state = self.state.try_borrow().ok()?;
        state
            .columns
            .iter()
            .position(|column| *column == Column::Modified)
    }

    /// Whether a header notification is about Date modified.
    fn is_date_column(&self, lparam: LPARAM) -> bool {
        // SAFETY: The header's item notifications carry an NMHEADERW.
        let item = unsafe { (*(lparam.0 as *const NMHEADERW)).iItem };
        usize::try_from(item).is_ok_and(|item| self.date_column() == Some(item))
    }

    /// Date modified's form for the width it has now, whoever sized it.
    fn decide_date_form(&self) {
        let Some(index) = self.date_column() else {
            return;
        };
        let width = send(self.list, LVM_GETCOLUMNWIDTH, index, 0) as i32;
        let text = self.column_text(Column::Modified, 0);
        self.set_date_form(columns::date_form(width, &text, self.dpi()));
    }

    /// Date modified's width for its widest date and time, or its title.
    fn date_natural_width(&self) -> i32 {
        let title = self.text_widths_of(std::iter::once(Column::Modified.title()));
        let text = self.column_text(Column::Modified, title.first().copied().unwrap_or(0));
        columns::natural_width(&text, self.dpi())
    }

    /// Size Date modified to its date and time, as a user's sizing does:
    /// the widths are the user's from now on.
    fn size_date_column(&self) {
        let Some(index) = self.date_column() else {
            return;
        };
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.user_sized = true;
        }
        let width = self.date_natural_width();
        send(self.list, LVM_SETCOLUMNWIDTH, index, width as isize);
        self.decide_date_form();
        self.remember_widths();
    }

    /// The width of `column`'s widest text in `form` in the rows that
    /// show, in the list's font. Name's is not needed: it takes the rest.
    /// Each node is measured once per model and font, so expanding a large
    /// folder again costs only the comparison.
    fn widest_text(&self, column: Column, form: DateForm) -> i32 {
        if column == Column::Name {
            return 0;
        }
        let Ok(mut guard) = self.state.try_borrow_mut() else {
            return 0;
        };
        let state = &mut *guard;
        let key = (column, form);
        if let Some(width) = state.text_widths.get(&key) {
            return *width;
        }
        let (Some(loaded), Some(font)) = (state.loaded.as_ref(), state.font.as_ref()) else {
            return 0;
        };
        let nodes = &loaded.model.nodes;
        let cells = state
            .cell_widths
            .entry(key)
            .or_insert_with(|| vec![-1; nodes.len()]);
        let mut widest = 0;
        with_font(self.list, font, |dc| {
            for row in state.outline.rows() {
                let Some(cell) = cells.get_mut(row.node) else {
                    continue;
                };
                if *cell < 0 {
                    *cell = text_width(dc, &cell_text(&nodes[row.node], column, form, &self.shell));
                }
                widest = widest.max(*cell);
            }
        });
        state.text_widths.insert(key, widest);
        widest
    }

    /// The widths of `values` in the list's font.
    fn text_widths_of<'a>(&self, values: impl Iterator<Item = &'a str>) -> Vec<i32> {
        let Ok(state) = self.state.try_borrow() else {
            return values.map(|_| 0).collect();
        };
        let Some(font) = state.font.as_ref() else {
            return values.map(|_| 0).collect();
        };
        let mut widths = Vec::new();
        with_font(self.list, font, |dc| {
            widths.extend(values.map(|value| text_width(dc, value)));
        });
        widths
    }

    /// The size of `value` in the view's font, or its title font, on one
    /// line or wrapped at `wrap` pixels.
    fn text_size(&self, value: &str, title: bool, wrap: Option<i32>) -> SIZE {
        if value.is_empty() {
            return SIZE::default();
        }
        let Ok(state) = self.state.try_borrow() else {
            return SIZE::default();
        };
        let font = if title {
            state.title_font.as_ref()
        } else {
            state.font.as_ref()
        };
        let Some(font) = font else {
            return SIZE {
                cx: 0,
                cy: state.font_height * 2,
            };
        };
        let mut buffer: Vec<u16> = value.encode_utf16().collect();
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: wrap.unwrap_or(0),
            bottom: 0,
        };
        let format = match wrap {
            Some(_) => DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX,
            None => DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        };
        // SAFETY: A DC of this window with the font selected while
        // measuring; DT_CALCRECT only writes `rect`.
        unsafe {
            let dc = GetDC(Some(self.window));
            let old = SelectObject(dc, HGDIOBJ(font.0.0));
            DrawTextW(dc, &mut buffer, &mut rect, format);
            SelectObject(dc, old);
            ReleaseDC(Some(self.window), dc);
        }
        SIZE {
            cx: rect.right - rect.left,
            cy: rect.bottom - rect.top,
        }
    }

    fn notify(&self, lparam: LPARAM) -> Option<LRESULT> {
        // SAFETY: WM_NOTIFY carries an NMHDR from a child control.
        let header = unsafe { &*(lparam.0 as *const NMHDR) };
        if header.hwndFrom == self.list {
            match header.code {
                LVN_GETDISPINFOW => {
                    self.display_info(lparam);
                    Some(LRESULT(0))
                }
                LVN_ODFINDITEMW => Some(LRESULT(self.find_item(lparam))),
                LVN_COLUMNCLICK => {
                    // SAFETY: LVN_COLUMNCLICK carries an NMLISTVIEW.
                    let sub_item = unsafe { (*(lparam.0 as *const NMLISTVIEW)).iSubItem };
                    self.sort_by_index(sub_item);
                    Some(LRESULT(0))
                }
                NM_CLICK | NM_DBLCLK => {
                    // SAFETY: Both carry an NMITEMACTIVATE for a list view.
                    let activate = unsafe { *(lparam.0 as *const NMITEMACTIVATE) };
                    self.clicked(activate.ptAction, header.code == NM_DBLCLK);
                    Some(LRESULT(0))
                }
                _ => None,
            }
        } else if header.hwndFrom == self.hidden && header.code == NM_CUSTOMDRAW {
            self.draw_check(lparam)
        } else {
            None
        }
    }

    /// Fill in what the list asks for one cell.
    fn display_info(&self, lparam: LPARAM) {
        // SAFETY: LVN_GETDISPINFOW carries a writable NMLVDISPINFOW.
        let item = unsafe { &mut (*(lparam.0 as *mut NMLVDISPINFOW)).item };
        let Ok(state) = self.state.try_borrow() else {
            return;
        };
        let Some(loaded) = state.loaded.as_ref() else {
            return;
        };
        let Some(row) = usize::try_from(item.iItem)
            .ok()
            .and_then(|index| state.outline.rows().get(index))
        else {
            return;
        };
        let node = &loaded.model.nodes[row.node];
        let column = usize::try_from(item.iSubItem)
            .ok()
            .and_then(|index| state.columns.get(index))
            .copied()
            .unwrap_or(Column::Name);
        if item.mask.contains(LVIF_TEXT) && !item.pszText.is_null() && item.cchTextMax > 0 {
            let value = cell_text(node, column, state.date_form, &self.shell);
            let capacity = item.cchTextMax as usize - 1;
            let units: Vec<u16> = value.encode_utf16().take(capacity).collect();
            // SAFETY: The list's buffer holds cchTextMax units; at most
            // cchTextMax - 1 are written, then the NUL.
            unsafe {
                std::ptr::copy_nonoverlapping(units.as_ptr(), item.pszText.0, units.len());
                *item.pszText.0.add(units.len()) = 0;
            }
        }
        if item.iSubItem == 0 {
            if item.mask.contains(LVIF_IMAGE) {
                let system = self.shell.icon(node);
                item.iImage = match self.icons.try_borrow_mut() {
                    Ok(mut icons) => icons.as_mut().map_or(-1, |icons| icons.index(system)),
                    Err(_) => -1,
                };
            }
            if item.mask.contains(LVIF_INDENT) {
                item.iIndent = row.depth as i32;
            }
            if item.mask.contains(LVIF_STATE) {
                let glyph = match (row.expandable, row.expanded) {
                    (true, false) => 1,
                    (true, true) => 2,
                    _ => 0,
                };
                item.state.0 = (item.state.0 & !LVIS_STATEIMAGEMASK.0) | (glyph << 12);
                item.stateMask.0 |= LVIS_STATEIMAGEMASK.0;
            }
        }
    }

    /// Type-ahead: the row whose name starts with what the user typed.
    fn find_item(&self, lparam: LPARAM) -> isize {
        // SAFETY: LVN_ODFINDITEMW carries an NMLVFINDITEMW.
        let find = unsafe { &*(lparam.0 as *const NMLVFINDITEMW) };
        // Only a search by text carries a string in `psz`.
        let by_text = LVFI_STRING.0 | LVFI_PARTIAL.0 | LVFI_SUBSTRING.0;
        if find.lvfi.flags.0 & by_text == 0 || find.lvfi.psz.is_null() {
            return -1;
        }
        if find.lvfi.flags.0 & (LVFI_PARTIAL.0 | LVFI_SUBSTRING.0) != 0 {
            self.searched.set(Some(Instant::now()));
        }
        // SAFETY: A search by text passes a NUL-terminated string.
        let prefix = String::from_utf16_lossy(unsafe { find.lvfi.psz.as_wide() });
        let Ok(state) = self.state.try_borrow() else {
            return -1;
        };
        let Some(loaded) = state.loaded.as_ref() else {
            return -1;
        };
        let start = usize::try_from(find.iStart).unwrap_or(0);
        state
            .outline
            .find_prefix(&loaded.model, start, &prefix)
            .map_or(-1, |row| row as isize)
    }

    fn focused(&self) -> Option<usize> {
        let row = send(
            self.list,
            LVM_GETNEXTITEM,
            usize::MAX,
            LVNI_FOCUSED as isize,
        );
        usize::try_from(row).ok()
    }

    /// Focus and select `row`, as Explorer's tree does on a key.
    fn select(&self, row: usize) {
        let mut clear = LVITEMW {
            stateMask: LIST_VIEW_ITEM_STATE_FLAGS(LVIS_FOCUSED.0 | LVIS_SELECTED.0),
            ..LVITEMW::default()
        };
        send_with(self.list, LVM_SETITEMSTATE, usize::MAX, &mut clear);
        let mut item = LVITEMW {
            stateMask: LIST_VIEW_ITEM_STATE_FLAGS(LVIS_FOCUSED.0 | LVIS_SELECTED.0),
            state: LIST_VIEW_ITEM_STATE_FLAGS(LVIS_FOCUSED.0 | LVIS_SELECTED.0),
            ..LVITEMW::default()
        };
        send_with(self.list, LVM_SETITEMSTATE, row, &mut item);
    }

    /// Show the rows after `change` and keep `focus` in view.
    fn changed(&self, change: Change, focus: usize, count: usize) {
        if !change.is_empty() {
            // Other rows show: the columns fit to them again.
            if let Ok(mut state) = self.state.try_borrow_mut() {
                state.text_widths.clear();
            }
            send(self.list, LVM_SETITEMCOUNT, count, LVSICF_NOSCROLL as isize);
        }
        if count == 0 {
            return;
        }
        let focus = focus.min(count - 1);
        self.select(focus);
        if change.inserted > 0 {
            send(
                self.list,
                LVM_ENSUREVISIBLE,
                (change.at + change.inserted).min(count - 1),
                0,
            );
        }
        send(self.list, LVM_ENSUREVISIBLE, focus, 0);
        // SAFETY: Repaints the list.
        let _ = unsafe { InvalidateRect(Some(self.list), None, false) };
        self.refresh_summary();
    }

    fn refresh_summary(&self) {
        let summary = match self.state.try_borrow() {
            Ok(state) => state.loaded.as_ref().map(|loaded| {
                text::summary(&loaded.model, state.outline.show_hidden(), &self.shell)
            }),
            Err(_) => return,
        };
        if let Some(summary) = summary {
            set_text(self.summary, &summary);
            // A longer summary may no longer fit beside the check box.
            self.layout();
        }
    }

    fn key(&self, key: Key) {
        let Some(focus) = self.focused() else {
            return;
        };
        let (step, count) = {
            let Ok(mut guard) = self.state.try_borrow_mut() else {
                return;
            };
            let state = &mut *guard;
            let Some(loaded) = state.loaded.as_ref() else {
                return;
            };
            let step = state.outline.key(&loaded.model, &self.shell, focus, key);
            (step, state.outline.rows().len())
        };
        self.changed(step.change, step.focus, count);
    }

    fn toggle(&self, row: usize) {
        let (change, count) = {
            let Ok(mut guard) = self.state.try_borrow_mut() else {
                return;
            };
            let state = &mut *guard;
            let Some(loaded) = state.loaded.as_ref() else {
                return;
            };
            let change = state.outline.toggle(&loaded.model, &self.shell, row);
            (change, state.outline.rows().len())
        };
        self.changed(change, row, count);
    }

    /// A click on a glyph toggles its folder; a double click anywhere on a
    /// folder's row does too. Files never open.
    fn clicked(&self, point: POINT, double: bool) {
        let mut hit = LVHITTESTINFO {
            pt: point,
            ..LVHITTESTINFO::default()
        };
        send_with(self.list, LVM_SUBITEMHITTEST, 0, &mut hit);
        let Ok(row) = usize::try_from(hit.iItem) else {
            return;
        };
        if double || hit.flags.contains(LVHT_ONITEMSTATEICON) {
            self.toggle(row);
        }
    }

    /// Rebuild the rows with `change` and keep the focused node focused,
    /// or its nearest folder that still shows.
    fn rebuild(&self, change: impl FnOnce(&mut Outline, &ArchivePreviewModel, &Shell)) {
        let focus = self.focused();
        let (row, count) = {
            let Ok(mut guard) = self.state.try_borrow_mut() else {
                return;
            };
            let state = &mut *guard;
            let Some(loaded) = state.loaded.as_ref() else {
                return;
            };
            let model = &loaded.model;
            let mut node = focus
                .and_then(|focus| state.outline.rows().get(focus))
                .map(|row| row.node);
            change(&mut state.outline, model, &self.shell);
            state.text_widths.clear();
            let mut row = None;
            while let Some(index) = node {
                row = state.outline.find(model, &model.nodes[index].id);
                if row.is_some() {
                    break;
                }
                node = model.nodes[index].parent;
            }
            (row, state.outline.rows().len())
        };
        send(self.list, LVM_SETITEMCOUNT, count, 0);
        self.refresh_content();
        if let Some(row) = row {
            self.changed(Change::default(), row, count);
        }
    }

    fn set_show_hidden(&self, show_hidden: bool) {
        preferences(|preferences| preferences.show_hidden = show_hidden);
        send(
            self.hidden,
            BM_SETCHECK,
            if show_hidden {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            }
            .0 as usize,
            0,
        );
        self.rebuild(|outline, model, shell| outline.set_show_hidden(model, shell, show_hidden));
    }

    fn set_sort(&self, sort: Sort) {
        preferences(|preferences| preferences.sort = sort);
        self.rebuild(|outline, model, shell| outline.set_sort(model, shell, sort));
        self.apply_sort_arrows(sort);
    }

    fn sort_by_index(&self, sub_item: i32) {
        let column = match self.state.try_borrow() {
            Ok(state) => usize::try_from(sub_item)
                .ok()
                .and_then(|index| state.columns.get(index))
                .copied(),
            Err(_) => return,
        };
        if let Some(column) = column {
            let sort = preferences(|preferences| preferences.sort).clicked(column);
            self.set_sort(sort);
        }
    }

    fn toggle_column(&self, column: Column) {
        preferences(|preferences| preferences.columns.toggle(column));
        let sort = preferences(|preferences| preferences.sort);
        self.rebuild_columns();
        let reset = preferences(|preferences| preferences.sort);
        if reset != sort {
            self.rebuild(|outline, model, shell| outline.set_sort(model, shell, reset));
        }
        // SAFETY: Repaints the list.
        let _ = unsafe { InvalidateRect(Some(self.list), None, true) };
    }

    fn fit_columns(&self) {
        let count = match self.state.try_borrow() {
            Ok(state) => state.columns.len(),
            Err(_) => return,
        };
        // The list measures the text it shows: the date and time.
        self.set_date_form(DateForm::DateAndTime);
        for index in 0..count {
            send(
                self.list,
                LVM_SETCOLUMNWIDTH,
                index,
                LVSCW_AUTOSIZE_USEHEADER as isize,
            );
        }
        // Date modified at least as wide as the fit makes it for the date
        // and time, so the time is not dropped for a pixel.
        if let Some(index) = self.date_column() {
            let width = (send(self.list, LVM_GETCOLUMNWIDTH, index, 0) as i32)
                .max(self.date_natural_width());
            send(self.list, LVM_SETCOLUMNWIDTH, index, width as isize);
        }
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.user_sized = true;
        }
        self.decide_date_form();
        self.remember_widths();
    }

    /// The native context menu: columns on the header, view commands on
    /// the list. A keyboard request (Shift+F10, the menu key) opens at the
    /// focused row.
    fn context_menu(&self, source: HWND, lparam: LPARAM) {
        let keyboard = lparam.0 == -1;
        let mut point = if keyboard {
            let mut rect = RECT {
                left: LVIR_BOUNDS as i32,
                ..RECT::default()
            };
            match self.focused() {
                Some(row) if send_with(self.list, LVM_GETITEMRECT, row, &mut rect) != 0 => POINT {
                    x: rect.left + scale(16, self.dpi()),
                    y: rect.bottom,
                },
                _ => POINT::default(),
            }
        } else {
            POINT {
                x: (lparam.0 & 0xffff) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xffff) as i16 as i32,
            }
        };
        if keyboard {
            let mut corner = [point];
            // SAFETY: Converts one point from the list's client area to
            // screen coordinates.
            unsafe {
                windows_api::Win32::Graphics::Gdi::MapWindowPoints(
                    Some(self.list),
                    None,
                    &mut corner,
                )
            };
            point = corner[0];
        }
        let on_header = !keyboard && (source == self.header || self.in_header(point));
        let command = if on_header {
            self.header_menu(point)
        } else {
            let mut local = point;
            // SAFETY: Converts a screen point to the list's client area.
            let _ = unsafe { ScreenToClient(self.list, &mut local) };
            let row = if keyboard {
                self.focused()
            } else {
                let mut hit = LVHITTESTINFO {
                    pt: local,
                    ..LVHITTESTINFO::default()
                };
                usize::try_from(send_with(self.list, LVM_SUBITEMHITTEST, 0, &mut hit)).ok()
            };
            self.list_menu(point, row)
        };
        // The menu ran a message loop; the host may have closed the view.
        // SAFETY: Checks the view's own window.
        if !unsafe { IsWindow(Some(self.window)) }.as_bool() {
            return;
        }
        if let Some((command, row)) = command {
            self.command(command, row);
        }
    }

    fn dpi(&self) -> u32 {
        self.state.try_borrow().map_or(96, |state| state.dpi)
    }

    fn in_header(&self, point: POINT) -> bool {
        let mut rect = RECT::default();
        // SAFETY: A writable RECT and the header's screen bounds.
        unsafe { GetWindowRect(self.header, &mut rect).is_ok() && PtInRect(&rect, point).as_bool() }
    }

    fn header_menu(&self, point: POINT) -> Option<(u32, Option<usize>)> {
        let columns = preferences(|preferences| preferences.columns);
        let menu = Menu::new()?;
        menu.item(CMD_FIT, "Size all columns to &fit", false, false);
        menu.separator();
        for (index, column) in Column::ALL.iter().enumerate() {
            menu.item(
                CMD_COLUMN + index as u32,
                column.title(),
                columns.contains(*column),
                !column.optional(),
            );
        }
        menu.track(self.window, point)
            .map(|command| (command, None))
    }

    fn list_menu(&self, point: POINT, row: Option<usize>) -> Option<(u32, Option<usize>)> {
        let (show_hidden, sort, columns) = preferences(|preferences| {
            (
                preferences.show_hidden,
                preferences.sort,
                preferences.columns,
            )
        });
        let folder = row.and_then(|row| {
            let state = self.state.try_borrow().ok()?;
            let target = state.outline.rows().get(row)?;
            target.expandable.then_some(target.expanded)
        });
        let loaded = self
            .state
            .try_borrow()
            .is_ok_and(|state| state.loaded.is_some() && !state.outline.rows().is_empty());
        let menu = Menu::new()?;
        if let Some(expanded) = folder {
            menu.item(
                CMD_TOGGLE,
                if expanded { "&Collapse" } else { "&Expand" },
                false,
                false,
            );
            menu.default(CMD_TOGGLE);
            menu.separator();
        }
        let sort_menu = Menu::new()?;
        let visible = columns.visible();
        for column in &visible {
            sort_menu.item(CMD_SORT + *column as u32, column.title(), false, false);
        }
        sort_menu.separator();
        sort_menu.item(CMD_ASCENDING, "&Ascending", false, false);
        sort_menu.item(CMD_DESCENDING, "&Descending", false, false);
        sort_menu.radio(
            CMD_SORT,
            CMD_SORT + Column::ALL.len() as u32,
            CMD_SORT + sort.column as u32,
        );
        sort_menu.radio(
            CMD_ASCENDING,
            CMD_DESCENDING,
            if sort.ascending {
                CMD_ASCENDING
            } else {
                CMD_DESCENDING
            },
        );
        menu.submenu(sort_menu, "Sort &by");
        menu.separator();
        menu.item(CMD_EXPAND_ALL, "E&xpand all", false, !loaded);
        menu.item(CMD_COLLAPSE_ALL, "Co&llapse all", false, !loaded);
        menu.separator();
        menu.item(CMD_HIDDEN, "Show &hidden items", show_hidden, false);
        menu.track(self.window, point).map(|command| (command, row))
    }

    fn command(&self, command: u32, row: Option<usize>) {
        match command {
            CMD_TOGGLE => {
                if let Some(row) = row {
                    self.toggle(row);
                }
            }
            CMD_FIT => self.fit_columns(),
            CMD_HIDDEN => {
                let show_hidden = preferences(|preferences| preferences.show_hidden);
                self.set_show_hidden(!show_hidden);
            }
            CMD_EXPAND_ALL => {
                self.rebuild(|outline, model, shell| outline.expand_everything(model, shell));
            }
            CMD_COLLAPSE_ALL => {
                self.rebuild(|outline, model, shell| outline.collapse_everything(model, shell));
            }
            CMD_ASCENDING | CMD_DESCENDING => {
                let mut sort = preferences(|preferences| preferences.sort);
                sort.ascending = command == CMD_ASCENDING;
                self.set_sort(sort);
            }
            _ if (CMD_COLUMN..CMD_COLUMN + Column::ALL.len() as u32).contains(&command) => {
                self.toggle_column(Column::ALL[(command - CMD_COLUMN) as usize]);
            }
            _ if (CMD_SORT..CMD_SORT + Column::ALL.len() as u32).contains(&command) => {
                let column = Column::ALL
                    .into_iter()
                    .find(|column| CMD_SORT + *column as u32 == command);
                if let Some(column) = column {
                    let mut sort = preferences(|preferences| preferences.sort);
                    sort.column = column;
                    self.set_sort(sort);
                }
            }
            _ => {}
        }
    }

    /// Header text in dark mode: the dark header theme keeps dark text.
    fn header_draw(&self, lparam: LPARAM) -> Option<LRESULT> {
        let palette = self.state.try_borrow().ok()?.palette;
        if !palette.dark || palette.high_contrast {
            return None;
        }
        // SAFETY: NM_CUSTOMDRAW from a header carries an NMCUSTOMDRAW.
        let draw = unsafe { &*(lparam.0 as *const NMCUSTOMDRAW) };
        if draw.dwDrawStage == CDDS_PREPAINT {
            return Some(LRESULT(CDRF_NOTIFYITEMDRAW as isize));
        }
        if draw.dwDrawStage == CDDS_ITEMPREPAINT {
            // SAFETY: The header's DC for this item.
            unsafe { SetTextColor(draw.hdc, palette.text) };
            return Some(LRESULT(CDRF_DODEFAULT as isize));
        }
        None
    }

    /// The check box in dark mode: the themed box, then the label in the
    /// palette's text color. The light theme draws it unchanged.
    fn draw_check(&self, lparam: LPARAM) -> Option<LRESULT> {
        let (palette, dpi) = {
            let state = self.state.try_borrow().ok()?;
            (state.palette, state.dpi)
        };
        if !palette.dark || palette.high_contrast {
            return None;
        }
        // SAFETY: NM_CUSTOMDRAW from a button carries an NMCUSTOMDRAW.
        let draw = unsafe { &*(lparam.0 as *const NMCUSTOMDRAW) };
        if draw.dwDrawStage != CDDS_PREPAINT {
            return Some(LRESULT(CDRF_DODEFAULT as isize));
        }
        let checked = send(self.hidden, BM_GETCHECK, 0, 0) == BST_CHECKED.0 as isize;
        let base = if draw.uItemState.contains(CDIS_DISABLED) {
            CBS_UNCHECKEDDISABLED
        } else if draw.uItemState.contains(CDIS_SELECTED) {
            CBS_UNCHECKEDPRESSED
        } else if draw.uItemState.contains(CDIS_HOT) {
            CBS_UNCHECKEDHOT
        } else {
            CBS_UNCHECKEDNORMAL
        };
        let state = base.0 + if checked { 4 } else { 0 };
        let mut label: Vec<u16> = "Show hidden items".encode_utf16().collect();
        // SAFETY: Draws into the button's DC for this paint: the
        // background, the themed box from the button's own theme, and the
        // label; the theme handle is closed before returning.
        unsafe {
            let brush = Brush::new(palette.background);
            FillRect(draw.hdc, &draw.rc, brush.0);
            let theme = OpenThemeData(Some(self.hidden), w!("Button"));
            let box_side = if theme.is_invalid() {
                scale(13, dpi)
            } else {
                GetThemePartSize(theme, Some(draw.hdc), BP_CHECKBOX.0, state, None, TS_DRAW)
                    .map_or(scale(13, dpi), |size| size.cy)
            };
            let top = draw.rc.top + (draw.rc.bottom - draw.rc.top - box_side) / 2;
            let square = RECT {
                left: draw.rc.left,
                top,
                right: draw.rc.left + box_side,
                bottom: top + box_side,
            };
            if !theme.is_invalid() {
                let _ = DrawThemeBackground(theme, draw.hdc, BP_CHECKBOX.0, state, &square, None);
                let _ = CloseThemeData(theme);
            }
            let mut text_rect = RECT {
                left: square.right + scale(4, dpi),
                ..draw.rc
            };
            SetBkMode(draw.hdc, TRANSPARENT);
            SetTextColor(draw.hdc, palette.text);
            DrawTextW(
                draw.hdc,
                &mut label,
                &mut text_rect,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            if draw.uItemState.contains(CDIS_FOCUS)
                && draw.uItemState.contains(CDIS_SHOWKEYBOARDCUES)
            {
                let mut focus = text_rect;
                DrawTextW(
                    draw.hdc,
                    &mut label,
                    &mut focus,
                    DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT,
                );
                let height = focus.bottom - focus.top;
                focus.top = text_rect.top + (text_rect.bottom - text_rect.top - height) / 2;
                focus.bottom = focus.top + height;
                let _ = DrawFocusRect(draw.hdc, &focus);
            }
        }
        Some(LRESULT(CDRF_SKIPDEFAULT as isize))
    }
}

/// A native popup menu, destroyed on drop unless it became a submenu.
struct Menu(Cell<Option<HMENU>>);

impl Menu {
    fn new() -> Option<Self> {
        // SAFETY: Creates a menu owned by this value.
        unsafe { CreatePopupMenu() }
            .ok()
            .map(|menu| Self(Cell::new(Some(menu))))
    }

    fn handle(&self) -> Option<HMENU> {
        self.0.get()
    }

    fn item(&self, id: u32, label: &str, checked: bool, grayed: bool) {
        let Some(menu) = self.handle() else {
            return;
        };
        let label = wide(label);
        let mut flags = MF_STRING;
        if checked {
            flags |= MF_CHECKED;
        }
        if grayed {
            flags |= MF_GRAYED;
        }
        // SAFETY: A live menu and a NUL-terminated label the menu copies.
        let _ = unsafe { AppendMenuW(menu, flags, id as usize, PCWSTR(label.as_ptr())) };
    }

    fn separator(&self) {
        if let Some(menu) = self.handle() {
            // SAFETY: A live menu; a separator has no label.
            let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
        }
    }

    fn radio(&self, first: u32, last: u32, checked: u32) {
        if let Some(menu) = self.handle() {
            // SAFETY: A live menu; items outside the range are untouched.
            let _ = unsafe { CheckMenuRadioItem(menu, first, last, checked, 0) };
        }
    }

    fn default(&self, id: u32) {
        if let Some(menu) = self.handle() {
            // SAFETY: A live menu and one of its command IDs.
            let _ = unsafe { SetMenuDefaultItem(menu, id, 0) };
        }
    }

    /// Append `submenu`, which this menu then owns.
    fn submenu(&self, submenu: Menu, label: &str) {
        let (Some(menu), Some(child)) = (self.handle(), submenu.0.take()) else {
            return;
        };
        let label = wide(label);
        // SAFETY: Two live menus; the parent destroys the child with it.
        let appended =
            unsafe { AppendMenuW(menu, MF_POPUP, child.0 as usize, PCWSTR(label.as_ptr())) };
        if appended.is_err() {
            // SAFETY: The child was not attached, so it is still ours.
            let _ = unsafe { DestroyMenu(child) };
        }
    }

    /// Show the menu at `point` and return the chosen command.
    fn track(&self, owner: HWND, point: POINT) -> Option<u32> {
        let menu = self.handle()?;
        // SAFETY: Reads a system metric.
        let right = unsafe { GetSystemMetrics(SM_MENUDROPALIGNMENT) } != 0;
        let align = if right { TPM_RIGHTALIGN } else { TPM_LEFTALIGN };
        // SAFETY: A live menu and owner window; TPM_RETURNCMD returns the
        // command instead of posting it.
        let command = unsafe {
            TrackPopupMenuEx(
                menu,
                (TPM_RETURNCMD | TPM_RIGHTBUTTON | align).0,
                point.x,
                point.y,
                owner,
                None,
            )
        };
        u32::try_from(command.0)
            .ok()
            .filter(|command| *command != 0)
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        if let Some(menu) = self.0.take() {
            // SAFETY: A menu this value still owns.
            let _ = unsafe { DestroyMenu(menu) };
        }
    }
}
