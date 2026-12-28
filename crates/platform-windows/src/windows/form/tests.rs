//! Real form windows, driven with the messages that their controls get from
//! the mouse and the keyboard. The owner window runs on a thread of its own,
//! like the archive window.

mod assistant;

use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use arcforge_form::{
    Accept, Column, Control as Value, Form, FormEvent, Order, Page, Row, Search, Table,
    TableButton, TableRow,
};
use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::MapWindowPoints;
use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, EM_GETRECT, EM_GETSEL, EM_LINEINDEX, EM_POSFROMCHAR, EM_SETSEL, HDF_SORTDOWN,
    HDF_SORTUP, HDI_FORMAT, HDITEMW, HDM_GETITEMCOUNT, HDM_GETITEMW, LVIF_TEXT, LVIR_BOUNDS,
    LVIS_STATEIMAGEMASK, LVITEMW, LVM_GETBKCOLOR, LVM_GETCOUNTPERPAGE, LVM_GETHEADER,
    LVM_GETITEMCOUNT, LVM_GETITEMRECT, LVM_GETITEMSTATE, LVM_GETITEMTEXTW, LVM_GETNEXTITEM,
    LVM_GETTOPINDEX, LVM_SCROLL, LVM_SETITEMTEXTW, LVNI_SELECTED,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardState, IsWindowEnabled, SetKeyboardState, VIRTUAL_KEY, VK_CONTROL, VK_DOWN,
    VK_ESCAPE, VK_F, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, BS_TYPEMASK, CB_GETCURSEL, CB_SHOWDROPDOWN,
    CreateWindowExW, DestroyWindow, DispatchMessageW, GUITHREADINFO, GW_CHILD, GW_HWNDNEXT,
    GWL_STYLE, GetClassNameW, GetClientRect, GetDlgItem, GetGUIThreadInfo, GetMessageW, GetParent,
    GetScrollInfo, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsWindow, MINMAXINFO, MSG, PostMessageW,
    PostThreadMessageW, SB_VERT, SCROLLINFO, SIF_PAGE, SIF_RANGE, SPI_GETWORKAREA, SW_SHOW,
    SWP_NOMOVE, SWP_NOZORDER, SendMessageW, SetWindowPos, ShowWindow, SystemParametersInfoW,
    WM_APP, WM_CHAR, WM_CLOSE, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_NEXTDLGCTL, WM_NULL, WM_QUIT, WM_SETTEXT, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

use super::FormWindow;
use super::controls::wide;
use super::dark;
use super::session::{ACCEPT, CLOSE, PAGES, SEARCH};
use crate::OwnerWindow;
use crate::windows::dialog_tests::Desktop;

const LIMIT: Duration = Duration::from_secs(10);

/// An input method has unfinished text in every field. A test system has no
/// input method to ask.
pub(super) static COMPOSES: AtomicBool = AtomicBool::new(false);

type Job = Box<dyn FnOnce() + Send>;

/// An owner window with a message loop on its own thread.
struct Owner {
    window: OwnerWindow,
    thread: u32,
    jobs: Sender<Job>,
}

impl Owner {
    fn new() -> Self {
        let (jobs, for_thread) = mpsc::channel::<Job>();
        let (made, maker) = mpsc::channel();
        std::thread::spawn(move || {
            // SAFETY: A plain window of a system class on this thread, whose
            // messages this loop dispatches.
            unsafe {
                let window = CreateWindowExW(
                    0,
                    wide("STATIC").as_ptr(),
                    wide("Archive").as_ptr(),
                    WS_OVERLAPPEDWINDOW,
                    40,
                    40,
                    1200,
                    900,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null(),
                );
                // Windows replaces the first of these calls in a process with
                // how the process was started, which is hidden here.
                ShowWindow(window, SW_SHOW);
                ShowWindow(window, SW_SHOW);
                made.send((window as OwnerWindow, GetCurrentThreadId()))
                    .unwrap();
                let mut message = MSG::default();
                while GetMessageW(&raw mut message, null_mut(), 0, 0) > 0 {
                    if message.hwnd.is_null() && message.message == WM_APP {
                        while let Ok(job) = for_thread.try_recv() {
                            job();
                        }
                    } else {
                        DispatchMessageW(&raw const message);
                    }
                }
            }
        });
        let (window, thread) = maker.recv_timeout(LIMIT).unwrap();
        assert_ne!(window, 0, "the test could not create an owner window");
        Self {
            window,
            thread,
            jobs,
        }
    }

    /// Run `job` on the owner's thread, as the archive window's code runs.
    fn run<T: Send + 'static>(&self, job: impl FnOnce() -> T + Send + 'static) -> T {
        let (answer, answered) = mpsc::channel();
        self.jobs
            .send(Box::new(move || {
                let _ = answer.send(job());
            }))
            .unwrap();
        // SAFETY: Posts a message without parameters.
        unsafe { PostThreadMessageW(self.thread, WM_APP, 0, 0) };
        answered
            .recv_timeout(LIMIT)
            .expect("the owner's thread did not come back")
    }

    fn is_on(&self) -> bool {
        enabled(self.window)
    }

    fn destroy(&self) {
        let window = self.window;
        // SAFETY: Runs on the window's own thread.
        self.run(move || unsafe { DestroyWindow(window as HWND) });
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let window = self.window;
        let (done, gone) = mpsc::channel();
        let _ = self.jobs.send(Box::new(move || {
            // SAFETY: Runs on the window's own thread.
            unsafe { DestroyWindow(window as HWND) };
            let _ = done.send(());
        }));
        // SAFETY: Posts messages without parameters.
        unsafe { PostThreadMessageW(self.thread, WM_APP, 0, 0) };
        let _ = gone.recv_timeout(LIMIT);
        unsafe { PostThreadMessageW(self.thread, WM_QUIT, 0, 0) };
    }
}

/// An open form window and what it reported.
struct Shown {
    window: Option<FormWindow>,
    dialog: OwnerWindow,
    events: Receiver<FormEvent>,
    /// How many texts the window has reported.
    edits: Arc<AtomicU64>,
    owner: Owner,
    _desktop: Rc<Desktop>,
}

impl Shown {
    fn new(form: Form) -> Self {
        Self::with(form, false, super::FONT_POINTS)
    }

    fn with(form: Form, modal: bool, points: u16) -> Self {
        Self::on_desktop(&Desktop::acquire(), form, modal, points)
    }

    fn on_desktop(desktop: &Rc<Desktop>, form: Form, modal: bool, points: u16) -> Self {
        let owner = Owner::new();
        let (sender, events) = mpsc::channel();
        let edits = Arc::new(AtomicU64::new(0));
        let reported = Arc::clone(&edits);
        let handle = owner.window;
        // Like the archive window, the owner opens the form and goes on.
        let window = owner
            .run(move || {
                FormWindow::open_with_font(handle, form, modal, points, move |event| {
                    if event.is_text() {
                        reported.fetch_add(1, Ordering::SeqCst);
                    }
                    let _ = sender.send(event);
                })
            })
            .unwrap();
        let mut dialog = 0;
        until("the form window", || {
            assert_eq!(window.error(), None);
            dialog = window.window().unwrap_or_default();
            visible(dialog)
        });
        let shown = Self {
            window: Some(window),
            dialog,
            events,
            edits,
            owner,
            _desktop: Rc::clone(desktop),
        };
        // The window is visible before a control gets the focus.
        until("a focused control", || {
            ![0, dialog].contains(&shown.focused())
        });
        shown.settle();
        shown
    }

    fn window(&self) -> &FormWindow {
        self.window.as_ref().unwrap()
    }

    /// Wait until the window has handled everything that was sent to it.
    fn settle(&self) {
        until("the mailbox", || {
            let mail = self.window().link.mail();
            mail.form.is_none() && !mail.posted
        });
        for _ in 0..3 {
            // A posted message of the window itself comes before this one.
            // SAFETY: A message without meaning or parameters.
            unsafe { PostMessageW(self.dialog as HWND, WM_NULL, 0, 0) };
            send(self.dialog, WM_NULL, 0, 0);
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// Answer with `form` after every event so far.
    fn update(&self, form: &Form) {
        self.answer(form, self.edits.load(Ordering::SeqCst));
    }

    /// Answer with a form from after `edits` texts.
    fn answer(&self, form: &Form, edits: u64) {
        let form = form.clone();
        self.window().update(Form { edits, ..form });
        self.settle();
    }

    #[track_caller]
    fn next(&self) -> FormEvent {
        self.events.recv_timeout(LIMIT).expect("no event came")
    }

    /// The next event, when it is the only one.
    #[track_caller]
    fn only(&self) -> FormEvent {
        let event = self.next();
        self.nothing();
        event
    }

    #[track_caller]
    fn nothing(&self) {
        self.settle();
        if let Ok(event) = self.events.try_recv() {
            panic!("the window also reported {event:?}");
        }
    }

    /// The thread ends and reports nothing more.
    #[track_caller]
    fn ends(&self) {
        let after = self.events.recv_timeout(LIMIT);
        assert_eq!(after, Err(RecvTimeoutError::Disconnected));
    }

    fn item(&self, id: usize) -> OwnerWindow {
        // SAFETY: Looks up a child of a live dialog.
        let item = unsafe { GetDlgItem(self.dialog as HWND, id as i32) };
        assert!(!item.is_null(), "the window has no control {id}");
        item as OwnerWindow
    }

    fn pane(&self) -> OwnerWindow {
        let panes = children(self.dialog);
        panes
            .into_iter()
            .find(|&child| class(child) == "#32770")
            .expect("the pane")
    }

    /// The control with `text`, or the one after the label with `text`.
    fn named(&self, text: &str) -> OwnerWindow {
        let controls = children(self.pane());
        let at = controls
            .iter()
            .position(|&child| visible(child) && plain(child) == text)
            .unwrap_or_else(|| panic!("no control says {text}"));
        if class(controls[at]) == "Static" {
            controls[at + 1]
        } else {
            controls[at]
        }
    }

    /// The control after the hidden label with `text`.
    fn named_field(&self, text: &str) -> OwnerWindow {
        let controls = children(self.pane());
        let label = controls
            .iter()
            .position(|&child| !visible(child) && plain(child) == text)
            .unwrap_or_else(|| panic!("no hidden label says {text}"));
        controls[label + 1]
    }

    fn of_class(&self, name: &str) -> Vec<OwnerWindow> {
        let controls = children(self.dialog).into_iter();
        controls
            .chain(children(self.pane()))
            .filter(|&child| class(child) == name)
            .collect()
    }

    fn list(&self) -> OwnerWindow {
        let mut controls = children(self.pane()).into_iter();
        let list = controls.find(|&child| class(child) == "SysListView32");
        list.expect("a table")
    }

    fn focused(&self) -> OwnerWindow {
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` states its size and receives plain handles.
        unsafe {
            let thread = GetWindowThreadProcessId(self.dialog as HWND, null_mut());
            assert_ne!(GetGUIThreadInfo(thread, &raw mut info), 0);
        }
        info.hwndFocus as OwnerWindow
    }

    #[track_caller]
    fn focus(&self, control: OwnerWindow) {
        send(self.dialog, WM_NEXTDLGCTL, control as usize, 1);
        assert_eq!(self.focused(), control, "the control took no focus");
    }

    /// Press a key where the focus is. It passes the message loop.
    #[track_caller]
    fn key(&self, key: VIRTUAL_KEY) {
        let focus = self.focused();
        assert_ne!(focus, 0, "another window took the focus");
        // SAFETY: The message carries a virtual key code.
        unsafe { PostMessageW(focus as HWND, WM_KEYDOWN, usize::from(key), 0) };
        send(self.dialog, WM_NULL, 0, 0);
        std::thread::sleep(Duration::from_millis(30));
    }

    /// Replace the text of a field, as typing does.
    fn type_in(&self, field: OwnerWindow, text: &str) {
        self.focus(field);
        let text = wide(text);
        // SAFETY: The field copies the terminated string.
        unsafe { SendMessageW(field as HWND, WM_SETTEXT, 0, text.as_ptr() as isize) };
        self.settle();
    }

    fn selected(&self) -> Option<usize> {
        selected_in(self.list())
    }

    /// The page that the list of pages shows as selected.
    fn page(&self) -> Option<usize> {
        selected_in(self.item(PAGES))
    }

    fn rows(&self) -> usize {
        send(self.list(), LVM_GETITEMCOUNT, 0, 0) as usize
    }

    fn cell(&self, row: usize, column: i32) -> String {
        let mut buffer = [0_u16; 260];
        let mut item = LVITEMW {
            mask: LVIF_TEXT,
            iSubItem: column,
            pszText: buffer.as_mut_ptr(),
            cchTextMax: buffer.len() as i32,
            ..LVITEMW::default()
        };
        // SAFETY: Both threads are in this process, so the list can fill the
        // buffer of the waiting caller.
        let length = unsafe {
            SendMessageW(
                self.list() as HWND,
                LVM_GETITEMTEXTW,
                row,
                (&raw mut item) as isize,
            )
        };
        String::from_utf16_lossy(&buffer[..length as usize])
    }

    /// Change a cell behind the window's back.
    fn mark(&self, row: usize, column: i32, text: &str) {
        let mut text = wide(text);
        let item = LVITEMW {
            iSubItem: column,
            pszText: text.as_mut_ptr(),
            ..LVITEMW::default()
        };
        let list = self.list() as HWND;
        // SAFETY: As for `cell`; the list copies the string.
        unsafe { SendMessageW(list, LVM_SETITEMTEXTW, row, (&raw const item) as isize) };
    }

    /// Click a row of the list, `x` pixels from its start.
    fn click_row(&self, row: usize, x: i32, messages: &[u32]) {
        self.click_item(self.list(), row, x, messages);
    }

    fn click_item(&self, list: OwnerWindow, row: usize, x: i32, messages: &[u32]) {
        let mut place = RECT {
            left: LVIR_BOUNDS as i32,
            ..RECT::default()
        };
        // SAFETY: As for `cell`.
        unsafe {
            SendMessageW(
                list as HWND,
                LVM_GETITEMRECT,
                row,
                (&raw mut place) as isize,
            )
        };
        click(list, x, (place.top + place.bottom) / 2, messages);
        self.settle();
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        // Also after a failed check, so that the owner's thread can end.
        self.window.take();
    }
}

fn selected_in(list: OwnerWindow) -> Option<usize> {
    let state = LVNI_SELECTED as isize;
    usize::try_from(send(list, LVM_GETNEXTITEM, usize::MAX, state)).ok()
}

const CLICK: &[u32] = &[WM_LBUTTONDOWN, WM_LBUTTONUP];
const DOUBLE_CLICK: &[u32] = &[WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, WM_LBUTTONUP];

fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn send(window: OwnerWindow, message: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: The messages used here carry plain numbers. The call returns
    // once the window's thread has handled it.
    unsafe { SendMessageW(window as HWND, message, wparam, lparam) }
}

/// Send mouse messages at a point. The list tracks a pressed button in a loop
/// of its own, so the messages are posted.
fn click(window: OwnerWindow, x: i32, y: i32, messages: &[u32]) {
    let point = (x & 0xffff) as isize | ((y & 0xffff) as isize) << 16;
    for &message in messages {
        // SAFETY: The messages carry a position.
        unsafe { PostMessageW(window as HWND, message, 0, point) };
    }
    std::thread::sleep(Duration::from_millis(40));
}

fn enabled(window: OwnerWindow) -> bool {
    // SAFETY: Reads the state of a window.
    unsafe { IsWindowEnabled(window as HWND) != 0 }
}

/// Whether the window itself is shown. `IsWindowVisible` also asks whether
/// its desktop is, which is not so in a container.
fn visible(window: OwnerWindow) -> bool {
    style(window) & WS_VISIBLE != 0
}

fn style(window: OwnerWindow) -> u32 {
    // SAFETY: Reads a window style.
    unsafe { GetWindowLongPtrW(window as HWND, GWL_STYLE) as u32 }
}

fn alive(window: OwnerWindow) -> bool {
    // SAFETY: Checks a handle.
    unsafe { IsWindow(window as HWND) != 0 }
}

/// The direct children in Tab order.
fn children(parent: OwnerWindow) -> Vec<OwnerWindow> {
    let mut found = Vec::new();
    // SAFETY: Walks the children of a live window, which the idle window
    // does not change meanwhile.
    let mut child = unsafe { GetWindow(parent as HWND, GW_CHILD) };
    while !child.is_null() {
        found.push(child as OwnerWindow);
        // SAFETY: As above.
        child = unsafe { GetWindow(child, GW_HWNDNEXT) };
    }
    found
}

fn class(window: OwnerWindow) -> String {
    let mut buffer = [0_u16; 64];
    // SAFETY: Writes at most the buffer's length.
    let length = unsafe { GetClassNameW(window as HWND, buffer.as_mut_ptr(), 64) };
    String::from_utf16_lossy(&buffer[..length as usize])
}

fn text(window: OwnerWindow) -> String {
    // SAFETY: The buffer has the length that Windows reports and room for
    // the terminator.
    unsafe {
        let length = GetWindowTextLengthW(window as HWND) as usize;
        let mut buffer = vec![0_u16; length + 1];
        let length = GetWindowTextW(
            window as HWND,
            buffer.as_mut_ptr(),
            i32::try_from(buffer.len()).unwrap(),
        );
        String::from_utf16_lossy(&buffer[..length as usize])
    }
}

/// The text without the marks of access keys.
fn plain(window: OwnerWindow) -> String {
    text(window)
        .replace("&&", "\u{1}")
        .replace('&', "")
        .replace('\u{1}', "&")
}

/// The rectangle of `window` in the coordinates of `parent`.
fn rect(window: OwnerWindow, parent: OwnerWindow) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: A RECT is two points, which the call maps in place.
    unsafe {
        assert_ne!(GetWindowRect(window as HWND, &raw mut rect), 0);
        MapWindowPoints(
            null_mut(),
            parent as HWND,
            (&raw mut rect).cast::<POINT>(),
            2,
        );
    }
    rect
}

fn client(window: OwnerWindow) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: Reads the size of a live window.
    unsafe { GetClientRect(window as HWND, &raw mut rect) };
    rect
}

fn row(key: u16, label: &str, detail: &str, control: Value) -> Row {
    Row {
        key,
        label: label.into(),
        detail: detail.into(),
        keywords: &[],
        icon_choices: None,
        enabled: true,
        control,
    }
}

const THEME: u16 = 1;
const HIDDEN: u16 = 2;
const RESET: u16 = 3;
const FOLDER: u16 = 4;
const FORMATS: u16 = 5;
const MARK: u16 = 6;

fn button_row(key: u16, title: &str) -> Row {
    let title = title.into();
    row(key, "", "", Value::Button { title })
}

fn text_row(key: u16, label: &str, value: &str) -> Row {
    let control = Value::Text {
        value: value.into(),
        hint: "The archive's folder".into(),
        live: false,
    };
    row(key, label, "Empty means the archive's own folder.", control)
}

fn formats() -> Table {
    let names = ["ZIP", "7z", "RAR"];
    Table {
        columns: vec![
            Column {
                title: "Format".into(),
                width: 70,
                ..Column::default()
            },
            Column {
                title: "Opens".into(),
                width: 30,
                ..Column::default()
            },
        ],
        rows: names
            .iter()
            .zip(10..)
            .map(|(name, key)| TableRow {
                key,
                cells: vec![(*name).into(), "Yes".into()],
                checked: *name == "ZIP",
                detail: format!("{name} files open in ArcForge.\nSecond line."),
                keywords: String::new(),
                enabled: true,
            })
            .collect(),
        selected: None,
        filters: vec!["All formats".into(), "Enabled".into()],
        filter: 0,
        checkable: true,
        buttons: vec![
            TableButton {
                key: 1,
                title: "Restore defaults".into(),
                enabled: true,
            },
            TableButton {
                key: 2,
                title: "Move up".into(),
                enabled: false,
            },
        ],
        empty: "No format is enabled.".into(),
        shows_detail: true,
        ..Table::default()
    }
}

/// The page with the formats as Settings has it: with a search field, and
/// titles that sort the list.
fn sortable() -> Form {
    let mut form = settings();
    form.page = 1;
    let table = table(&mut form);
    table.checkable = false;
    table.sortable = true;
    table.search = Some(Search {
        hint: "Search formats".into(),
        text: String::new(),
    });
    let extensions = [".zip, .jar", ".7z", ".rar, .r00"];
    for (row, extensions) in table.rows.iter_mut().zip(extensions) {
        row.cells[1] = extensions.into();
    }
    table.columns[1].title = "Extensions".into();
    form
}

fn settings() -> Form {
    Form {
        title: "Settings".into(),
        subtitle: String::new(),
        pages: vec![
            Page {
                title: "General".into(),
                symbol: "gearshape",
                rows: vec![
                    Row::heading("Files & folders"),
                    row(
                        THEME,
                        "Appearance",
                        "Follows Windows unless you choose otherwise.",
                        Value::Choice {
                            options: vec!["System".into(), "Light".into(), "Dark".into()],
                            selected: 0,
                        },
                    ),
                    row(
                        HIDDEN,
                        "Show hidden files",
                        "Lists names that start with a dot.",
                        Value::Toggle(false),
                    ),
                    button_row(RESET, "Reset workspace settings…"),
                ],
                ..Page::default()
            },
            Page {
                title: "Extracting".into(),
                symbol: "tray",
                rows: vec![
                    text_row(FOLDER, "Destination", ""),
                    row(
                        MARK,
                        "Keep the download mark on extracted files",
                        "",
                        Value::Toggle(true),
                    ),
                    row(FORMATS, "Formats", "", Value::Table(formats())),
                ],
                ..Page::default()
            },
        ],
        page: 0,
        search_hint: "Search settings".into(),
        accept: None,
        assistant: None,
        edits: 0,
    }
}

fn table_window(rows: Vec<TableRow>) -> Form {
    let table = Table {
        rows,
        checkable: false,
        ..formats()
    };
    Form {
        title: "Activity".into(),
        pages: vec![Page {
            title: "Activity".into(),
            symbol: "",
            rows: vec![row(FORMATS, "Activity", "", Value::Table(table))],
            ..Page::default()
        }],
        search_hint: "Filter".into(),
        ..Form::default()
    }
}

const RULES: u16 = 50;
const AFFECTED: u16 = 51;
const VALUE: u16 = 55;

/// One page with two lists, as Select by filter is: the rules, the fields of
/// the selected rule, and what the rules take.
fn rules_window() -> Form {
    let lines = |lines: &[&[&str]]| {
        lines
            .iter()
            .zip(1..)
            .map(|(cells, key)| TableRow {
                key,
                cells: cells.iter().map(|cell| (*cell).into()).collect(),
                enabled: true,
                ..TableRow::default()
            })
            .collect()
    };
    let columns = |columns: &[(&str, u8)]| {
        columns
            .iter()
            .map(|(title, width)| Column {
                title: (*title).into(),
                width: *width,
                ..Column::default()
            })
            .collect()
    };
    let buttons = |titles: &[&str]| {
        titles
            .iter()
            .zip(1..)
            .map(|(title, key)| TableButton {
                key,
                title: (*title).into(),
                enabled: true,
            })
            .collect()
    };
    const PHOTO: &[&str] = &["photos/2026/a.jpg", "JPEG image", "2.1 MB", "In photos"];
    let mut name = text_row(53, "Save as", "");
    name.detail.clear();
    if let Value::Text { hint, .. } = &mut name.control {
        *hint = "Name for a new saved filter".into();
    }
    let mut rule = text_row(VALUE, "Value", "photos");
    if let Value::Text { live, .. } = &mut rule.control {
        *live = true;
    }
    rule.detail = "The name of the file or folder, without its path.".into();
    Form {
        title: "Select by filter".into(),
        pages: vec![Page {
            title: "Select by filter".into(),
            symbol: "",
            rows: vec![
                row(
                    52,
                    "Filter",
                    "",
                    Value::Choice {
                        options: vec!["New filter".into(), "Holiday photos".into()],
                        selected: 1,
                    },
                ),
                name,
                row(
                    RULES,
                    "Rules",
                    "A folder that matches brings everything in it. Select a rule to change it.",
                    Value::Table(Table {
                        columns: columns(&[("", 100)]),
                        rows: lines(&[
                            &["Take entries that match all of these:"],
                            &["    Name is “photos”"],
                            &["Leave out entries that match any of these:"],
                            &["    Name matches pattern “*.txt”"],
                        ]),
                        selected: Some(1),
                        buttons: buttons(&[
                            "Add rule",
                            "Add group",
                            "Remove",
                            "Start over",
                            "Save changes",
                        ]),
                        short: true,
                        ..Table::default()
                    }),
                ),
                row(
                    54,
                    "Rule",
                    "",
                    Value::Choice {
                        options: vec!["Name is".into(), "Name matches regular expression".into()],
                        selected: 0,
                    },
                ),
                rule,
                row(56, "Match case", "", Value::Toggle(false)),
                row(
                    AFFECTED,
                    "Affected entries: 28 files and 2 folders, 61.3 MB",
                    "28 of the files are taken through a matching folder.",
                    Value::Table(Table {
                        columns: columns(&[("Path", 50), ("Kind", 16), ("Size", 12), ("Why", 22)]),
                        rows: lines(&[PHOTO; 30]),
                        filters: vec!["Affected (30)".into(), "Undecided (2)".into()],
                        buttons: buttons(&["Select", "Extract…", "Delete"]),
                        ..Table::default()
                    }),
                ),
            ],
            ..Page::default()
        }],
        ..Form::default()
    }
}

fn control(form: &mut Form, key: u16) -> &mut Row {
    form.pages
        .iter_mut()
        .flat_map(|page| &mut page.rows)
        .find(|row| row.key == key)
        .unwrap()
}

fn table(form: &mut Form) -> &mut Table {
    match &mut control(form, FORMATS).control {
        Value::Table(table) => table,
        _ => unreachable!(),
    }
}

#[test]
fn form_controls_report_once_and_updates_report_nothing() {
    let mut form = settings();
    let shown = Shown::new(form.clone());
    assert_eq!(
        shown.focused(),
        shown.item(PAGES),
        "the pages have the focus"
    );

    let toggle = shown.named("Show hidden files");
    click(toggle, 5, 5, CLICK);
    assert_eq!(
        shown.only(),
        FormEvent::Toggle {
            row: HIDDEN,
            on: true
        }
    );
    control(&mut form, HIDDEN).control = Value::Toggle(true);
    shown.update(&form);
    assert_eq!(send(toggle, BM_GETCHECK, 0, 0), BST_CHECKED as isize);

    let theme = shown.named("Appearance");
    shown.focus(theme);
    shown.key(VK_DOWN);
    assert_eq!(
        shown.only(),
        FormEvent::Choose {
            row: THEME,
            option: 1
        }
    );
    // An open list reports the confirmed entry only.
    send(theme, CB_SHOWDROPDOWN, 1, 0);
    shown.key(VK_DOWN);
    shown.key(VK_ESCAPE);
    assert_eq!(send(theme, CB_GETCURSEL, 0, 0), 1, "a canceled choice");
    shown.nothing();
    send(theme, CB_SHOWDROPDOWN, 1, 0);
    shown.key(VK_DOWN);
    shown.key(VK_RETURN);
    assert_eq!(
        shown.only(),
        FormEvent::Choose {
            row: THEME,
            option: 2
        }
    );

    // Two quick clicks on a button count twice.
    click(shown.named("Reset workspace settings…"), 5, 5, DOUBLE_CLICK);
    assert_eq!(shown.next(), FormEvent::Press { row: RESET });
    assert_eq!(shown.only(), FormEvent::Press { row: RESET });

    // The form differs in every value, and the window says nothing.
    form.title = "Preferences".into();
    let theme_row = control(&mut form, THEME);
    theme_row.control = Value::Choice {
        options: vec!["Automatic".into(), "Bright".into()],
        selected: 1,
    };
    theme_row.detail = "Another explanation.".into();
    control(&mut form, HIDDEN).control = Value::Toggle(false);
    control(&mut form, RESET).enabled = false;
    shown.update(&form);
    shown.nothing();
    assert_eq!(text(shown.dialog), "Preferences");
    assert_eq!(
        theme,
        shown.named("Appearance"),
        "the control is still the same"
    );
    assert_eq!(send(theme, CB_GETCURSEL, 0, 0), 1);
    assert_eq!(text(theme), "Bright");
    assert_eq!(send(toggle, BM_GETCHECK, 0, 0), 0);
    assert!(!enabled(shown.named("Reset workspace settings…")));
}

#[test]
fn form_pages_change_at_once_and_follow_the_workspace() {
    let mut form = settings();
    let shown = Shown::new(form.clone());
    let handle = shown.window().window_handle().unwrap().as_raw();
    assert!(
        matches!(handle, RawWindowHandle::Win32(handle) if handle.hwnd.get() == shown.dialog),
        "a question about the form gets its window as the owner"
    );
    shown.key(VK_DOWN);
    assert_eq!(shown.only(), FormEvent::Page(1));
    shown.named("Destination");
    // The answer, and a form from before it.
    shown.update(&form);
    shown.named("Destination");
    form.page = 1;
    shown.update(&form);
    assert_eq!(shown.page(), Some(1));
    assert_eq!(shown.focused(), shown.item(PAGES));
    // The workspace opens another page itself.
    form.page = 0;
    shown.update(&form);
    shown.named("Appearance");
    assert_eq!(shown.page(), Some(0));
    shown.nothing();
    // A click chooses a page, and one under the last page changes nothing.
    let pages = shown.item(PAGES);
    shown.click_item(pages, 1, 20, CLICK);
    assert_eq!(shown.only(), FormEvent::Page(1));
    click(pages, 20, client(pages).bottom - 10, CLICK);
    shown.settle();
    assert_eq!(shown.page(), Some(1));
    shown.named("Destination");
    shown.nothing();
}

#[test]
fn form_search_shows_results_and_returns_to_the_page() {
    let mut form = settings();
    let shown = Shown::new(form.clone());
    let search = shown.item(SEARCH);
    shown.type_in(search, "hidden");
    shown.named("Show hidden files");
    let headings: Vec<String> = children(shown.pane())
        .into_iter()
        .filter(|&child| class(child) == "Static" && visible(child))
        .map(plain)
        .collect();
    assert_eq!(headings, ["General", "Lists names that start with a dot."]);
    assert_eq!(shown.page(), None, "the results belong to no page");
    shown.nothing();

    // An update keeps the search, and a result works like its row.
    control(&mut form, HIDDEN).control = Value::Toggle(true);
    shown.update(&form);
    assert_eq!(text(search), "hidden");
    assert_eq!(shown.focused(), search);
    let toggle = shown.named("Show hidden files");
    assert_eq!(send(toggle, BM_GETCHECK, 0, 0), BST_CHECKED as isize);
    shown.key(VK_RETURN);
    assert_eq!(shown.focused(), toggle, "Return goes to the results");
    shown.key(VK_SPACE);
    // Space presses a check box when it comes up again.
    send(
        toggle,
        windows_sys::Win32::UI::WindowsAndMessaging::WM_KEYUP,
        usize::from(VK_SPACE),
        0,
    );
    assert_eq!(
        shown.only(),
        FormEvent::Toggle {
            row: HIDDEN,
            on: false
        }
    );

    // Ctrl+F returns to the field, and Escape clears it first.
    with_key(shown.dialog, VK_CONTROL, || shown.key(VK_F));
    assert_eq!(shown.focused(), search);
    shown.key(VK_ESCAPE);
    assert_eq!(text(search), "");
    shown.named("Appearance");
    assert_eq!(shown.page(), Some(0));
    shown.nothing();
    shown.type_in(search, "no such thing");
    let message = children(shown.pane())[0];
    assert_eq!(text(message), "No setting matches “no such thing”.");
    shown.key(VK_ESCAPE);
    shown.key(VK_ESCAPE);
    assert_eq!(shown.next(), FormEvent::Closed);
    shown.ends();
}

/// Hold a key down for the message loop of `window` while `act` runs.
fn with_key(window: OwnerWindow, key: VIRTUAL_KEY, act: impl FnOnce()) {
    // SAFETY: Shares the input state with the window's thread, changes one
    // key in it and changes it back.
    unsafe {
        let thread = GetWindowThreadProcessId(window as HWND, null_mut());
        let own = GetCurrentThreadId();
        assert_ne!(AttachThreadInput(own, thread, 1), 0);
        let mut keys = [0_u8; 256];
        GetKeyboardState(keys.as_mut_ptr());
        keys[usize::from(key)] = 0x80;
        SetKeyboardState(keys.as_ptr());
        act();
        keys[usize::from(key)] = 0;
        SetKeyboardState(keys.as_ptr());
        AttachThreadInput(own, thread, 0);
    }
}

#[test]
fn form_updates_keep_the_focus_and_an_unfinished_text() {
    let mut form = settings();
    form.page = 1;
    let shown = Shown::new(form.clone());
    let field = shown.named("Destination");
    shown.type_in(field, "D:\\Extr");
    shown.nothing();

    // In place, and with new controls for another row.
    control(&mut form, MARK).control = Value::Toggle(false);
    control(&mut form, MARK).label = "Keep the mark".into();
    shown.update(&form);
    assert_eq!(field, shown.named("Destination"));
    assert_eq!((shown.focused(), text(field).as_str()), (field, "D:\\Extr"));
    form.pages[1].rows.insert(0, button_row(60, "Choose…"));
    shown.update(&form);
    assert!(!alive(field), "the page has new controls");
    let field = shown.named("Destination");
    assert_eq!((shown.focused(), text(field).as_str()), (field, "D:\\Extr"));
    shown.nothing();

    // Return ends the editing and does not close the window.
    let edit = |text: &str| FormEvent::Edit {
        row: FOLDER,
        text: text.into(),
    };
    shown.key(VK_RETURN);
    assert_eq!(shown.only(), edit("D:\\Extr"));
    // So does leaving the field, once.
    for letter in "\\a".encode_utf16() {
        send(field, WM_CHAR, usize::from(letter), 0);
    }
    let typed = text(field);
    shown.focus(shown.named("Keep the mark"));
    assert_eq!(shown.only(), edit(&typed));
    // The workspace may know better.
    if let Value::Text { value, .. } = &mut control(&mut form, FOLDER).control {
        *value = "D:\\Out".into();
    }
    shown.update(&form);
    assert_eq!(text(field), "D:\\Out");
    // Escape takes back what was typed, and the window stays.
    shown.type_in(field, "nonsense");
    shown.key(VK_ESCAPE);
    assert_eq!(text(field), "D:\\Out");
    shown.nothing();

    // Closing ends the editing too.
    shown.type_in(field, "E:\\");
    // SAFETY: The close box posts this message.
    unsafe { PostMessageW(shown.dialog as HWND, WM_CLOSE, 0, 0) };
    assert_eq!(shown.next(), edit("E:\\"));
    assert_eq!(shown.next(), FormEvent::Closed);
    shown.ends();
}

/// A text that counts while it is typed (#788). The workspace is slower than
/// a fast user, and none of its answers may change what was typed since.
#[test]
fn form_text_counts_while_it_is_typed_and_no_answer_disturbs_it() {
    let mut form = rules_window();
    let answer = |form: &mut Form, text: &str| {
        if let Value::Text { value, .. } = &mut control(form, VALUE).control {
            *value = text.into();
        }
    };
    answer(&mut form, "");
    let shown = Shown::new(form.clone());
    let edit = |row: u16, typed: &str| FormEvent::Edit {
        row,
        text: typed.into(),
    };
    let caret = |field: OwnerWindow| {
        let both = send(field, EM_GETSEL, 0, 0);
        (both & 0xffff, both >> 16)
    };
    let field = shown.named("Value");
    shown.focus(field);
    let letter = |letter: char| {
        send(field, WM_CHAR, u32::from(letter) as usize, 0);
    };
    const BACKSPACE: char = '\u{8}';
    for (typed, whole) in [('a', "a"), ('b', "ab"), (BACKSPACE, "a"), ('c', "ac")] {
        letter(typed);
        assert_eq!(shown.only(), edit(VALUE, whole));
    }
    // The answers come one after the other. Two of them have a text that the
    // field had before, and it has another one now.
    for (edits, known) in [(0, ""), (1, "a"), (2, "ab"), (3, "a"), (4, "ac")] {
        answer(&mut form, known);
        shown.answer(&form, edits);
        assert_eq!((text(field), caret(field)), ("ac".into(), (2, 2)));
    }
    shown.nothing();

    // The caret stays in the middle, also when the page gets new controls.
    send(field, EM_SETSEL, 1, 1);
    letter('b');
    assert_eq!(shown.only(), edit(VALUE, "abc"));
    answer(&mut form, "abc");
    let filters = |form: &mut Form, filters: &[&str]| {
        if let Value::Table(table) = &mut control(form, AFFECTED).control {
            table.filters = filters.iter().map(|title| (*title).into()).collect();
        }
    };
    filters(&mut form, &[]);
    shown.update(&form);
    assert!(!alive(field), "the page has new controls");
    let field = shown.named("Value");
    assert_eq!(shown.focused(), field);
    assert_eq!((text(field), caret(field)), ("abc".into(), (2, 2)));
    // So it does when the answer is older than the last letter.
    send(field, WM_CHAR, usize::from(b'!'), 0);
    assert_eq!(shown.only(), edit(VALUE, "ab!c"));
    filters(&mut form, &["Affected 1–1,000", "Affected 1,001–1,200"]);
    shown.answer(&form, 5);
    assert!(!alive(field), "the page has new controls");
    let field = shown.named("Value");
    assert_eq!((text(field), caret(field)), ("ab!c".into(), (3, 3)));
    answer(&mut form, "ab!c");
    shown.update(&form);
    assert_eq!((text(field), caret(field)), ("ab!c".into(), (3, 3)));
    // An explanation that comes and goes takes no new controls.
    for detail in ["", "2 files have no recorded size."] {
        control(&mut form, AFFECTED).detail = detail.into();
        shown.update(&form);
        assert_eq!(shown.focused(), field);
    }

    // Return and leaving the field report nothing that is known already.
    shown.key(VK_RETURN);
    shown.nothing();
    let name = shown.named("Save as");
    shown.focus(name);
    shown.nothing();
    // The workspace may show another rule here.
    shown.focus(field);
    answer(&mut form, "*.jpg");
    shown.update(&form);
    assert_eq!(text(field), "*.jpg");
    shown.nothing();

    // The name of a saved filter counts when it is complete.
    shown.focus(name);
    for letter in "Raw".encode_utf16() {
        send(name, WM_CHAR, usize::from(letter), 0);
    }
    shown.nothing();
    shown.key(VK_RETURN);
    assert_eq!(shown.only(), edit(53, "Raw"));
}

/// New controls would end the text that an input method has not finished.
#[test]
fn form_waits_for_an_input_method_before_it_makes_new_controls() {
    struct Composes;
    impl Drop for Composes {
        fn drop(&mut self) {
            COMPOSES.store(false, Ordering::SeqCst);
        }
    }
    let mut form = rules_window();
    let shown = Shown::new(form.clone());
    let field = shown.named("Value");
    shown.focus(field);
    let composes = Composes;
    COMPOSES.store(true, Ordering::SeqCst);
    if let Value::Table(table) = &mut control(&mut form, AFFECTED).control {
        table.filters.clear();
    }
    control(&mut form, AFFECTED).label = "Affected entries: none".into();
    shown.update(&form);
    assert!(alive(field));
    assert_eq!(shown.focused(), field);
    drop(composes);
    until("the new controls", || !alive(field));
    shown.settle();
    shown.named("Affected entries: none");
    let field = shown.named("Value");
    assert_eq!(
        (shown.focused(), text(field)),
        (field, String::from("photos"))
    );
    shown.nothing();
}

/// A list that comes with new controls is scrolled only as far as its
/// selected row needs.
#[test]
fn form_a_new_list_starts_at_its_first_row() {
    let rules = |form: &mut Form, at: usize| {
        let Value::Table(table) = &mut control(form, RULES).control else {
            panic!("the rules are a table")
        };
        let more = (5..10).map(|key| TableRow {
            key,
            cells: vec![format!("    Name is “{key}”")],
            enabled: true,
            ..TableRow::default()
        });
        table.rows.truncate(4);
        table.rows.extend(more);
        table.selected = Some(at);
    };
    let mut form = rules_window();
    rules(&mut form, 1);
    let shown = Shown::new(form.clone());
    let top = || send(shown.list(), LVM_GETTOPINDEX, 0, 0);
    let selected = || selected_in(shown.list());
    assert_eq!((top(), selected()), (0, Some(1)));

    let list = shown.list();
    if let Value::Table(table) = &mut control(&mut form, AFFECTED).control {
        table.filters.clear();
    }
    shown.update(&form);
    assert!(!alive(list), "the page has new controls");
    assert_eq!((top(), selected()), (0, Some(1)));

    // The last row of a new list is in view all the same.
    drop(shown);
    let mut form = rules_window();
    rules(&mut form, 8);
    let shown = Shown::new(form);
    let list = shown.list();
    let page = send(list, LVM_GETCOUNTPERPAGE, 0, 0);
    let first = send(list, LVM_GETTOPINDEX, 0, 0);
    assert_eq!(selected_in(list), Some(8));
    assert!(page >= 5, "a short list shows {page} rules");
    assert!(
        (first..first + page).contains(&8),
        "{first} and {page} rows"
    );
}

/// Alt with the letter goes to the list, however much the list has.
#[test]
fn form_the_access_key_of_a_list_is_not_in_its_count() {
    let mut form = rules_window();
    let shown = Shown::new(form.clone());
    let mut keys = Vec::new();
    for label in [
        "Affected entries",
        "Affected entries: finding them…",
        "Affected entries: 28 files, 61.3 MB",
        "Affected entries: none",
        "Affected entries: R&D",
    ] {
        control(&mut form, AFFECTED).label = label.into();
        shown.update(&form);
        let labels = children(shown.pane()).into_iter();
        let marked: Vec<_> = labels
            .filter(|&one| plain(one) == label)
            .map(text)
            .collect();
        let [marked] = &marked[..] else {
            panic!("{label}: {marked:?}")
        };
        let at = marked.find('&').expect("an access key");
        assert!(at < "Affected entries".len(), "{marked}");
        keys.push(at);
    }
    keys.dedup();
    assert_eq!(keys.len(), 1, "the key moved: {keys:?}");
}

/// The workspace answers every event, also with the form from before it.
#[test]
fn form_shows_the_settled_values_after_a_refused_or_corrected_one() {
    let mut form = settings();
    form.page = 1;
    let shown = Shown::new(form.clone());
    let field = shown.named("Destination");
    let edit = |text: &str| FormEvent::Edit {
        row: FOLDER,
        text: text.into(),
    };
    shown.type_in(field, "docx,, XLSX");
    shown.key(VK_RETURN);
    assert_eq!(shown.only(), edit("docx,, XLSX"));
    if let Value::Text { value, .. } = &mut control(&mut form, FOLDER).control {
        *value = "docx xlsx".into();
    }
    shown.update(&form);
    assert_eq!(text(field), "docx xlsx");
    // The same list again, so the form stays as it is.
    shown.type_in(field, "docx,, XLSX");
    shown.key(VK_RETURN);
    assert_eq!(shown.only(), edit("docx,, XLSX"));
    shown.update(&form);
    assert_eq!(
        (shown.focused(), text(field).as_str()),
        (field, "docx xlsx")
    );
    // Leaving the field ends the editing, and the answer comes after that.
    shown.type_in(field, "docx,, XLSX");
    let mark = shown.named("Keep the download mark on extracted files");
    shown.focus(mark);
    assert_eq!(shown.only(), edit("docx,, XLSX"));
    shown.update(&form);
    assert_eq!((shown.focused(), text(field).as_str()), (mark, "docx xlsx"));

    // A refused check box, check mark and choice go back too.
    click(mark, 5, 5, CLICK);
    let off = FormEvent::Toggle {
        row: MARK,
        on: false,
    };
    assert_eq!(shown.only(), off);
    shown.update(&form);
    assert_eq!(send(mark, BM_GETCHECK, 0, 0), BST_CHECKED as isize);
    let checked = |row: usize| {
        send(
            shown.list(),
            LVM_GETITEMSTATE,
            row,
            LVIS_STATEIMAGEMASK as isize,
        )
    };
    let before = checked(1);
    shown.click_row(1, 8, CLICK);
    let on = FormEvent::Check {
        row: FORMATS,
        item: 11,
        on: true,
    };
    assert_eq!(shown.only(), on);
    assert_ne!(checked(1), before);
    shown.update(&form);
    assert_eq!(checked(1), before);
    form.page = 0;
    shown.update(&form);
    let theme = shown.named("Appearance");
    shown.focus(theme);
    shown.key(VK_DOWN);
    let light = FormEvent::Choose {
        row: THEME,
        option: 1,
    };
    assert_eq!(shown.only(), light);
    shown.update(&form);
    assert_eq!(send(theme, CB_GETCURSEL, 0, 0), 0);
    shown.nothing();
}

#[test]
fn form_table_selects_checks_filters_and_presses_buttons() {
    let mut form = settings();
    form.page = 1;
    let shown = Shown::new(form.clone());
    assert_eq!(shown.rows(), 3);
    assert_eq!(
        (shown.cell(1, 0), shown.cell(1, 1)),
        ("7z".into(), "Yes".into())
    );
    let check = |row| {
        send(
            shown.list(),
            LVM_GETITEMSTATE,
            row,
            LVIS_STATEIMAGEMASK as isize,
        ) >> 12
    };
    assert_eq!([check(0), check(1)], [2, 1], "only ZIP is checked");

    shown.click_row(1, 60, CLICK);
    let select = |item| FormEvent::Select {
        row: FORMATS,
        item: Some(item),
    };
    assert_eq!(shown.only(), select(11));
    let detail = *shown
        .of_class("Edit")
        .last()
        .expect("the field with the row's text");
    assert_eq!(text(detail), "7z files open in ArcForge.\r\nSecond line.");
    shown.key(VK_DOWN);
    assert_eq!(shown.only(), select(12));

    // The check box of a row, with the mouse and with the keyboard.
    let on_check = |item, on| FormEvent::Check {
        row: FORMATS,
        item,
        on,
    };
    shown.click_row(1, 8, CLICK);
    assert_eq!(shown.only(), on_check(11, true));
    shown.focus(shown.list());
    shown.key(VK_SPACE);
    assert_eq!(shown.only(), on_check(12, true));
    // A row that is off keeps its check box.
    let rows = &mut table(&mut form).rows;
    rows[0].enabled = false;
    rows[1].checked = true;
    rows[2].checked = true;
    table(&mut form).selected = Some(2);
    shown.update(&form);
    shown.click_row(0, 8, CLICK);
    assert_eq!(check(0), 2);
    while let Ok(event) = shown.events.try_recv() {
        assert!(!matches!(event, FormEvent::Check { .. }), "{event:?}");
    }

    // A button names the row that is selected at that moment.
    shown.click_row(2, 60, CLICK);
    while shown.events.try_recv().is_ok() {}
    click(shown.named("Restore defaults"), 5, 5, CLICK);
    assert_eq!(
        shown.only(),
        FormEvent::TableButton {
            row: FORMATS,
            button: 1,
            item: Some(12)
        }
    );
    assert!(!enabled(shown.named("Move up")));

    let combos = shown.of_class("ComboBox");
    let filter = *combos.last().unwrap();
    shown.focus(filter);
    shown.key(VK_DOWN);
    assert_eq!(
        shown.only(),
        FormEvent::Filter {
            row: FORMATS,
            filter: 1
        }
    );
    table(&mut form).filter = 1;
    table(&mut form).rows.clear();
    table(&mut form).selected = None;
    shown.update(&form);
    assert_eq!(shown.rows(), 0);
    shown.nothing();
    let empty = children(shown.pane())
        .into_iter()
        .find(|&child| text(child) == "No format is enabled.")
        .unwrap();
    assert!(visible(empty));
    // The list paints around the controls that are above it.
    let controls = children(shown.pane());
    let place = |control| controls.iter().position(|&child| child == control);
    assert!(place(empty) < place(shown.list()));
    let covered = rect(empty, shown.list());
    let list = client(shown.list());
    assert!(covered.top > 0 && covered.bottom <= list.bottom && covered.right <= list.right);
}

/// The columns whose titles show an order, with its direction.
fn marks(list: OwnerWindow) -> Vec<(usize, bool)> {
    let titles = send(list, LVM_GETHEADER, 0, 0) as OwnerWindow;
    let count = send(titles, HDM_GETITEMCOUNT, 0, 0) as usize;
    (0..count)
        .filter_map(|column| {
            let mut title = HDITEMW {
                mask: HDI_FORMAT,
                ..HDITEMW::default()
            };
            // SAFETY: Both threads are in this process.
            unsafe {
                SendMessageW(
                    titles as HWND,
                    HDM_GETITEMW,
                    column,
                    (&raw mut title) as isize,
                )
            };
            match title.fmt & (HDF_SORTUP | HDF_SORTDOWN) {
                0 => None,
                HDF_SORTDOWN => Some((column, true)),
                _ => Some((column, false)),
            }
        })
        .collect()
}

#[test]
fn form_a_column_title_sorts_the_rows() {
    let mut form = sortable();
    table(&mut form).selected = Some(2);
    let shown = Shown::new(form.clone());
    let list = shown.list();
    let names = || [0, 1, 2].map(|row| shown.cell(row, 0));
    assert_eq!(names(), ["ZIP", "7z", "RAR"], "the form's order");
    assert_eq!(marks(list), []);
    let sort = |column, descending| FormEvent::Sort {
        row: FORMATS,
        order: Order { column, descending },
    };

    let titles = send(list, LVM_GETHEADER, 0, 0) as OwnerWindow;
    let place = client(titles);
    let [x, y] = [place.right - 40, place.bottom / 2];
    for (descending, sorted) in [(false, ["7z", "RAR", "ZIP"]), (true, ["ZIP", "RAR", "7z"])] {
        click(titles, x, y, CLICK);
        assert_eq!(shown.only(), sort(1, descending));
        table(&mut form).order = Some(Order {
            column: 1,
            descending,
        });
        shown.update(&form);
        assert_eq!(names(), sorted);
        assert_eq!(marks(list), [(1, descending)]);
        assert_eq!(shown.selected(), Some(1), "RAR stays selected");
        shown.nothing();
    }
    let name = children(shown.pane())
        .into_iter()
        .take_while(|&child| child != list)
        .last()
        .map(text);
    assert_eq!(
        name.as_deref(),
        Some("Formats, sorted by Extensions, descending"),
        "the label that names the list for a screen reader"
    );

    // Two clicks before the first answer turn the order around twice.
    click(titles, x, y, CLICK);
    assert_eq!(shown.only(), sort(1, false));
    click(titles, x, y, CLICK);
    assert_eq!(shown.only(), sort(1, true));
    shown.update(&form);

    // Back to the first order.
    table(&mut form).order = None;
    shown.update(&form);
    assert_eq!(names(), ["ZIP", "7z", "RAR"]);
    assert_eq!(marks(list), []);
    shown.nothing();
}

#[test]
fn form_the_keyboard_reaches_the_column_titles() {
    let form = sortable();
    let shown = Shown::new(form);
    let list = shown.list();
    let titles = send(list, LVM_GETHEADER, 0, 0) as OwnerWindow;
    let filter = *shown.of_class("ComboBox").last().unwrap();
    let search = shown.named_field("Search formats");
    shown.focus(search);
    for (next, what) in [(filter, "filter"), (titles, "titles"), (list, "list")] {
        shown.key(VK_TAB);
        assert_eq!(shown.focused(), next, "Tab goes to the {what}");
    }
    with_key(shown.dialog, VK_SHIFT, || {
        for (next, what) in [(titles, "titles"), (filter, "filter"), (search, "search")] {
            shown.key(VK_TAB);
            assert_eq!(shown.focused(), next, "Shift+Tab goes to the {what}");
        }
    });
    shown.nothing();

    let sort = |column, descending| FormEvent::Sort {
        row: FORMATS,
        order: Order { column, descending },
    };
    shown.focus(titles);
    shown.key(VK_SPACE);
    assert_eq!(shown.only(), sort(0, false));
    shown.key(VK_RIGHT);
    shown.key(VK_RETURN);
    assert_eq!(shown.only(), sort(1, false));
    shown.key(VK_RETURN);
    assert_eq!(shown.only(), sort(1, true));
    shown.key(VK_LEFT);
    shown.key(VK_SPACE);
    assert_eq!(shown.only(), sort(0, false));
    shown.key(VK_DOWN);
    assert_eq!(shown.focused(), list);
}

#[test]
fn form_a_table_on_a_page_has_its_own_search() {
    let mut form = sortable();
    table(&mut form).selected = Some(2);
    let shown = Shown::new(form.clone());
    let field = shown.named_field("Search formats");
    assert_eq!(class(field), "Edit");
    let found = |text: &str| FormEvent::Search {
        row: FORMATS,
        text: text.into(),
    };
    shown.type_in(field, ".r00");
    assert_eq!(shown.only(), found(".r00"));
    assert_eq!((shown.rows(), shown.cell(0, 0)), (1, "RAR".into()));
    assert_eq!(shown.selected(), Some(0));
    shown.type_in(field, "7");
    assert_eq!(shown.only(), found("7"));
    assert_eq!((shown.rows(), shown.cell(0, 0)), (1, "7z".into()));
    assert_eq!(shown.selected(), None, "the selected row is hidden");
    let detail = *shown.of_class("Edit").last().unwrap();
    assert_eq!(text(detail), "", "and so is its text");

    // An answer from before the last text does not take it back, also when
    // it needs new controls.
    table(&mut form).search.as_mut().unwrap().text = ".r00".into();
    shown.answer(&form, 1);
    assert_eq!(text(field), "7");
    table(&mut form).buttons.pop();
    shown.answer(&form, 1);
    let field = shown.named_field("Search formats");
    assert_eq!((text(field).as_str(), shown.focused()), ("7", field));
    assert_eq!(shown.rows(), 1);
    table(&mut form).search.as_mut().unwrap().text = "7".into();
    table(&mut form).selected = None;
    shown.answer(&form, 2);
    assert_eq!((text(field).as_str(), shown.rows()), ("7", 1));
    shown.nothing();

    // The arrow keys move through the found rows while the field keeps the
    // keyboard. Return goes to the list.
    shown.key(VK_DOWN);
    let select = FormEvent::Select {
        row: FORMATS,
        item: Some(11),
    };
    assert_eq!(shown.only(), select);
    assert_eq!(shown.focused(), field);
    shown.key(VK_RETURN);
    assert_eq!(shown.focused(), shown.list());

    // Escape ends the search first, and then closes the window.
    shown.key(VK_ESCAPE);
    assert_eq!(shown.only(), found(""));
    assert_eq!((text(field).as_str(), shown.rows()), ("", 3));
    shown.key(VK_ESCAPE);
    assert_eq!(shown.next(), FormEvent::Closed);
    shown.ends();
}

#[test]
fn form_that_chooses_a_row_selects_a_match_and_accepts_it() {
    let commands = [
        "Extract selected…",
        "Extract…",
        "Extract here",
        "Open…",
        "Test",
    ];
    let off = ["Extract selected…", "Test"];
    let rows = commands.iter().zip(20..).map(|(name, key)| TableRow {
        key,
        cells: vec![(*name).into(), "File".into()],
        enabled: !off.contains(name),
        ..TableRow::default()
    });
    let mut form = table_window(rows.collect());
    form.title = "Find a Command".into();
    form.accept = Some(Accept {
        title: "Run".into(),
        button: 2,
    });
    table(&mut form).filters.clear();
    table(&mut form).shows_detail = false;
    let shown = Shown::new(form.clone());
    let search = shown.item(SEARCH);
    let run = shown.item(ACCEPT);
    assert_eq!(shown.focused(), search);
    assert!(!enabled(run), "nothing is selected");
    assert_eq!(text(shown.item(CLOSE)), "Cancel");
    let looks = [run, shown.item(CLOSE)].map(|button| style(button) & BS_TYPEMASK as u32);
    let [default, plain_look] = [BS_DEFPUSHBUTTON, BS_PUSHBUTTON].map(|look| look as u32);
    assert_eq!(looks, [default, plain_look], "one button is the default");
    let titles: Vec<String> = shown.of_class("Button").into_iter().map(plain).collect();
    assert!(
        !titles.contains(&"Move up".to_owned()),
        "Run stands for this button: {titles:?}"
    );

    // Typing selects the first match that can be chosen, and Return chooses
    // it, also before the workspace has turned the button on for it.
    shown.type_in(search, "extract");
    assert_eq!((shown.rows(), shown.selected()), (3, Some(1)));
    let select = |item| FormEvent::Select { row: FORMATS, item };
    assert_eq!(shown.only(), select(Some(21)));
    assert!(enabled(run));
    shown.key(VK_RETURN);
    let accept = |item| FormEvent::TableButton {
        row: FORMATS,
        button: 2,
        item: Some(item),
    };
    assert_eq!(shown.only(), accept(21));

    // The workspace answers; the search and its selection stay.
    table(&mut form).selected = Some(1);
    table(&mut form).buttons[1].enabled = true;
    shown.update(&form);
    assert_eq!((shown.rows(), shown.selected()), (3, Some(1)));
    shown.click_row(2, 20, DOUBLE_CLICK);
    assert_eq!(shown.next(), select(Some(22)));
    assert_eq!(shown.only(), accept(22));
    table(&mut form).selected = Some(2);
    shown.update(&form);
    // The arrow keys move through the matches while the user types.
    shown.focus(search);
    shown.key(VK_UP);
    assert_eq!(shown.only(), select(Some(21)));
    shown.key(VK_DOWN);
    assert_eq!(shown.only(), select(Some(22)));
    assert_eq!(
        (shown.focused(), text(search).as_str()),
        (search, "extract")
    );
    shown.focus(shown.list());
    shown.key(VK_RETURN);
    assert_eq!(shown.only(), accept(22), "Return in the list");
    click(run, 5, 5, CLICK);
    assert_eq!(shown.only(), accept(22), "the button");

    // More typing starts again at the first one.
    shown.type_in(search, "extr");
    assert_eq!(shown.only(), select(Some(21)));
    // A command that is off cannot be chosen.
    shown.focus(search);
    shown.key(VK_UP);
    assert_eq!(shown.only(), select(Some(20)));
    assert!(!enabled(run));
    shown.key(VK_RETURN);
    shown.nothing();
    shown.type_in(search, "test");
    assert_eq!((shown.rows(), shown.selected()), (1, None));
    assert_eq!(shown.only(), select(None));
    assert!(!enabled(run));
    shown.key(VK_RETURN);
    shown.nothing();
    // Without a match there is nothing to choose.
    shown.type_in(search, "nothing like this");
    shown.nothing();
    shown.key(VK_RETURN);
    shown.nothing();
    let message = children(shown.pane())
        .into_iter()
        .find(|&child| text(child) == "Nothing matches “nothing like this”.")
        .unwrap();
    assert!(visible(message));
    shown.key(VK_ESCAPE);
    assert_eq!(shown.only(), select(Some(21)), "every row is back");
    assert_eq!(shown.rows(), 5);
}

fn log(rows: std::ops::Range<u32>) -> Vec<TableRow> {
    rows.rev()
        .map(|key| TableRow {
            key,
            cells: vec![format!("Extract archive {key}"), "Done".into()],
            enabled: true,
            ..TableRow::default()
        })
        .collect()
}

#[test]
fn form_log_of_1000_rows_changes_only_what_changed() {
    let mut form = table_window(log(0..1000));
    let started = Instant::now();
    let shown = Shown::new(form.clone());
    println!("1000 rows were on screen after {:?}", started.elapsed());
    assert_eq!(shown.rows(), 1000);
    assert_eq!(shown.focused(), shown.list());
    assert_eq!(shown.cell(0, 0), "Extract archive 999");

    // A marked cell shows whether the window wrote it again.
    for (row, column) in [(0, 1), (500, 0)] {
        shown.mark(row, column, "marked");
    }
    let started = Instant::now();
    shown.update(&form);
    println!("the same form took {:?}", started.elapsed());
    assert_eq!(
        (shown.cell(0, 1), shown.cell(500, 0)),
        ("marked".into(), "marked".into())
    );

    // The user reads a row in the middle.
    shown.click_row(3, 20, CLICK);
    assert_eq!(
        shown.only(),
        FormEvent::Select {
            row: FORMATS,
            item: Some(996)
        }
    );
    table(&mut form).selected = Some(3);
    table(&mut form).rows[3].detail = "Line one.\nLine two.".into();
    shown.update(&form);
    let detail = *shown.of_class("Edit").last().unwrap();
    assert_eq!(
        text(detail),
        "Line one.\r\nLine two.",
        "the update brings it"
    );
    let mut place = RECT {
        left: LVIR_BOUNDS as i32,
        ..RECT::default()
    };
    // SAFETY: As for `cell`.
    unsafe {
        SendMessageW(
            shown.list() as HWND,
            LVM_GETITEMRECT,
            0,
            (&raw mut place) as isize,
        )
    };
    send(
        shown.list(),
        LVM_SCROLL,
        0,
        (place.bottom - place.top) as isize * 400,
    );
    let top = || send(shown.list(), LVM_GETTOPINDEX, 0, 0) as usize;
    assert_eq!(top(), 400);

    // Three rows arrive, the oldest three go, and one row changes.
    let contents = table(&mut form);
    contents.rows.splice(0..0, log(1000..1003));
    contents.rows.truncate(1000);
    contents.rows[503].cells[1] = "Failed".into();
    contents.selected = Some(6);
    let started = Instant::now();
    shown.update(&form);
    println!("three new rows took {:?}", started.elapsed());
    assert_eq!(shown.rows(), 1000);
    assert_eq!(top(), 403, "the rows on screen stay");
    assert_eq!(shown.selected(), Some(6), "and so does the selection");
    assert_eq!(shown.cell(503, 1), "Failed");
    assert_eq!(shown.cell(3, 1), "marked", "other rows are left alone");
    assert_eq!(shown.focused(), shown.list());
    shown.nothing();

    // The search stays across updates, and so does what it found.
    shown.type_in(shown.item(SEARCH), "archive 99");
    let found = shown.rows();
    assert_eq!(found, 19, "199 to 899 and 990 to 999");
    shown.update(&form);
    assert_eq!(
        (shown.rows(), text(shown.item(SEARCH)).as_str()),
        (found, "archive 99")
    );
    assert_eq!(
        shown.cell(shown.selected().unwrap(), 0),
        "Extract archive 996"
    );
    shown.nothing();
    shown.type_in(shown.item(SEARCH), "archive 7");
    assert_eq!(
        shown.only(),
        FormEvent::Select {
            row: FORMATS,
            item: None
        },
        "the selected row is not on screen"
    );
}

#[test]
fn form_list_is_ahead_of_the_answers_to_its_selections() {
    let mut form = table_window(log(0..50));
    let shown = Shown::new(form.clone());
    for _ in 0..4 {
        shown.key(VK_DOWN);
    }
    shown.settle();
    let mut items = Vec::new();
    while let Ok(FormEvent::Select { item, .. }) = shown.events.try_recv() {
        items.push(item.unwrap());
    }
    assert_eq!(items.last(), Some(&(49 - 4)), "{items:?}");
    let reached = shown.selected();
    for item in items {
        table(&mut form).selected = Some(49 - item as usize);
        shown.update(&form);
        assert_eq!(shown.selected(), reached, "an answer to an earlier step");
    }
    // The workspace selects another row itself.
    table(&mut form).selected = Some(40);
    shown.update(&form);
    assert_eq!(shown.selected(), Some(40));
    shown.nothing();
}

#[test]
fn form_close_returns_when_the_window_is_gone_and_the_owner_is_on() {
    let mut shown = Shown::with(settings(), true, super::FONT_POINTS);
    assert!(!shown.owner.is_on(), "a modal window turns its owner off");
    let window = shown.window.take().unwrap();
    let (dialog, owner) = (shown.dialog, shown.owner.window);
    // The archive window closes the form from its own thread and asks next.
    let (gone, on) = shown.owner.run(move || {
        window.close();
        let state = (!alive(dialog), enabled(owner));
        // Closing it again, and dropping it, change nothing.
        window.close();
        state
    });
    assert!(gone, "the window was still there");
    assert!(on, "the owner was still off");
    shown.ends();
}

#[test]
fn form_closed_by_the_user_reports_it_once() {
    type Way = fn(&Shown);
    let ways: [(&str, Way); 4] = [
        ("Escape", |shown| shown.key(VK_ESCAPE)),
        ("the close box", |shown| {
            // SAFETY: The close box posts this message.
            unsafe { PostMessageW(shown.dialog as HWND, WM_CLOSE, 0, 0) };
        }),
        ("the Close button", |shown| {
            click(shown.item(CLOSE), 5, 5, CLICK)
        }),
        ("Return, which presses Close", |shown| shown.key(VK_RETURN)),
    ];
    for (name, close) in ways {
        let shown = Shown::with(settings(), true, super::FONT_POINTS);
        close(&shown);
        assert_eq!(shown.next(), FormEvent::Closed, "{name}");
        assert!(!alive(shown.dialog), "{name}: the window is gone");
        assert!(shown.owner.is_on(), "{name}: the owner is on again");
        assert_eq!(shown.window().error(), None);
        assert_eq!(shown.window().window(), None);
        let handle = shown.window().window_handle();
        assert!(matches!(handle, Err(HandleError::Unavailable)));
        // A window that is gone ignores its owner's calls.
        shown.window().update(settings());
        shown.window().activate();
        shown.window().close();
        shown.ends();
    }
}

#[test]
fn form_ends_with_its_owner_or_its_handle() {
    for modal in [false, true] {
        let shown = Shown::with(settings(), modal, super::FONT_POINTS);
        shown.owner.destroy();
        assert_eq!(shown.next(), FormEvent::Closed);
        shown.ends();
        assert!(!alive(shown.dialog));
        drop(shown);

        let mut shown = Shown::with(settings(), modal, super::FONT_POINTS);
        let dialog = shown.dialog;
        let window = shown.window.take();
        shown.owner.run(move || drop(window));
        assert!(!alive(dialog));
        assert!(shown.owner.is_on());
        shown.ends();
    }
    // The window is asked to close before it exists.
    let owner = Owner::new();
    let (sender, events) = mpsc::channel();
    let handle = owner.window;
    owner.run(move || {
        let window = FormWindow::open(handle, settings(), true, move |event| {
            let _ = sender.send(event);
        });
        window.unwrap().close();
    });
    assert_eq!(
        events.recv_timeout(LIMIT),
        Err(RecvTimeoutError::Disconnected)
    );
    assert!(owner.is_on());
    assert!(FormWindow::open(0, settings(), false, |_| {}).is_err());
}

/// Settings with texts that are too long for one line.
fn long_settings() -> Form {
    let mut form = settings();
    let sentence = "A long explanation that needs several lines in a narrow window, with \
        C:\\a\\path\\that\\has\\no\\space\\to\\break\\it\\and\\goes\\on\\and\\on\\until\\the\\edge";
    for page in &mut form.pages {
        for row in &mut page.rows {
            if !matches!(row.control, Value::Heading) {
                row.detail = sentence.into();
            }
        }
    }
    form.pages[0].title = "General settings for every archive window".into();
    let rows = &mut form.pages[0].rows;
    rows.push(row(
        30,
        "Keep the download mark of an archive on every file that is extracted from it, so that \
         Windows asks before it runs one",
        sentence,
        Value::Toggle(true),
    ));
    rows.push(text_row(
        31,
        "A label that is much longer than the field after it and wraps",
        "x",
    ));
    rows.push(row(
        32,
        "Commands",
        "",
        Value::Button {
            title: "Show the availability of every command for the open archive…".into(),
        },
    ));
    rows.push(Row::heading(
        "A heading that is so long that it does not fit into one line here",
    ));
    for key in 40..44 {
        rows.push(row(key, "Show the sidebar", "", Value::Toggle(false)));
    }
    let buttons = &mut table(&mut form).buttons;
    for key in 10..15 {
        buttons.push(TableButton {
            key,
            title: format!("Another command {key}"),
            enabled: true,
        });
    }
    form
}

/// Check that every control is inside its parent, stands apart from the
/// others and has room for its text.
fn check_layout(shown: &Shown, what: &str) {
    for parent in [shown.dialog, shown.pane()] {
        let room = client(parent);
        let controls: Vec<OwnerWindow> = children(parent)
            .into_iter()
            .filter(|&child| visible(child))
            // The text of an empty list is meant to be over the list.
            .filter(|&child| !plain(child).starts_with("No format"))
            .collect();
        for (at, &one) in controls.iter().enumerate() {
            let name = format!("{what}: {} “{}”", class(one), plain(one));
            let place = rect(one, parent);
            assert!(
                place.left >= 0 && place.right <= room.right && place.left < place.right,
                "{name} leaves its parent: {} to {} of {}",
                place.left,
                place.right,
                room.right
            );
            assert!(place.bottom > place.top, "{name} has no height");
            if parent == shown.dialog {
                assert!(
                    place.top >= 0 && place.bottom <= room.bottom,
                    "{name} leaves the window"
                );
            }
            for &other in &controls[at + 1..] {
                let beside = rect(other, parent);
                assert!(
                    place.right <= beside.left
                        || beside.right <= place.left
                        || place.bottom <= beside.top
                        || beside.bottom <= place.top,
                    "{name} overlaps {} “{}”",
                    class(other),
                    plain(other)
                );
            }
            if matches!(class(one).as_str(), "Static" | "Button") {
                let needed = needed_height(one, place.right - place.left);
                assert!(
                    place.bottom - place.top >= needed,
                    "{name} needs {needed} pixels and has {}",
                    place.bottom - place.top
                );
            }
        }
    }
}

/// The height that the control's text takes in the control's own font.
fn needed_height(control: OwnerWindow, width: i32) -> i32 {
    use windows_sys::Win32::Graphics::Gdi::{
        DT_CALCRECT, DT_NOPREFIX, DT_WORDBREAK, DrawTextW, GetDC, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_GETFONT;
    let font = send(control, WM_GETFONT, 0, 0);
    let content = wide(&plain(control));
    let ideal = ideal_size(control);
    let mut rect = RECT {
        // A check box or a push button needs room beside its text too.
        right: width - if class(control) == "Button" { ideal } else { 0 },
        ..RECT::default()
    };
    // SAFETY: The DC gets its first font back and is released.
    unsafe {
        let dc = GetDC(control as HWND);
        let before = SelectObject(dc, font as _);
        DrawTextW(
            dc,
            content.as_ptr(),
            -1,
            &raw mut rect,
            DT_CALCRECT | DT_NOPREFIX | DT_WORDBREAK,
        );
        SelectObject(dc, before);
        ReleaseDC(control as HWND, dc);
    }
    if class(control) == "Static" && rect.right > width {
        // A word that is wider than the label breaks.
        return rect.bottom + (rect.bottom - rect.top).min(1);
    }
    rect.bottom
}

/// What a button needs beside its text, in pixels.
fn ideal_size(control: OwnerWindow) -> i32 {
    if class(control) == "Button" { 4 } else { 0 }
}

/// The part of the desktop that windows may use.
fn work_area() -> RECT {
    let mut area = RECT::default();
    // SAFETY: Receives the rectangle.
    let read = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0) };
    assert_ne!(read, 0);
    area
}

/// The height of what `window` scrolls, and how much of it shows.
fn scroll_range(window: OwnerWindow) -> (i32, i32) {
    let mut info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_RANGE | SIF_PAGE,
        ..SCROLLINFO::default()
    };
    // SAFETY: The structure states its size and receives plain data.
    unsafe { GetScrollInfo(window as HWND, SB_VERT, &raw mut info) };
    (info.nMax + 1, info.nPage as i32)
}

fn resize(shown: &Shown, width: i32, height: i32) {
    // SAFETY: Changes the size of a window of this process.
    unsafe {
        SetWindowPos(
            shown.dialog as HWND,
            null_mut(),
            0,
            0,
            width,
            height,
            SWP_NOMOVE | SWP_NOZORDER,
        )
    };
    shown.settle();
}

#[test]
fn form_layout_holds_at_every_scale_and_size() {
    // Windows scales the font with the display: 9 points at 144 and at 192
    // DPI are as tall as 14 and 18 points at 96 DPI.
    let mut height = 0;
    for (points, dpi) in [(9, 96), (14, 144), (18, 192)] {
        {
            let shown = Shown::with(table_window(log(0..3)), false, points);
            let taller = client(shown.item(CLOSE)).bottom;
            // Without Segoe UI, Windows takes a bitmap font of one size, and
            // the other scales would repeat this one.
            assert!(
                taller * 4 >= height * 5,
                "{points} points give buttons of {taller} pixels after {height}. Install a \
                 scalable font named Segoe UI"
            );
            height = taller;
        }
        for (name, mut form) in [
            ("short", settings()),
            ("long", long_settings()),
            ("sorted", sortable()),
            ("assistant", assistant::on(0)),
            ("short New archive", assistant::short_form()),
        ] {
            for page in 0..form.pages.len() {
                form.page = page;
                let shown = Shown::with(form.clone(), false, points);
                let what = format!("{dpi} DPI, {name} texts, page {page}");
                check_layout(&shown, &what);
                let mut info = MINMAXINFO::default();
                // SAFETY: Both threads are in this process.
                unsafe {
                    SendMessageW(
                        shown.dialog as HWND,
                        WM_GETMINMAXINFO,
                        0,
                        (&raw mut info) as isize,
                    )
                };
                let least = info.ptMinTrackSize;
                assert!(least.x > 200 && least.y > 150, "{what}");
                resize(&shown, least.x, least.y);
                check_layout(&shown, &format!("{what}, least size"));
                resize(&shown, least.x * 2, least.y * 3 / 2);
                check_layout(&shown, &format!("{what}, large"));
            }
        }
        {
            let shown = Shown::with(rules_window(), false, points);
            let what = format!("{dpi} DPI, two lists");
            check_layout(&shown, &what);
            let pane = client(shown.pane());
            let mut lists = shown.of_class("SysListView32");
            lists.retain(|&list| visible(list));
            let [rules, affected] = lists[..] else {
                panic!("{what}: {} lists", lists.len())
            };
            let [rules, affected] = [rules, affected].map(|list| rect(list, shown.pane()));
            assert!(rules.bottom < affected.top, "{what}");
            // At 96 DPI a screen of 768 lines has room for the whole page.
            if dpi == 96 {
                let last = shown.named("Delete");
                let last = rect(last, shown.pane()).bottom;
                assert!(last <= pane.bottom, "{what}: {last} of {}", pane.bottom);
                let [short, rest] = [rules, affected].map(|list| list.bottom - list.top);
                assert!(short <= rest, "{what}: {short} and {rest}");
            }
        }
        for accept in [false, true] {
            let mut form = table_window(log(0..30));
            form.accept = accept.then(|| Accept {
                title: "Run".into(),
                button: 1,
            });
            let shown = Shown::with(form, false, points);
            let what = format!("{dpi} DPI, a table, accept {accept}");
            check_layout(&shown, &what);
            let pane = client(shown.pane());
            let last = children(shown.pane())
                .into_iter()
                .filter(|&child| visible(child))
                .map(|child| rect(child, shown.pane()).bottom)
                .max()
                .unwrap();
            if last > pane.bottom {
                // The window stays inside the desktop. One of 768 pixels with
                // a taskbar is too low for the table at 192 DPI.
                let window = rect(shown.dialog, 0);
                let desktop = work_area();
                assert_eq!(
                    (window.top, window.bottom),
                    (desktop.top, desktop.bottom),
                    "{what}: the window could be higher"
                );
                assert_eq!(
                    scroll_range(shown.pane()),
                    (last, pane.bottom),
                    "{what}: the page scrolls to its end"
                );
            } else {
                assert_eq!(last, pane.bottom, "{what}: the table fills the window");
            }
        }
    }
}

#[test]
fn form_tab_reaches_every_control_and_scrolls_it_into_view() {
    let mut form = long_settings();
    form.page = 0;
    let shown = Shown::new(form);
    let mut info = MINMAXINFO::default();
    // SAFETY: Both threads are in this process.
    unsafe {
        SendMessageW(
            shown.dialog as HWND,
            WM_GETMINMAXINFO,
            0,
            (&raw mut info) as isize,
        )
    };
    resize(&shown, info.ptMinTrackSize.x, info.ptMinTrackSize.y);
    let pane = shown.pane();
    let first = shown.item(SEARCH);
    shown.focus(first);
    let mut reached = Vec::new();
    loop {
        shown.key(VK_TAB);
        let focus = shown.focused();
        if focus == first {
            break;
        }
        assert!(!reached.contains(&focus), "Tab goes in a circle");
        assert!(reached.len() < 50);
        // SAFETY: Looks up the parent of a live control.
        if unsafe { GetParent(focus as HWND) } == pane as HWND {
            let place = rect(focus, pane);
            assert!(
                place.top >= 0 && place.bottom <= client(pane).bottom,
                "“{}” is out of view",
                plain(focus)
            );
        }
        reached.push(focus);
    }
    let names: Vec<String> = reached.iter().map(|&control| class(control)).collect();
    let mut expected = vec![
        "SysListView32",
        "ComboBox",
        "Button",
        "Button",
        "Button",
        "Edit",
    ];
    expected.extend(["Button"; 5]);
    expected.push("Button");
    assert_eq!(names, expected);
    assert_eq!(reached.last(), Some(&shown.item(CLOSE)));
    assert_eq!(reached.first(), Some(&shown.item(PAGES)));
}

#[test]
fn form_follows_the_dark_appearance() {
    let desktop = Desktop::acquire();
    let mut form = settings();
    form.page = 1;
    let shown = Shown::on_desktop(&desktop, form.clone(), false, super::FONT_POINTS);
    let back = |list| send(list, LVM_GETBKCOLOR, 0, 0) as u32;
    let light = back(shown.list());
    let field = shown.named("Destination");
    shown.type_in(field, "D:\\Extr");
    let checked = |shown: &Shown| {
        send(
            shown.list(),
            LVM_GETITEMSTATE,
            0,
            LVIS_STATEIMAGEMASK as isize,
        )
    };
    let before = checked(&shown);

    // Settings itself can ask for the dark appearance, so the window follows
    // while it is open.
    dark::set(true);
    until("a dark list", || back(shown.item(PAGES)) == dark::FIELD);
    shown.settle();
    assert_eq!(back(shown.list()), dark::FIELD);
    assert_eq!(checked(&shown), before);
    let field = shown.named("Destination");
    assert_eq!((shown.focused(), text(field).as_str()), (field, "D:\\Extr"));
    shown.nothing();
    drop(shown);

    let shown = Shown::on_desktop(&desktop, form, false, super::FONT_POINTS);
    assert_eq!(back(shown.list()), dark::FIELD, "a new window");
    dark::set(false);
    until("a light list", || back(shown.item(PAGES)) == light);
    shown.settle();
    assert_eq!(back(shown.list()), light);
    shown.nothing();
}

#[test]
fn form_report_ends_with_a_whole_line() {
    let mut form = table_window(log(0..3));
    table(&mut form).selected = Some(0);
    table(&mut form).rows[0].detail = "A line of the report.\n".repeat(40);
    for (look, points) in [(false, 9), (true, 9), (false, 14), (true, 14)] {
        let desktop = Desktop::acquire();
        dark::set(look);
        let shown = Shown::on_desktop(&desktop, form.clone(), false, points);
        let window = rect(shown.dialog, 0);
        for more in [0, 7, 22] {
            let height = window.bottom - window.top - more;
            resize(&shown, window.right - window.left, height);
            let detail = *shown.of_class("Edit").last().unwrap();
            let mut room = RECT::default();
            // SAFETY: Both threads are in this process.
            unsafe { SendMessageW(detail as HWND, EM_GETRECT, 0, (&raw mut room) as isize) };
            let top = |line| {
                let start = send(detail, EM_LINEINDEX, line, 0) as usize;
                send(detail, EM_POSFROMCHAR, start, 0) >> 16
            };
            let line = (top(1) - top(0)) as i32;
            assert_eq!(
                (room.bottom - room.top) % line,
                0,
                "{points} points, dark {look}, {more} pixels less: {} pixels of text, {line} a \
                 line, {} inside the border",
                room.bottom - room.top,
                client(detail).bottom
            );
        }
    }
}

/// Draw windows into files, to look at them where there is no desktop. The
/// colors and controls are those of the system that runs this.
#[test]
#[ignore = "writes pictures into the folder in ARCFORGE_FORM_PICTURES"]
fn form_pictures() {
    let folder = std::env::var_os("ARCFORGE_FORM_PICTURES").expect("ARCFORGE_FORM_PICTURES");
    let folder = std::path::PathBuf::from(folder);
    let mut second = settings();
    second.page = 1;
    table(&mut second).selected = Some(1);
    let mut sorted = sortable();
    let formats = table(&mut sorted);
    formats.selected = Some(2);
    formats.search.as_mut().unwrap().text = "ar".into();
    formats.order = Some(Order {
        column: 1,
        descending: true,
    });
    let mut finder = table_window(log(0..40));
    finder.title = "Find a Command".into();
    finder.accept = Some(Accept {
        title: "Run".into(),
        button: 2,
    });
    let mut activity = table_window(log(0..40));
    table(&mut activity).selected = Some(2);
    table(&mut activity).rows[2].detail = "Extracted 12 files.\nNothing was skipped.".into();
    for (points, dpi, dark) in [(9, 96, ""), (18, 192, ""), (9, 96, "-dark")] {
        let desktop = Desktop::acquire();
        dark::set(!dark.is_empty());
        for (name, form) in [
            ("general", settings()),
            ("extracting", second.clone()),
            ("sorted", sorted.clone()),
            ("long", long_settings()),
            ("activity", activity.clone()),
            ("finder", finder.clone()),
            ("rules", rules_window()),
            ("empty", table_window(Vec::new())),
            ("assistant-files", assistant::on(0)),
            ("assistant-purpose", assistant::on(1)),
            ("assistant-compression", assistant::on(2)),
            ("assistant-protection", assistant::on(3)),
            ("assistant-parts", assistant::on(4)),
            ("assistant-save", assistant::on(5)),
        ] {
            let shown = Shown::on_desktop(&desktop, form, false, points);
            if name == "finder" {
                shown.type_in(shown.item(SEARCH), "archive 1");
            }
            picture(
                shown.dialog,
                &folder.join(format!("{name}-{dpi}{dark}.bmp")),
            );
            if name == "general" {
                shown.type_in(shown.item(SEARCH), "files");
                picture(
                    shown.dialog,
                    &folder.join(format!("results-{dpi}{dark}.bmp")),
                );
            }
        }
    }
}

pub(in crate::windows) fn picture(window: OwnerWindow, file: &std::path::Path) {
    std::fs::write(file, bitmap(window)).unwrap();
}

/// What `window` draws, as the bytes of a BMP file.
pub(in crate::windows) fn bitmap(window: OwnerWindow) -> Vec<u8> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, GdiFlush, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PRF_CHILDREN, PRF_CLIENT, PRF_ERASEBKGND, PRF_NONCLIENT, WM_PRINT,
    };
    let place = rect(window, 0);
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let size = (width * height * 4) as usize;
    let mut bytes = b"BM".to_vec();
    bytes.extend((54 + size as u32).to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(54_u32.to_le_bytes());
    // SAFETY: The section has the stated size and lives until it is copied.
    // The window's thread draws while this one waits.
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let mut pixels = null_mut();
        let bitmap = CreateDIBSection(
            dc,
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut pixels,
            null_mut(),
            0,
        );
        assert!(!bitmap.is_null());
        let before = SelectObject(dc, bitmap);
        let parts = PRF_CHILDREN | PRF_CLIENT | PRF_ERASEBKGND | PRF_NONCLIENT;
        send(window, WM_PRINT, dc as usize, parts as isize);
        GdiFlush();
        let header = std::slice::from_raw_parts((&raw const info.bmiHeader).cast::<u8>(), 40);
        bytes.extend(header);
        bytes.extend(std::slice::from_raw_parts(pixels.cast::<u8>(), size));
        SelectObject(dc, before);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
    bytes
}
