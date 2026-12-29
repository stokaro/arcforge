//! One open form window: its frame, its messages and what the user does.

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;
use std::rc::Rc;

use arcforge_form::{Form, FormEvent, Order};
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DeleteObject, FW_BOLD, FW_NORMAL, GetMonitorInfoW, GetObjectW, HFONT,
    LOGFONTW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_NOTIFYITEMDRAW, HDM_GETFOCUSEDITEM,
    ICC_BAR_CLASSES, ICC_LISTVIEW_CLASSES, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
    InitCommonControlsEx, LVIS_SELECTED, LVN_ITEMCHANGED, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
    NMLISTVIEW, NMLVCUSTOMDRAW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, VK_CONTROL, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_F, VK_LEFT,
    VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_CLICK, BM_GETCHECK, BM_SETSTYLE, BN_CLICKED, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_GETCURSEL,
    CB_GETDROPPEDSTATE, CBN_CLOSEUP, CBN_SELCHANGE, CBN_SELENDOK, CreateDialogIndirectParamW,
    DM_SETDEFID, DS_CENTER, DS_CONTROL, DS_MODALFRAME, DestroyWindow, EN_CHANGE, EN_KILLFOCUS,
    ES_AUTOHSCROLL, GetClientRect, GetNextDlgTabItem, GetWindowRect, IDCANCEL, IDCLOSE, IDOK,
    IsIconic, IsZoomed, MSG, PostMessageW, PostQuitMessage, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER,
    SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, UIS_CLEAR, UISF_HIDEFOCUS,
    WM_CHANGEUISTATE, WM_GETFONT, WM_KEYDOWN, WM_MOUSEWHEEL, WM_NEXTDLGCTL, WM_SETFONT,
    WM_SYSCOLORCHANGE, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_EX_CLIENTEDGE, WS_GROUP, WS_POPUP,
    WS_SYSMENU, WS_TABSTOP, WS_THICKFRAME, WS_VISIBLE, WS_VSCROLL,
};

use super::contents::{Rows, Shown};
use super::controls::{BUTTON, Builder, Control, EDIT, Ruler, STATIC};
use super::dark;
use super::list::Pages;
use super::messages::{frame_proc, pane_proc};
use super::password::PasswordControls;
use super::rows::{Kind, Part, RowControls};
use super::table::{Notice, TableControls};
use super::{Link, SS_EDITCONTROL, SS_NOPREFIX, WM_MAIL};
use crate::OwnerWindow;
use crate::form_sync::Echo;
use crate::windows::dialog_template::Template;

/// The user moved the selection of a table.
pub(super) const WM_SELECTION: u32 = WM_MAIL + 1;

/// Looks whether the owner is still there, every quarter of a second. Windows
/// destroys an owned window along with its owner only when both belong to the
/// same thread.
pub(super) const OWNER_TIMER: usize = 1;
const OWNER_CHECK: u32 = 250;

pub(super) const SEARCH: usize = 101;
pub(super) const PAGES: usize = 103;
pub(super) const ROWS: usize = 1000;
pub(super) const ACCEPT: usize = IDOK as usize;
pub(super) const CLOSE: usize = IDCLOSE as usize;
/// The buttons of an assistant between its pages.
pub(super) const BACK: usize = 110;
pub(super) const NEXT: usize = 111;
const CANCEL: usize = IDCANCEL as usize;

/// Window sizes in dialog units, without the frame.
const SIZE_PAGES: [u16; 2] = [430, 270];
const SIZE_TABLE: [u16; 2] = [470, 280];
const SIZE_PAGE: [u16; 2] = [350, 370];
const SIZE_BRIEF: [u16; 2] = [360, 178];
const SIZE_STEPS: [u16; 2] = [480, 310];

/// What an assistant has besides its pages. Other windows hide it.
pub(super) struct Steps {
    /// The question of the page, over the pane.
    pub(super) question: Cell<Control>,
    /// The line beside the buttons.
    pub(super) status: Cell<Control>,
    pub(super) back: Cell<Control>,
    pub(super) next: Cell<Control>,
    /// The work has begun, and the keyboard is on the status until it is
    /// over. Then it goes back to `before`.
    pub(super) waits: Cell<bool>,
    pub(super) before: Cell<Control>,
}

/// The state of the window. Window messages come back into it at any call
/// that sends one, so shared parts are copied out of their cells first.
pub(super) struct Session<'a> {
    pub(super) owner: HWND,
    /// Whether this window turned the owner off and has to turn it on.
    owner_is_off: Cell<bool>,
    link: &'a Link,
    notify: &'a dyn Fn(FormEvent),
    /// The texts that this window has reported, and the workspace before it.
    sent_edits: Cell<u64>,
    pub(super) form: RefCell<Rc<Form>>,
    pub(super) page: RefCell<Echo<usize>>,
    /// The titles in the list of pages.
    pub(super) titles: RefCell<Vec<String>>,
    pub(super) shown: RefCell<Option<Shown>>,
    pub(super) rows: RefCell<Rc<Rows>>,
    pub(super) dialog: Cell<HWND>,
    /// The scrolling child dialog with the rows.
    pub(super) pane: Cell<HWND>,
    /// Keep a user's resized window when switching back to the other form.
    other_size: Cell<Option<[i32; 2]>>,
    pub(super) search: Cell<Control>,
    pub(super) pages: Cell<Pages>,
    pub(super) accept: Cell<Control>,
    pub(super) close: Cell<Control>,
    pub(super) steps: Steps,
    /// The ID of the button that Return presses, zero before there is one.
    default: Cell<usize>,
    /// What was typed in the password fields of a page that is not shown.
    pub(super) kept_password: RefCell<super::password::Kept>,
    pub(super) font: Cell<HFONT>,
    pub(super) bold: Cell<HFONT>,
    /// The font of the question over a page.
    pub(super) large: Cell<HFONT>,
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
    /// The controls have their dark look.
    pub(super) dark: Cell<bool>,
    /// The controls of the page have to be made again.
    pub(super) stale: Cell<bool>,
    /// New controls wait until the user confirms or drops the text of an
    /// input method.
    pub(super) held: Cell<bool>,
    /// The user moved the selection in the list of pages.
    page_due: Cell<bool>,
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
            sent_edits: Cell::new(form.edits),
            page: RefCell::new(Echo::new(form.page)),
            form: RefCell::new(Rc::new(form)),
            titles: RefCell::default(),
            shown: RefCell::default(),
            rows: RefCell::default(),
            dialog: Cell::new(null_mut()),
            pane: Cell::new(null_mut()),
            other_size: Cell::new(None),
            search: Cell::new(Control::NONE),
            pages: Cell::new(Pages::NONE),
            accept: Cell::new(Control::NONE),
            close: Cell::new(Control::NONE),
            steps: Steps {
                question: Cell::new(Control::NONE),
                status: Cell::new(Control::NONE),
                back: Cell::new(Control::NONE),
                next: Cell::new(Control::NONE),
                waits: Cell::new(false),
                before: Cell::new(Control::NONE),
            },
            default: Cell::new(0),
            kept_password: RefCell::default(),
            font: Cell::new(null_mut()),
            bold: Cell::new(null_mut()),
            large: Cell::new(null_mut()),
            focused: Cell::new(Control::NONE),
            query: RefCell::default(),
            scroll: Cell::new(0),
            content: Cell::new(0),
            line: Cell::new(1),
            wheel: Cell::new(0),
            quiet: Cell::new(0),
            closing: Cell::new(false),
            dark: Cell::new(dark::is_on()),
            stale: Cell::new(false),
            held: Cell::new(false),
            page_due: Cell::new(false),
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

    pub(super) fn tell(&self, event: FormEvent) {
        if event.is_text() {
            self.sent_edits.set(self.sent_edits.get() + 1);
        }
        (self.notify)(event);
    }

    /// Whether the form knows every text that the user typed.
    pub(super) fn is_answered(&self) -> bool {
        self.form.borrow().edits >= self.sent_edits.get()
    }

    /// Make the window, show it and give it the keyboard.
    pub(super) fn open(&self, modal: bool, points: u16) -> Result<(), String> {
        let classes = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_STANDARD_CLASSES | ICC_BAR_CLASSES,
        };
        // SAFETY: Registers system classes from an initialized structure.
        if unsafe { InitCommonControlsEx(&raw const classes) } == 0 {
            return Err("Windows could not load the list control".into());
        }
        self.create(points)?;
        self.accept_files();
        self.refresh()?;
        self.center(false);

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
        let size = if form.brief().is_some() {
            SIZE_BRIEF
        } else if form.assistant.is_some() {
            SIZE_STEPS
        } else if form.pages.len() > 1 {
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
        dark::set_caption(dialog, self.dark.get());
        self.set_fonts();

        let mut frame = Builder {
            parent: dialog,
            font: self.font.get(),
            next_id: SEARCH - 1,
            dark: self.dark.get(),
            failure: None,
        };
        // A hidden label before each of the first two controls names it for
        // a screen reader.
        frame.add(STATIC, "", SS_NOPREFIX, 0);
        let field = WS_TABSTOP | WS_GROUP | ES_AUTOHSCROLL as u32;
        self.search
            .set(frame.add(EDIT, "", field, WS_EX_CLIENTEDGE));
        frame.add(STATIC, "Pages", 0, 0);
        self.pages.set(Pages::add(&mut frame));
        let question = frame.add(STATIC, "", SS_NOPREFIX | SS_EDITCONTROL, 0);
        question.send(WM_SETFONT, self.large.get() as usize, 0);
        self.steps.question.set(question);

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
        dark::dress_scroller(pane, self.dark.get());

        self.steps
            .status
            .set(frame.add(STATIC, "", SS_NOPREFIX | SS_EDITCONTROL, 0));
        let button = WS_TABSTOP | WS_GROUP;
        frame.next_id = BACK;
        self.steps.back.set(frame.add(BUTTON, "", button, 0));
        frame.next_id = NEXT;
        self.steps.next.set(frame.add(BUTTON, "", button, 0));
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

    /// Start over the owner. When changing forms, stay on the monitor
    /// where the user put the dialog and keep its center if there is room.
    pub(super) fn center(&self, switching: bool) {
        let dialog = self.dialog.get();
        let anchor = if switching { dialog } else { self.owner };
        let mut window = RECT::default();
        let mut owner = RECT::default();
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..MONITORINFO::default()
        };
        // SAFETY: The structures state their sizes and receive plain data.
        unsafe {
            let screen = MonitorFromWindow(anchor, MONITOR_DEFAULTTONEAREST);
            if (switching && (IsIconic(dialog) != 0 || IsZoomed(dialog) != 0))
                || GetWindowRect(dialog, &raw mut window) == 0
                || GetWindowRect(anchor, &raw mut owner) == 0
                || GetMonitorInfoW(screen, &raw mut monitor) == 0
            {
                return;
            }
            let work = monitor.rcWork;
            if IsIconic(anchor) != 0 {
                owner = work;
            }
            let current = [window.right - window.left, window.bottom - window.top];
            let [width, height] = if switching {
                self.other_size.replace(Some(current)).unwrap_or_else(|| {
                    let [w, h] = if self.form().brief().is_some() {
                        SIZE_BRIEF
                    } else {
                        SIZE_STEPS
                    };
                    let ruler = self.ruler();
                    let mut client = RECT::default();
                    GetClientRect(dialog, &raw mut client);
                    [
                        ruler.x(w.into()) + current[0] - client.right,
                        ruler.y(h.into()) + current[1] - client.bottom,
                    ]
                })
            } else {
                current
            };
            let width = width.min(work.right - work.left);
            let height = height.min(work.bottom - work.top);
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
    pub(super) fn set_fonts(&self) {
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
        // The question of a page is a third larger, as the main instruction
        // of a task dialog.
        description.lfWeight = FW_NORMAL as i32;
        description.lfHeight = description.lfHeight * 4 / 3;
        // SAFETY: As above.
        let large = unsafe { CreateFontIndirectW(&raw const description) };
        let before = [self.bold.replace(bold), self.large.replace(large)];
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
        self.steps
            .question
            .get()
            .send(WM_SETFONT, large as usize, 1);
        for font in before.into_iter().filter(|font| !font.is_null()) {
            // SAFETY: No control uses the old font anymore.
            unsafe { DeleteObject(font) };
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

    /// The native list moves its highlight on hover without notifying the
    /// combo's parent. Read the new index after the list handles the move.
    /// Only a choice notification can commit a setting.
    pub(super) fn follow_pointer(&self) {
        for row in &self.rows().controls {
            if let Kind::Choice {
                previews: Some(samples),
                ..
            } = &row.kind
                && row.control.send(CB_GETDROPPEDSTATE, 0, 0) != 0
            {
                samples.follow(row.control);
            }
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
        let pages = self.pages.get().0;
        if let Some(brief) = self.form().brief()
            && let Some(field) = self
                .rows()
                .controls
                .iter()
                .find(|row| row.key == brief.focus && matches!(row.kind, Kind::Text(_)))
                .and_then(RowControls::first_field)
        {
            self.focus(field);
            field.select([0, u32::MAX]);
        } else if search.is_shown() && self.accept_key().is_some() {
            self.focus(search);
        } else if self.form().assistant.is_some() {
            // The list of files, where Delete and the arrow keys work.
            self.focus_contents();
        } else if pages.is_shown() {
            self.focus(pages);
        } else {
            self.focus_contents();
        }
    }

    /// The first control of the page that is on.
    fn focus_contents(&self) {
        let rows = self.rows();
        let first = rows.controls.iter().find_map(RowControls::first_field);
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
        let pressed = message.wParam as u16;
        if pressed == VK_TAB {
            return !down(VK_CONTROL) && !down(VK_MENU) && self.tab(target, down(VK_SHIFT));
        }
        if !down(VK_CONTROL) && !modified {
            let rows = self.rows();
            // Descriptions are separate static controls between the buttons.
            // Move within the actual group, skipping them and disabled choices.
            if matches!(pressed, VK_DOWN | VK_RIGHT | VK_UP | VK_LEFT)
                && let Some((row, Part::Option(at))) = rows.find(target)
                && let Kind::Radio { options, .. } = &row.kind
            {
                let count = options.len();
                let forward = matches!(pressed, VK_DOWN | VK_RIGHT);
                for step in 1..count {
                    let offset = if forward { step } else { count - step };
                    let button = options[(at + offset) % count].0;
                    if button.is_enabled() && button.is_shown() {
                        self.focus(button);
                        // Taking focus can already have selected the radio button.
                        if button.send(BM_GETCHECK, 0, 0) != BST_CHECKED as isize {
                            button.send(BM_CLICK, 0, 0);
                        }
                        break;
                    }
                }
                return true;
            }
            let titles = rows.tables().find(|(_, table)| table.titles() == target);
            if titles.is_some_and(|(row, table)| self.title_key(row.key, table, pressed)) {
                return true;
            }
        }
        match pressed {
            VK_F if down(VK_CONTROL) && !modified && self.search.get().is_shown() => {
                self.focus(self.search.get());
                self.search.get().select([0, u32::MAX]);
                true
            }
            VK_RETURN if down(VK_CONTROL) && !modified => self.start(),
            VK_RETURN if !down(VK_CONTROL) && !modified => self.enter(target),
            VK_DELETE if !down(VK_CONTROL) && !modified => self.delete(target),
            // The list of a table window follows the arrow keys while the
            // user types.
            VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT if !down(VK_CONTROL) && !modified => {
                let rows = self.rows();
                let is_window = rows.table_window && target == self.search.get();
                let searches = |table: &TableControls| {
                    is_window || (table.search.exists() && table.search == target)
                };
                let Some((_, table)) = rows.tables().find(|(_, table)| searches(table)) else {
                    return false;
                };
                table.list.send(WM_KEYDOWN, message.wParam, message.lParam);
                true
            }
            // An open drop-down list closes first.
            VK_ESCAPE if target.send(CB_GETDROPPEDSTATE, 0, 0) == 0 => {
                self.escape();
                true
            }
            _ => false,
        }
    }

    /// Tab, where the column titles of a sorted list are next. They belong to
    /// the list, so the dialog manager does not know them.
    fn tab(&self, target: Control, back: bool) -> bool {
        let rows = self.rows();
        let next = |from: Control| {
            // SAFETY: Looks up a control of this thread's dialog.
            Control(unsafe { GetNextDlgTabItem(self.dialog.get(), from.0, i32::from(back)) })
        };
        let titles = |list: Control| {
            let table = rows.tables().find(|(_, table)| table.list == list);
            table.map(|(_, table)| table.titles())
        };
        let on_titles = rows.tables().find(|(_, table)| {
            let titles = table.titles();
            titles.exists() && titles == target
        });
        let to = match on_titles {
            Some((_, table)) if back => Some(next(table.list)),
            Some((_, table)) => Some(table.list),
            None if back => titles(target),
            None => titles(next(target)),
        };
        let Some(to) = to.filter(|to| to.exists()) else {
            return false;
        };
        let cues = (UISF_HIDEFOCUS << 16 | UIS_CLEAR) as usize;
        Control(self.dialog.get()).send(WM_CHANGEUISTATE, cues, 0);
        self.focus(to);
        true
    }

    /// A key on the column titles of a sorted list. The arrow keys that move
    /// between the titles belong to the system's control.
    fn title_key(&self, row: u16, table: &TableControls, key: u16) -> bool {
        match key {
            VK_DOWN => self.focus(table.list),
            VK_SPACE | VK_RETURN => {
                let title = table.titles().send(HDM_GETFOCUSEDITEM, 0, 0);
                self.sort(row, table, usize::try_from(title).unwrap_or_default());
            }
            _ => return false,
        }
        true
    }

    /// Ask for the order of a click on the title of `column`.
    fn sort(&self, row: u16, table: &TableControls, column: usize) {
        let before = *table.order.borrow().latest();
        let order = Order::after_click(before, column);
        table.order.borrow_mut().send(Some(order));
        self.tell(FormEvent::Sort { row, order });
    }

    /// The Delete key in a list whose button takes a row away.
    fn delete(&self, target: Control) -> bool {
        let mut pressed = None;
        self.each_table(|row, list, table| {
            let button = table.delete.filter(|_| list.list == target);
            let is_on = |key| table.buttons.iter().any(|it| it.key == key && it.enabled);
            if let Some(button) = button.filter(|key| is_on(*key)) {
                pressed = Some(FormEvent::TableButton {
                    row: row.key,
                    button,
                    item: list.selected(),
                });
            }
        });
        let Some(event) = pressed else {
            return false;
        };
        self.flush_selections();
        self.tell(event);
        true
    }

    /// Return in a field. Elsewhere it presses the default button, which is
    /// for the dialog manager.
    fn enter(&self, target: Control) -> bool {
        let rows = self.rows();
        // In an assistant every field goes on, and a list does too.
        let field = rows.find(target).is_some_and(|(row, part)| {
            matches!(row.kind, Kind::Text(_))
                || matches!(
                    (&row.kind, part),
                    (Kind::Password(_), Part::Main | Part::Repeat)
                )
                || part == Part::Detail
        });
        if let Some(assistant) = self.form().assistant.as_ref().filter(|_| field) {
            match (rows.find(target), assistant.enter) {
                (Some((row, _)), Some((typed, button))) if row.key == typed => {
                    self.finish(row);
                    self.tell(FormEvent::Press { row: button });
                }
                _ => self.press_default(),
            }
            return true;
        }
        match rows.find(target) {
            Some((row, Part::Main)) if matches!(row.kind, Kind::Text(_)) => self.finish(row),
            // A field with several lines would look for a default button in
            // the pane, which has none.
            Some((_, Part::Detail)) if self.accept_key().is_some() => self.choose(),
            Some((_, Part::Detail)) => self.close(),
            Some((row, Part::Search)) => self.focus(row.control),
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
        } else if let Some((_, table)) = rows
            .tables()
            .find(|(_, table)| table.search.exists() && !table.search.text().is_empty())
        {
            table.search.set_text("");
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
                list.show_detail(table, &self.ruler());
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
        // The selection is always a row that the user sees. In a window that
        // chooses one, typing selects the first match that can be chosen.
        let chooses = self.accept_key().is_some();
        self.each_table(|_, list, _| {
            if chooses {
                let _quiet = self.quiet();
                list.select(list.first(), true);
            }
            list.selection_due.set(true);
        });
        self.flush_selections();
    }

    /// The text in the search field of a table changed.
    fn search_table(&self, row: &RowControls, table: &TableControls) {
        let text = table.search.text();
        if table.searched.replace(text.clone()) == text {
            return;
        }
        self.flush_selections();
        self.each_table(|controls, list, table| {
            if controls.key == row.key {
                let _quiet = self.quiet();
                let ruler = self.ruler();
                list.fill(table, "");
                list.center_empty(&ruler);
                list.show_detail(table, &ruler);
            }
        });
        self.tell(FormEvent::Search { row: row.key, text });
    }

    /// Follow the selection in the list of pages. The list tells about it
    /// twice, as a table does.
    pub(super) fn flush_page(&self) {
        if !self.page_due.replace(false) {
            return;
        }
        let Some(page) = self.pages.get().selected() else {
            // A click under the last page leaves the list without one.
            if let Err(reason) = self.refresh() {
                self.fail(reason);
            }
            return;
        };
        self.go_to(page);
    }

    /// Open a page. The workspace hears of it after it is on screen.
    pub(super) fn go_to(&self, page: usize) {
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

    /// Give Return to the button with this ID, and its look.
    pub(super) fn set_default(&self, id: usize) {
        if self.default.replace(id) == id {
            return;
        }
        Control(self.dialog.get()).send(DM_SETDEFID, id, 0);
        // The dialog manager moves the look of the default button only along
        // with the focus.
        for (button, its) in [
            (self.steps.next.get(), NEXT),
            (self.accept.get(), ACCEPT),
            (self.close.get(), CLOSE),
        ] {
            let style = if its == id {
                BS_DEFPUSHBUTTON
            } else {
                BS_PUSHBUTTON
            };
            button.send(BM_SETSTYLE, style as usize, 1);
        }
    }

    /// End the editing of the field with the keyboard, as leaving it does.
    pub(super) fn finish_focused(&self) {
        // SAFETY: Reads this thread's focus.
        let focus = Control(unsafe { GetFocus() });
        let rows = self.rows();
        if let Some((row, _)) = rows.find(focus) {
            self.finish(row);
        }
    }

    /// Handle what a control of the frame or the pane reports.
    pub(super) fn command(&self, control: Control, id: usize, code: u32) {
        if self.quiet.get() > 0 {
            return;
        }
        if control.exists() && control == self.search.get() {
            if code == EN_CHANGE {
                self.search();
            }
            return;
        }
        match (id, code) {
            (ACCEPT, BN_CLICKED) if self.start() => return,
            (BACK, BN_CLICKED) => return self.step(-1),
            (NEXT, BN_CLICKED) => return self.step(1),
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
            (Kind::Button | Kind::Note { .. }, _, BN_CLICKED) => {
                self.tell(FormEvent::Press { row: key });
            }
            (Kind::Disclosure(echo), _, BN_CLICKED) => {
                let on = control.send(BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
                echo.borrow_mut().send(on);
                self.tell(FormEvent::Toggle { row: key, on });
            }
            // The arrow keys press the button that they reach.
            (Kind::Radio { selected, .. }, Part::Option(option), BN_CLICKED) => {
                if selected.borrow_mut().send(Some(option)) {
                    self.tell(FormEvent::Choose { row: key, option });
                }
            }
            (Kind::Password(password), Part::Main | Part::Repeat, EN_CHANGE) => {
                self.password_typed(key, password);
            }
            (Kind::Password(password), Part::Reveal, BN_CLICKED) => password.reveal(),
            (Kind::Password(password), Part::Suggest, BN_CLICKED) => {
                let filled = {
                    let _quiet = self.quiet();
                    password.suggest()
                };
                if filled {
                    self.password_typed(key, password);
                }
            }
            (Kind::Table(table), Part::Button(button), BN_CLICKED) => {
                self.flush_selections();
                self.tell(FormEvent::TableButton {
                    row: key,
                    button,
                    item: table.selected(),
                });
            }
            (
                Kind::Choice {
                    selected, previews, ..
                },
                ..,
            ) => {
                let chosen = self.chosen(control, code, selected);
                if let Some(samples) = previews {
                    samples.follow(control);
                }
                if let Some(option) = chosen {
                    self.tell(FormEvent::Choose { row: key, option });
                }
            }
            (Kind::Table(table), Part::Filter, _) => {
                if let Some(filter) = self.chosen(control, code, &table.filter_choice) {
                    self.tell(FormEvent::Filter { row: key, filter });
                }
            }
            (Kind::Table(table), Part::Search, EN_CHANGE) => self.search_table(row, table),
            (Kind::Text(_), _, EN_KILLFOCUS) => self.finish(row),
            (Kind::Text(_), _, EN_CHANGE) if self.form().is_live(key) => self.finish(row),
            _ => {}
        }
    }

    fn password_typed(&self, row: u16, password: &PasswordControls) {
        if let Some(entry) = password.entry() {
            password.line.repaint();
            self.tell(FormEvent::Password { row, entry });
        }
    }

    /// The user moved a slider.
    pub(super) fn slide(&self, slider: Control) {
        let rows = self.rows();
        if let Some((row, _)) = rows.find(slider)
            && let Kind::Scale { selected, .. } = &row.kind
            && let Some(option) = row.position()
            && selected.borrow_mut().send(option)
        {
            self.tell(FormEvent::Choose {
                row: row.key,
                option,
            });
        }
    }

    /// Files were dropped on the window.
    pub(super) fn files_dropped(&self, files: Vec<std::path::PathBuf>) {
        if self.form().assistant.is_some() && !files.is_empty() {
            self.finish_focused();
            self.tell(FormEvent::Files(files));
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
    pub(super) unsafe fn notice(&self, lparam: LPARAM) -> Option<isize> {
        // SAFETY: Every such message points to an NMHDR.
        let (from, code) = unsafe {
            let header = &*(lparam as *const NMHDR);
            (Control(header.hwndFrom), header.code)
        };
        if from == self.pages.get().0 {
            if code == NM_CUSTOMDRAW && self.form().assistant.is_some() {
                // SAFETY: This code of a list comes with an NMLVCUSTOMDRAW.
                let draw = unsafe { &*(lparam as *const NMLVCUSTOMDRAW) };
                return Some(self.draw_step(from, draw) as isize);
            }
            if code == NM_CUSTOMDRAW && self.dark.get() {
                // SAFETY: This code of a list comes with an NMLVCUSTOMDRAW.
                let draw = unsafe { &mut *(lparam as *mut NMLVCUSTOMDRAW) };
                if draw.nmcd.dwDrawStage == CDDS_PREPAINT {
                    return Some(CDRF_NOTIFYITEMDRAW as isize);
                }
                dark::color_row(from, draw);
                return Some(CDRF_DODEFAULT as isize);
            }
            if code == LVN_ITEMCHANGED && self.quiet.get() == 0 {
                // SAFETY: This code comes with an NMLISTVIEW.
                let change = unsafe { &*(lparam as *const NMLISTVIEW) };
                if (change.uOldState ^ change.uNewState) & LVIS_SELECTED != 0
                    && !self.page_due.replace(true)
                {
                    self.post(WM_SELECTION);
                }
            }
            return None;
        }
        let rows = self.rows();
        if code == NM_CUSTOMDRAW
            && self.dark.get()
            && let Some((row, _)) = rows.find(from)
            && matches!(row.kind, Kind::Toggle(_) | Kind::Radio { .. })
        {
            // SAFETY: This code comes with an NMCUSTOMDRAW.
            let draw = unsafe { &*(lparam as *const NMCUSTOMDRAW) };
            return Some(dark::draw_check_box(from, draw) as isize);
        }
        let (row, table) = rows.tables().find(|(_, table)| table.list == from)?;
        // SAFETY: The message is from this table's list.
        match unsafe { table.notice(lparam, self.quiet.get() > 0) } {
            Notice::Nothing => {}
            Notice::Reply(answer) => return Some(answer),
            Notice::Selected => {
                if !table.selection_due.replace(true) {
                    self.post(WM_SELECTION);
                }
            }
            Notice::Checked { item, on } => {
                let row = row.key;
                self.tell(FormEvent::Check { row, item, on });
            }
            Notice::Opened => self.choose(),
            Notice::Titled(column) => self.sort(row.key, table, column),
        }
        None
    }

    fn post(&self, message: u32) {
        // SAFETY: Posts a message without parameters to this thread's own
        // window.
        unsafe { PostMessageW(self.dialog.get(), message, 0, 0) };
    }

    /// Turn dark or light along with the archive window.
    pub(super) fn follow_appearance(&self) {
        let dark = dark::is_on();
        if self.closing.get() || self.dark.replace(dark) == dark {
            return;
        }
        let dialog = Control(self.dialog.get());
        dark::set_caption(dialog.0, dark);
        for control in dialog.children() {
            dark::dress(control, dark);
        }
        dark::dress_scroller(self.pane.get(), dark);
        // The boxes in a list keep the look that they were made with.
        self.stale.set(true);
        if let Err(reason) = self.refresh() {
            return self.fail(reason);
        }
        dialog.repaint_all();
    }

    /// Make the controls that waited for an input method.
    pub(super) fn release(&self) {
        if self.held.get()
            && !self.closing.get()
            && let Err(reason) = self.refresh()
        {
            self.fail(reason);
        }
    }

    /// The system has other colors.
    pub(super) fn follow_colors(&self) {
        let rows = self.rows();
        let tables = rows.tables().map(|(_, table)| table.list);
        for list in tables.chain([self.pages.get().0]) {
            dark::dress(list, self.dark.get());
            // Only top-level windows hear of new colors.
            list.send(WM_SYSCOLORCHANGE, 0, 0);
        }
    }

    /// Take what the archive window left in the mailbox.
    pub(super) fn read_mail(&self) {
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
        self.follow_appearance();
        #[cfg(feature = "native-capture")]
        if std::mem::take(&mut self.link.mail().detail_end) {
            for (_, table) in self.rows().tables() {
                table.show_detail_end();
            }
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
    pub(super) fn close(&self) {
        if !self.closing.get() {
            self.finish_focused();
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
        for row in &self.rows().controls {
            if let Kind::Password(password) = &row.kind {
                password.clear();
            }
        }
        self.kept_password.take();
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
    pub(super) fn gone(&self) {
        if !self.closing.replace(true) {
            std::mem::forget(self.quiet());
        }
        self.link.mail().window = 0;
        self.free_owner();
        // SAFETY: Ends this thread's message loop.
        unsafe { PostQuitMessage(0) };
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.leave();
        for font in [self.bold.get(), self.large.get()] {
            if !font.is_null() {
                // SAFETY: The controls that used the font are gone.
                unsafe { DeleteObject(font) };
            }
        }
    }
}
