//! One open form window: its frame, its messages and what the user does.

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;
use std::rc::Rc;

use arcforge_form::{Form, FormEvent};
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_3DFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    CreateFontIndirectW, DeleteObject, FW_BOLD, GetMonitorInfoW, GetObjectW, GetSysColor,
    GetSysColorBrush, HDC, HFONT, LOGFONTW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromWindow, SetBkColor, SetTextColor,
};
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, ICC_LISTVIEW_CLASSES, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
    InitCommonControlsEx, NMHDR,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, VK_CONTROL, VK_ESCAPE, VK_F, VK_MENU, VK_RETURN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BN_CLICKED, BS_DEFPUSHBUTTON, CB_GETCURSEL, CB_GETDROPPEDSTATE, CBN_CLOSEUP,
    CBN_SELCHANGE, CBN_SELENDOK, CreateDialogIndirectParamW, DS_CENTER, DS_CONTROL, DS_MODALFRAME,
    DestroyWindow, EN_CHANGE, EN_KILLFOCUS, ES_AUTOHSCROLL, GetClientRect, GetWindowLongPtrW,
    GetWindowRect, IDCANCEL, IDCLOSE, IDOK, IsIconic, IsWindow, LB_GETCURSEL, LBN_SELCHANGE,
    LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, MINMAXINFO, MSG, PostMessageW, PostQuitMessage, SW_SHOW,
    SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_GETFONT,
    WM_GETMINMAXINFO, WM_INITDIALOG, WM_KEYDOWN, WM_MOUSEWHEEL, WM_NCDESTROY, WM_NEXTDLGCTL,
    WM_NOTIFY, WM_SETFONT, WM_SIZE, WM_SYSCOLORCHANGE, WM_TIMER, WM_VSCROLL, WS_CAPTION, WS_CHILD,
    WS_CLIPCHILDREN, WS_EX_CLIENTEDGE, WS_GROUP, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_THICKFRAME,
    WS_VISIBLE, WS_VSCROLL,
};

use super::contents::{Rows, Shown};
use super::controls::{BUTTON, Builder, Control, EDIT, Ruler, STATIC};
use super::rows::{Kind, Part, RowControls};
use super::table::Notice;
use super::{Link, SS_NOPREFIX, WM_MAIL};
use crate::OwnerWindow;
use crate::form_sync::Echo;
use crate::system_contrast_colors;
use crate::windows::dialog_template::Template;

const DWLP_MSGRESULT: i32 = 0;
const DWLP_USER: i32 = (2 * size_of::<isize>()) as i32;

/// The user moved the selection of a table.
const WM_SELECTION: u32 = WM_MAIL + 1;
/// Windows has changed the fonts of the window.
const WM_FONTS: u32 = WM_MAIL + 2;

/// Looks whether the owner is still there, every quarter of a second. Windows
/// destroys an owned window along with its owner only when both belong to the
/// same thread.
const OWNER_TIMER: usize = 1;
const OWNER_CHECK: u32 = 250;

pub(super) const SEARCH: usize = 101;
pub(super) const PAGES: usize = 103;
pub(super) const ROWS: usize = 1000;
pub(super) const ACCEPT: usize = IDOK as usize;
pub(super) const CLOSE: usize = IDCLOSE as usize;
const CANCEL: usize = IDCANCEL as usize;

/// Window sizes in dialog units, without the frame.
const SIZE_PAGES: [u16; 2] = [400, 270];
const SIZE_TABLE: [u16; 2] = [380, 250];
const SIZE_PAGE: [u16; 2] = [300, 220];
const MIN_PAGES: [i32; 2] = [290, 170];
const MIN_ONE: [i32; 2] = [220, 160];

/// The state of the window. Window messages come back into it at any call
/// that sends one, so shared parts are copied out of their cells first.
pub(super) struct Session<'a> {
    owner: HWND,
    /// Whether this window turned the owner off and has to turn it on.
    owner_is_off: Cell<bool>,
    link: &'a Link,
    notify: &'a dyn Fn(FormEvent),
    pub(super) form: RefCell<Rc<Form>>,
    pub(super) page: RefCell<Echo<usize>>,
    /// The titles in the list of pages.
    pub(super) titles: RefCell<Vec<String>>,
    pub(super) shown: RefCell<Option<Shown>>,
    pub(super) rows: RefCell<Rc<Rows>>,
    pub(super) dialog: Cell<HWND>,
    /// The scrolling child dialog with the rows.
    pub(super) pane: Cell<HWND>,
    pub(super) search: Cell<Control>,
    pub(super) pages: Cell<Control>,
    pub(super) accept: Cell<Control>,
    pub(super) close: Cell<Control>,
    pub(super) font: Cell<HFONT>,
    pub(super) bold: Cell<HFONT>,
    /// The control that had the focus after the last message.
    focused: Cell<Control>,
    /// The search text that the window shows the results of.
    pub(super) query: RefCell<String>,
    pub(super) scroll: Cell<i32>,
    pub(super) content: Cell<i32>,
    /// The distance of one scroll step.
    pub(super) line: Cell<i32>,
    /// Wheel movement that is less than a pixel.
    pub(super) wheel: Cell<i32>,
    /// Above zero while this program changes controls, whose messages then
    /// say nothing about the user.
    quiet: Cell<u32>,
    closing: Cell<bool>,
    failure: RefCell<Option<String>>,
}

/// Keeps a session quiet while it lives.
pub(super) struct Quiet<'a>(&'a Cell<u32>);

impl Drop for Quiet<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

impl<'a> Session<'a> {
    pub(super) fn new(
        owner: HWND,
        form: Form,
        link: &'a Link,
        notify: &'a dyn Fn(FormEvent),
    ) -> Self {
        Self {
            owner,
            owner_is_off: Cell::new(false),
            link,
            notify,
            page: RefCell::new(Echo::new(form.page)),
            form: RefCell::new(Rc::new(form)),
            titles: RefCell::default(),
            shown: RefCell::default(),
            rows: RefCell::default(),
            dialog: Cell::new(null_mut()),
            pane: Cell::new(null_mut()),
            search: Cell::new(Control::NONE),
            pages: Cell::new(Control::NONE),
            accept: Cell::new(Control::NONE),
            close: Cell::new(Control::NONE),
            font: Cell::new(null_mut()),
            bold: Cell::new(null_mut()),
            focused: Cell::new(Control::NONE),
            query: RefCell::default(),
            scroll: Cell::new(0),
            content: Cell::new(0),
            line: Cell::new(1),
            wheel: Cell::new(0),
            quiet: Cell::new(0),
            closing: Cell::new(false),
            failure: RefCell::default(),
        }
    }

    pub(super) fn dialog(&self) -> HWND {
        self.dialog.get()
    }

    /// Why the window closed by itself, if it did.
    pub(super) fn failure(&self) -> Result<(), String> {
        self.failure.take().map_or(Ok(()), Err)
    }

    pub(super) fn quiet(&self) -> Quiet<'_> {
        self.quiet.set(self.quiet.get() + 1);
        Quiet(&self.quiet)
    }

    pub(super) fn form(&self) -> Rc<Form> {
        Rc::clone(&self.form.borrow())
    }

    pub(super) fn rows(&self) -> Rc<Rows> {
        Rc::clone(&self.rows.borrow())
    }

    /// The table button that the window's default button stands for.
    pub(super) fn accept_key(&self) -> Option<u16> {
        let form = self.form.borrow();
        form.accept.as_ref().map(|accept| accept.button)
    }

    pub(super) fn ruler(&self) -> Ruler {
        Ruler::new(self.dialog.get(), self.font.get(), self.bold.get())
    }

    fn tell(&self, event: FormEvent) {
        (self.notify)(event);
    }

    /// Make the window, show it and give it the keyboard.
    pub(super) fn open(&self, modal: bool, points: u16) -> Result<(), String> {
        let classes = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_STANDARD_CLASSES,
        };
        // SAFETY: Registers system classes from an initialized structure.
        if unsafe { InitCommonControlsEx(&raw const classes) } == 0 {
            return Err("Windows could not load the list control".into());
        }
        self.create(points)?;
        self.refresh()?;
        self.center();

        let (form, close) = {
            let mut mail = self.link.mail();
            mail.window = self.dialog.get() as OwnerWindow;
            (mail.form.take(), mail.close)
        };
        if let Some(form) = form {
            self.take(form)?;
        }
        if close {
            self.leave();
            return Ok(());
        }
        // SAFETY: Both windows are live, and nothing is borrowed while the
        // messages that these calls send run.
        unsafe {
            // The result says whether the owner was off before.
            if modal && EnableWindow(self.owner, 0) == 0 {
                self.owner_is_off.set(true);
            }
            ShowWindow(self.dialog.get(), SW_SHOW);
            if SetTimer(self.dialog.get(), OWNER_TIMER, OWNER_CHECK, None) == 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
        }
        self.focus_first();
        Ok(())
    }

    /// Make the dialog, the controls around the pane and the empty pane.
    fn create(&self, points: u16) -> Result<(), String> {
        let _quiet = self.quiet();
        let form = self.form();
        let size = if form.pages.len() > 1 {
            SIZE_PAGES
        } else if form.is_table() {
            SIZE_TABLE
        } else {
            SIZE_PAGE
        };
        let style = WS_POPUP
            | WS_CAPTION
            | WS_SYSMENU
            | WS_THICKFRAME
            | WS_CLIPCHILDREN
            | DS_CENTER as u32
            | DS_MODALFRAME as u32;
        let frame = Template::with_font(&form.title, size, 0, style, points);
        // SAFETY: The aligned template lives through the call. The procedure
        // reads this session, which destroys the window before it goes.
        let dialog = unsafe {
            CreateDialogIndirectParamW(
                null_mut(),
                frame.words().as_ptr().cast(),
                self.owner,
                Some(frame_proc),
                (&raw const *self) as LPARAM,
            )
        };
        if dialog.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        self.dialog.set(dialog);
        self.set_fonts();

        let mut frame = Builder {
            parent: dialog,
            font: self.font.get(),
            next_id: SEARCH - 1,
            failure: None,
        };
        // A hidden label before each of the first two controls names it for
        // a screen reader.
        frame.add(STATIC, "", SS_NOPREFIX, 0);
        let field = WS_TABSTOP | WS_GROUP | ES_AUTOHSCROLL as u32;
        self.search
            .set(frame.add(EDIT, "", field, WS_EX_CLIENTEDGE));
        frame.add(STATIC, "Pages", 0, 0);
        let list = WS_TABSTOP | WS_GROUP | WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32;
        self.pages
            .set(frame.add("LISTBOX", "", list, WS_EX_CLIENTEDGE));

        let style = WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_CLIPCHILDREN | DS_CONTROL as u32;
        let pane = Template::with_font("", [1, 1], 0, style, points);
        // SAFETY: As for the dialog, whose child this is.
        let pane = unsafe {
            CreateDialogIndirectParamW(
                null_mut(),
                pane.words().as_ptr().cast(),
                dialog,
                Some(pane_proc),
                (&raw const *self) as LPARAM,
            )
        };
        if pane.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        self.pane.set(pane);

        frame.next_id = ACCEPT;
        self.accept
            .set(frame.add(BUTTON, "", WS_TABSTOP | WS_GROUP, 0));
        // Escape has a meaning of its own here, so the button does not take
        // the ID of Cancel, which Escape presses.
        frame.next_id = CLOSE;
        let default = WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32;
        self.close.set(frame.add(BUTTON, "", default, 0));
        frame.failure.map_or(Ok(()), Err)
    }

    /// Put the window over the middle of its owner, within the work area.
    fn center(&self) {
        let dialog = self.dialog.get();
        let mut window = RECT::default();
        let mut owner = RECT::default();
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        // SAFETY: The structures state their sizes and receive plain data.
        unsafe {
            let screen = MonitorFromWindow(self.owner, MONITOR_DEFAULTTONEAREST);
            if GetWindowRect(dialog, &raw mut window) == 0
                || GetWindowRect(self.owner, &raw mut owner) == 0
                || GetMonitorInfoW(screen, &raw mut monitor) == 0
            {
                return;
            }
            let work = monitor.rcWork;
            if IsIconic(self.owner) != 0 {
                owner = work;
            }
            let width = (window.right - window.left).min(work.right - work.left);
            let height = (window.bottom - window.top).min(work.bottom - work.top);
            let x = (owner.left + owner.right - width) / 2;
            let y = (owner.top + owner.bottom - height) / 2;
            SetWindowPos(
                dialog,
                null_mut(),
                x.min(work.right - width).max(work.left),
                y.min(work.bottom - height).max(work.top),
                width,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    /// Use the dialog's current font, and its bold form for headings.
    fn set_fonts(&self) {
        let dialog = Control(self.dialog.get());
        let font = dialog.send(WM_GETFONT, 0, 0) as HFONT;
        self.font.set(font);
        let mut description = LOGFONTW::default();
        // SAFETY: The structure has the stated size. The dialog manager owns
        // the regular font, this session the bold one.
        let bold = unsafe {
            let size = size_of::<LOGFONTW>() as i32;
            GetObjectW(font, size, (&raw mut description).cast());
            description.lfWeight = FW_BOLD as i32;
            CreateFontIndirectW(&raw const description)
        };
        let before = self.bold.replace(bold);
        let pane = Control(self.pane.get());
        let controls = dialog.children().into_iter().chain(pane.children());
        for control in controls {
            if control.send(WM_GETFONT, 0, 0) as HFONT != font {
                control.send(WM_SETFONT, font as usize, 1);
            }
        }
        for row in &self.rows().controls {
            if matches!(row.kind, Kind::Heading) {
                row.label.send(WM_SETFONT, bold as usize, 1);
            }
        }
        if !before.is_null() {
            // SAFETY: No control uses the old font anymore.
            unsafe { DeleteObject(before) };
        }
    }

    // Focus.

    /// Scroll a control into view when it got the focus since the last call.
    /// A button tells about its focus only with a style that makes it ignore
    /// the second of two quick clicks, so the message loop asks instead.
    pub(super) fn follow_focus(&self) {
        // SAFETY: Reads this thread's focus.
        let focus = Control(unsafe { GetFocus() });
        if self.focused.replace(focus) != focus {
            self.reveal(focus);
        }
    }

    /// Give a control the keyboard, as the Tab key does.
    pub(super) fn focus(&self, control: Control) {
        let dialog = Control(self.dialog.get());
        // A nonzero lparam says that wparam is a window.
        dialog.send(WM_NEXTDLGCTL, control.0 as usize, 1);
    }

    /// The control where the user most likely starts.
    pub(super) fn focus_first(&self) {
        let search = self.search.get();
        let pages = self.pages.get();
        if search.is_shown() && self.accept_key().is_some() {
            self.focus(search);
        } else if pages.is_shown() {
            self.focus(pages);
        } else {
            self.focus_contents();
        }
    }

    /// The first control of the page that is on.
    fn focus_contents(&self) {
        let rows = self.rows();
        let mut controls = rows.controls.iter().map(|row| row.control);
        let first = controls.find(|control| control.exists() && control.is_enabled());
        self.focus(first.unwrap_or(self.close.get()));
    }

    // What the user does.

    /// Handle a key before the dialog manager sees it. True when that is all.
    pub(super) fn key(&self, message: &MSG) -> bool {
        let target = Control(message.hwnd);
        if message.message == WM_MOUSEWHEEL {
            // The wheel scrolls the page. It must not change a setting that
            // happens to be under the pointer.
            let rows = self.rows();
            let closed = rows.find(target).is_some_and(|(row, part)| {
                part == Part::Filter || matches!(row.kind, Kind::Choice { .. })
            }) && target.send(CB_GETDROPPEDSTATE, 0, 0) == 0;
            if closed {
                Control(self.pane.get()).send(WM_MOUSEWHEEL, message.wParam, message.lParam);
            }
            return closed;
        }
        if message.message != WM_KEYDOWN {
            return false;
        }
        // SAFETY: Reads the keys that were down at this message.
        let down = |key| unsafe { GetKeyState(i32::from(key)) } < 0;
        let modified = down(VK_SHIFT) || down(VK_MENU);
        match message.wParam as u16 {
            VK_F if down(VK_CONTROL) && !modified && self.search.get().is_shown() => {
                self.focus(self.search.get());
                self.search.get().select([0, u32::MAX]);
                true
            }
            VK_RETURN if !down(VK_CONTROL) && !modified => self.enter(target),
            // An open drop-down list closes first.
            VK_ESCAPE if target.send(CB_GETDROPPEDSTATE, 0, 0) == 0 => {
                self.escape();
                true
            }
            _ => false,
        }
    }

    /// Return in a field. Elsewhere it presses the default button, which is
    /// for the dialog manager.
    fn enter(&self, target: Control) -> bool {
        let rows = self.rows();
        match rows.find(target) {
            Some((row, Part::Main)) if matches!(row.kind, Kind::Text(_)) => self.finish(row),
            // A field with several lines would look for a default button in
            // the pane, which has none.
            Some((_, Part::Detail)) if self.accept_key().is_some() => self.choose(),
            Some((_, Part::Detail)) => self.close(),
            None if target == self.search.get() => {
                if self.accept_key().is_some() {
                    self.choose();
                } else {
                    self.focus_contents();
                }
            }
            _ => return false,
        }
        true
    }

    /// Take back an unfinished text, then the search, then the window.
    fn escape(&self) {
        // SAFETY: Reads this thread's focus.
        let focus = Control(unsafe { GetFocus() });
        let rows = self.rows();
        if let Some((row, _)) = rows.find(focus)
            && let Kind::Text(known) = &row.kind
            && focus.text() != *known.borrow()
        {
            let known = known.borrow().clone();
            focus.set_text(&known);
            focus.select([0, u32::MAX]);
        } else if self.search.get().is_shown() && !self.search.get().text().is_empty() {
            // The field tells about its new text, which brings the page back.
            self.search.get().set_text("");
        } else {
            self.leave();
        }
    }

    /// Report the text of a field when the user changed it.
    fn finish(&self, row: &RowControls) {
        if let Kind::Text(known) = &row.kind {
            let text = row.control.text();
            if *known.borrow() != text {
                known.replace(text.clone());
                self.tell(FormEvent::Edit { row: row.key, text });
            }
        }
    }

    /// Press the default button of a window that chooses a row.
    fn choose(&self) {
        self.flush_selections();
        let Some(button) = self.accept_key() else {
            return;
        };
        let rows = self.rows();
        if self.accept.get().is_enabled()
            && let Some((row, table)) = rows.tables().next()
        {
            self.tell(FormEvent::TableButton {
                row: row.key,
                button,
                item: table.selected(),
            });
        }
    }

    /// Report a new selection, if the list has one. A list says twice that
    /// it changed, once for the row that loses the selection, so this waits
    /// for a message of its own.
    pub(super) fn flush_selections(&self) {
        self.each_table(|row, list, table| {
            if !list.selection_due.replace(false) {
                return;
            }
            let selected = list.selected();
            let other = list.selection.borrow_mut().send(selected);
            {
                let _quiet = self.quiet();
                list.show_detail(table);
            }
            if other {
                self.tell(FormEvent::Select {
                    row: row.key,
                    item: selected,
                });
            }
        });
        self.sync_accept();
    }

    /// The text in the search field changed.
    fn search(&self) {
        if *self.query.borrow() == self.search.get().text() {
            return;
        }
        self.flush_selections();
        if let Err(reason) = self.refresh() {
            return self.fail(reason);
        }
        if !self.rows().table_window {
            return;
        }
        // The selection is always a row that the user sees. A window that
        // chooses one starts at the first.
        let chooses = self.accept_key().is_some();
        self.each_table(|_, list, _| {
            if chooses && list.selected().is_none() {
                let _quiet = self.quiet();
                list.select(list.first(), true);
            }
            list.selection_due.set(true);
        });
        self.flush_selections();
    }

    /// The user chose a page in the list of pages.
    fn go(&self) {
        let Ok(page) = usize::try_from(self.pages.get().send(LB_GETCURSEL, 0, 0)) else {
            return;
        };
        {
            let _quiet = self.quiet();
            self.search.get().set_text("");
        }
        let other = self.page.borrow_mut().send(page);
        if let Err(reason) = self.refresh() {
            return self.fail(reason);
        }
        if other {
            self.tell(FormEvent::Page(page));
        }
    }

    /// Handle what a control of the frame or the pane reports.
    fn command(&self, control: Control, id: usize, code: u32) {
        if self.quiet.get() > 0 {
            return;
        }
        if control.exists() && control == self.search.get() {
            if code == EN_CHANGE {
                self.search();
            }
            return;
        }
        if control.exists() && control == self.pages.get() {
            if code == LBN_SELCHANGE {
                self.go();
            }
            return;
        }
        match (id, code) {
            (ACCEPT, BN_CLICKED) => return self.choose(),
            (CLOSE, BN_CLICKED) => return self.close(),
            (CANCEL, BN_CLICKED) => return self.escape(),
            _ => {}
        }
        let rows = self.rows();
        let Some((row, part)) = rows.find(control) else {
            return;
        };
        let key = row.key;
        match (&row.kind, part, code) {
            (Kind::Toggle(echo), _, BN_CLICKED) => {
                let on = control.send(BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
                echo.borrow_mut().send(on);
                self.tell(FormEvent::Toggle { row: key, on });
            }
            (Kind::Button, _, BN_CLICKED) => self.tell(FormEvent::Press { row: key }),
            (Kind::Table(table), Part::Button(button), BN_CLICKED) => {
                self.flush_selections();
                self.tell(FormEvent::TableButton {
                    row: key,
                    button,
                    item: table.selected(),
                });
            }
            (Kind::Choice { selected, .. }, ..) => {
                if let Some(option) = self.chosen(control, code, selected) {
                    self.tell(FormEvent::Choose { row: key, option });
                }
            }
            (Kind::Table(table), Part::Filter, _) => {
                if let Some(filter) = self.chosen(control, code, &table.filter_choice) {
                    self.tell(FormEvent::Filter { row: key, filter });
                }
            }
            (Kind::Text(_), _, EN_KILLFOCUS) => self.finish(row),
            _ => {}
        }
    }

    /// What the user chose in a drop-down list, if this report says so.
    fn chosen(&self, list: Control, code: u32, echo: &RefCell<Echo<usize>>) -> Option<usize> {
        match code {
            // The arrow keys change a closed list at once. An open one counts
            // when the user confirms an entry.
            CBN_SELENDOK | CBN_SELCHANGE
                if code == CBN_SELENDOK || list.send(CB_GETDROPPEDSTATE, 0, 0) == 0 =>
            {
                let option = usize::try_from(list.send(CB_GETCURSEL, 0, 0)).ok()?;
                echo.borrow_mut().send(option).then_some(option)
            }
            // A canceled list would keep the entry that was highlighted.
            CBN_CLOSEUP => {
                list.choose(*echo.borrow().latest());
                None
            }
            _ => None,
        }
    }

    /// Handle a report of a list. Some is the answer to it.
    ///
    /// # Safety
    ///
    /// `lparam` must be that of a `WM_NOTIFY` message.
    unsafe fn notice(&self, lparam: LPARAM) -> Option<isize> {
        // SAFETY: Every such message points to an NMHDR.
        let from = Control(unsafe { (*(lparam as *const NMHDR)).hwndFrom });
        let rows = self.rows();
        let (row, table) = rows.tables().find(|(_, table)| table.list == from)?;
        // SAFETY: The message is from this table's list.
        match unsafe { table.notice(lparam, self.quiet.get() > 0) } {
            Notice::Nothing => {}
            Notice::Reply(answer) => return Some(answer),
            Notice::Selected => {
                if !table.selection_due.replace(true) {
                    // SAFETY: Posts a message without parameters to this
                    // thread's own window.
                    unsafe { PostMessageW(self.dialog.get(), WM_SELECTION, 0, 0) };
                }
            }
            Notice::Checked { item, on } => {
                let row = row.key;
                self.tell(FormEvent::Check { row, item, on });
            }
            Notice::Opened => self.choose(),
        }
        None
    }

    /// Take what the archive window left in the mailbox.
    fn read_mail(&self) {
        let (form, activate, close) = {
            let mut mail = self.link.mail();
            mail.posted = false;
            (
                mail.form.take(),
                std::mem::take(&mut mail.activate),
                mail.close,
            )
        };
        if let Some(form) = form
            && let Err(reason) = self.take(form)
        {
            return self.fail(reason);
        }
        if close {
            self.close();
        } else if activate {
            // SAFETY: A refused activation changes nothing.
            unsafe { SetForegroundWindow(self.dialog.get()) };
        }
    }

    // The end.

    fn fail(&self, reason: String) {
        self.failure.replace(Some(reason));
        self.leave();
    }

    /// Close the window. Leaving a field ends its editing, and so does this.
    fn close(&self) {
        // SAFETY: Reads this thread's focus.
        let focus = Control(unsafe { GetFocus() });
        let rows = self.rows();
        if !self.closing.get()
            && let Some((row, _)) = rows.find(focus)
        {
            self.finish(row);
        }
        self.leave();
    }

    /// Close the window and drop a text that the user has not finished.
    fn leave(&self) {
        if self.closing.replace(true) {
            return;
        }
        // For good: the controls that go away have nothing to say.
        std::mem::forget(self.quiet());
        // Windows activates the owner next, which has to be on by then.
        self.free_owner();
        // SAFETY: Destroys this thread's own window.
        unsafe { DestroyWindow(self.dialog.get()) };
    }

    fn free_owner(&self) {
        if self.owner_is_off.replace(false) {
            // SAFETY: An owner that is gone is refused.
            unsafe { EnableWindow(self.owner, 1) };
        }
    }

    /// The window is being destroyed.
    fn gone(&self) {
        if !self.closing.replace(true) {
            std::mem::forget(self.quiet());
        }
        self.link.mail().window = 0;
        self.free_owner();
        // SAFETY: Ends this thread's message loop.
        unsafe { PostQuitMessage(0) };
    }

    // Window messages.

    fn least_size(&self, info: &mut MINMAXINFO) {
        let dialog = self.dialog.get();
        if dialog.is_null() {
            return;
        }
        let ruler = self.ruler();
        let pages = self.form.borrow().pages.len() > 1;
        let [width, height] = if pages { MIN_PAGES } else { MIN_ONE };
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

    /// Color the line of explanation and the text of an empty list. The
    /// answer is the brush behind them, or zero for the usual colors.
    fn colors(&self, dc: HDC, control: Control) -> isize {
        let rows = self.rows();
        let (text, back) = if rows.controls.iter().any(|row| row.detail == control) {
            (COLOR_BTNTEXT, COLOR_3DFACE)
        } else if rows.tables().any(|(_, table)| table.empty == control) {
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
        // SAFETY: The DC belongs to this paint. System brushes are shared.
        unsafe {
            SetTextColor(dc, GetSysColor(text));
            SetBkColor(dc, GetSysColor(back));
            GetSysColorBrush(back) as isize
        }
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.leave();
        let bold = self.bold.get();
        if !bold.is_null() {
            // SAFETY: The controls that used the font are gone.
            unsafe { DeleteObject(bold) };
        }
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

unsafe extern "system" fn frame_proc(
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
        WM_SELECTION => session.flush_selections(),
        // SAFETY: Checks a handle.
        WM_TIMER if wparam == OWNER_TIMER && unsafe { IsWindow(session.owner) } == 0 => {
            session.close();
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
            // Only top-level windows hear of new colors.
            for (_, table) in session.rows().tables() {
                table.list.send(WM_SYSCOLORCHANGE, 0, 0);
            }
            return 0;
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

unsafe extern "system" fn pane_proc(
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
            // SAFETY: `lparam` is that of this WM_NOTIFY. The answer goes
            // where the dialog manager looks for it.
            unsafe {
                let Some(answer) = session.notice(lparam) else {
                    return 0;
                };
                SetWindowLongPtrW(pane, DWLP_MSGRESULT, answer);
            }
        }
        WM_VSCROLL => session.scroll_by_bar((wparam & 0xffff) as i32),
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xffff) as u16;
            session.scroll_by_wheel(i32::from(delta.cast_signed()));
        }
        WM_CTLCOLORSTATIC => return session.colors(wparam as HDC, Control(lparam as HWND)),
        // A field with several lines sends this when it gets Escape.
        WM_CLOSE => {}
        _ => return 0,
    }
    1
}
