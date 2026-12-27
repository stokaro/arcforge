//! System controls of a form window, and the room their text needs.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    DRAW_TEXT_FORMAT, DT_CALCRECT, DT_EDITCONTROL, DT_EXPANDTABS, DT_NOPREFIX, DT_WORDBREAK,
    DrawTextW, GetDC, GetStockObject, HDC, HFONT, HGDIOBJ, InvalidateRect, MapWindowPoints,
    RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RedrawWindow, ReleaseDC, SYSTEM_FONT,
    SelectObject,
};
use windows_sys::Win32::UI::Controls::{EM_GETSEL, EM_SETSEL};
use windows_sys::Win32::UI::Input::Ime::{
    GCS_COMPSTR, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_SETCHECK, CB_ADDSTRING, CB_RESETCONTENT, CB_SETCURSEL, CB_SETDROPPEDWIDTH, CreateWindowExW,
    DestroyWindow, GW_CHILD, GW_HWNDNEXT, GW_HWNDPREV, GWL_EXSTYLE, GWL_STYLE, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, HMENU, MapDialogRect,
    SW_HIDE, SW_SHOWNA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SendMessageW, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
    WM_SETFONT, WM_SETREDRAW, WS_BORDER, WS_CHILD, WS_EX_CLIENTEDGE, WS_VISIBLE,
};

use super::dark::dress;

pub(super) const STATIC: &str = "STATIC";
pub(super) const EDIT: &str = "EDIT";
pub(super) const BUTTON: &str = "BUTTON";
pub(super) const COMBO: &str = "COMBOBOX";
pub(super) const LIST_VIEW: &str = "SysListView32";
pub(super) const SLIDER: &str = "msctls_trackbar32";

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A control of the window, or none. User32 checks every handle it gets, so
/// these calls are harmless on a control that is gone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Control(pub(super) HWND);

impl Control {
    pub(super) const NONE: Self = Self(null_mut());

    pub(super) fn exists(self) -> bool {
        !self.0.is_null()
    }

    /// Send a message whose parameters are plain numbers.
    pub(super) fn send(self, message: u32, wparam: usize, lparam: isize) -> isize {
        // SAFETY: The callers in this module tree pass no pointers here.
        unsafe { SendMessageW(self.0, message, wparam, lparam) }
    }

    /// Send a message that reads or fills the structure its definition names.
    pub(super) fn send_struct<T>(self, message: u32, wparam: usize, value: &mut T) -> isize {
        // SAFETY: The callers pair each message with its documented
        // structure, which outlives the synchronous call on this thread.
        unsafe { SendMessageW(self.0, message, wparam, (&raw mut *value) as isize) }
    }

    /// Send a message that copies a string.
    pub(super) fn send_text(self, message: u32, wparam: usize, text: &str) -> isize {
        let text = wide(text);
        // SAFETY: The control copies the terminated string before it returns.
        unsafe { SendMessageW(self.0, message, wparam, text.as_ptr() as isize) }
    }

    pub(super) fn text(self) -> String {
        // SAFETY: The buffer has room for the length Windows reports, which
        // is at least the length it then writes, and for the terminator.
        unsafe {
            let length = usize::try_from(GetWindowTextLengthW(self.0)).unwrap_or_default();
            let mut buffer = vec![0; length + 1];
            let written = GetWindowTextW(self.0, buffer.as_mut_ptr(), buffer.len() as i32);
            buffer.truncate(usize::try_from(written).unwrap_or_default());
            String::from_utf16_lossy(&buffer)
        }
    }

    /// Change the text. False when the control shows it already.
    pub(super) fn set_text(self, text: &str) -> bool {
        if self.text() == text {
            return false;
        }
        // SAFETY: The control copies the terminated string before it returns.
        unsafe { SetWindowTextW(self.0, wide(text).as_ptr()) };
        true
    }

    /// Change the text to a password, and wipe the copy that the call needs.
    pub(super) fn set_secret(self, text: &str) {
        // Room for the terminator from the start, so nothing is moved.
        let mut units = Vec::with_capacity(text.len() + 1);
        units.extend(text.encode_utf16());
        units.push(0);
        // SAFETY: The control copies the terminated string before it returns.
        unsafe { SetWindowTextW(self.0, units.as_ptr()) };
        super::super::password::wipe(&mut units);
    }

    pub(super) fn set_checked(self, checked: bool) {
        self.send(BM_SETCHECK, usize::from(checked), 0);
    }

    /// Fill a drop-down list. `drop` is the width its open list needs.
    pub(super) fn set_options(self, options: &[String], drop: i32) {
        self.send(CB_RESETCONTENT, 0, 0);
        for option in options {
            self.send_text(CB_ADDSTRING, 0, option);
        }
        self.send(CB_SETDROPPEDWIDTH, usize::try_from(drop).unwrap_or(0), 0);
    }

    pub(super) fn choose(self, option: usize) {
        self.send(CB_SETCURSEL, option, 0);
    }

    /// The selected characters of an edit control, as their first and last
    /// position.
    pub(super) fn selection(self) -> [u32; 2] {
        let [mut from, mut to] = [0_u32; 2];
        // SAFETY: The message writes both positions before it returns.
        unsafe {
            SendMessageW(
                self.0,
                EM_GETSEL,
                (&raw mut from) as usize,
                (&raw mut to) as isize,
            )
        };
        [from, to]
    }

    pub(super) fn select(self, [from, to]: [u32; 2]) {
        self.send(EM_SETSEL, from as usize, to as isize);
    }

    pub(super) fn has_focus(self) -> bool {
        // SAFETY: Reads this thread's focus.
        self.exists() && unsafe { GetFocus() } == self.0
    }

    /// Whether an input method has text for this control that the user has
    /// not confirmed.
    pub(super) fn composes(self) -> bool {
        #[cfg(test)]
        if super::tests::COMPOSES.load(std::sync::atomic::Ordering::SeqCst) {
            return true;
        }
        // SAFETY: Asks the input context of this thread's control for the
        // length of that text, without a buffer, and gives the context back.
        unsafe {
            let context = ImmGetContext(self.0);
            if context.is_null() {
                return false;
            }
            let length = ImmGetCompositionStringW(context, GCS_COMPSTR, null_mut(), 0);
            ImmReleaseContext(self.0, context);
            length > 0
        }
    }

    pub(super) fn is_enabled(self) -> bool {
        // SAFETY: Reads a window state.
        unsafe { IsWindowEnabled(self.0) != 0 }
    }

    pub(super) fn style(self) -> u32 {
        // SAFETY: Reads a window style.
        unsafe { GetWindowLongPtrW(self.0, GWL_STYLE) as u32 }
    }

    pub(super) fn set_style(self, style: u32) {
        if self.style() != style {
            // SAFETY: Changes only the style bits of this module's control.
            unsafe { SetWindowLongPtrW(self.0, GWL_STYLE, style as isize) };
            self.repaint();
        }
    }

    pub(super) fn is_shown(self) -> bool {
        self.style() & WS_VISIBLE != 0
    }

    pub(super) fn show(self, shown: bool) {
        if self.exists() && self.is_shown() != shown {
            // SAFETY: Shows or hides a control without activation.
            unsafe { ShowWindow(self.0, if shown { SW_SHOWNA } else { SW_HIDE }) };
        }
    }

    /// Hold painting while many items change, then paint once.
    pub(super) fn hold(self, held: bool) {
        self.send(WM_SETREDRAW, usize::from(!held), 0);
        if !held {
            self.repaint();
        }
    }

    pub(super) fn repaint(self) {
        // No window would mean all of them.
        if !self.exists() {
            return;
        }
        // SAFETY: Marks the whole client area for the next paint.
        unsafe { InvalidateRect(self.0, null(), 1) };
    }

    pub(super) fn use_plain_border(self) {
        // SAFETY: Changes the border of this thread's control and lets it
        // measure its frame again.
        unsafe {
            let extended = GetWindowLongPtrW(self.0, GWL_EXSTYLE) as u32;
            let extended = extended & !WS_EX_CLIENTEDGE;
            SetWindowLongPtrW(self.0, GWL_EXSTYLE, extended as isize);
            self.set_style(self.style() | WS_BORDER);
            let same = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            SetWindowPos(self.0, null_mut(), 0, 0, 0, 0, same | SWP_FRAMECHANGED);
        }
    }

    /// Paint the window, its frame and everything in it again.
    pub(super) fn repaint_all(self) {
        let all = RDW_ERASE | RDW_FRAME | RDW_INVALIDATE | RDW_ALLCHILDREN;
        // SAFETY: Marks this thread's window for the next paint.
        unsafe { RedrawWindow(self.0, null(), null_mut(), all) };
    }

    /// The rectangle in the coordinates of `parent`.
    pub(super) fn rect(self, parent: HWND) -> RECT {
        let mut rect = RECT::default();
        // SAFETY: A RECT is two points, which the call maps in place.
        unsafe {
            GetWindowRect(self.0, &raw mut rect);
            MapWindowPoints(null_mut(), parent, (&raw mut rect).cast::<POINT>(), 2);
        }
        rect
    }

    pub(super) fn height(self) -> i32 {
        let rect = self.rect(null_mut());
        rect.bottom - rect.top
    }

    /// Put this control after `previous` in the Tab order.
    pub(super) fn order_after(self, previous: Self) {
        // SAFETY: Both are children of the same dialog on this thread.
        unsafe {
            SetWindowPos(
                self.0,
                previous.0,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
    }

    /// The control before this one in the Tab order.
    pub(super) fn previous(self) -> Self {
        // SAFETY: Looks up a sibling of this thread's window.
        Self(unsafe { GetWindow(self.0, GW_HWNDPREV) })
    }

    /// The direct children, in Tab order.
    pub(super) fn children(self) -> Vec<Self> {
        let mut found = Vec::new();
        if !self.exists() {
            return found;
        }
        // SAFETY: Looks up windows of this thread, which nothing else changes
        // meanwhile.
        let mut child = unsafe { GetWindow(self.0, GW_CHILD) };
        while !child.is_null() {
            found.push(Self(child));
            // SAFETY: As above.
            child = unsafe { GetWindow(child, GW_HWNDNEXT) };
        }
        found
    }

    pub(super) fn destroy(self) {
        if self.exists() {
            // SAFETY: The control belongs to this thread.
            unsafe { DestroyWindow(self.0) };
        }
    }
}

/// A control and where it goes, in its parent's coordinates.
pub(super) struct Place {
    pub(super) control: Control,
    pub(super) parent: HWND,
    pub(super) at: [i32; 2],
    pub(super) size: [i32; 2],
    /// A closed drop-down list chooses its own height; `size` then holds the
    /// height of the open one.
    pub(super) drops: bool,
}

impl Place {
    /// Move the control, unless it is there already.
    pub(super) fn apply(&self) {
        let now = self.control.rect(self.parent);
        let moved = [now.left, now.top] != self.at;
        let [width, height] = self.size;
        let resized =
            now.right - now.left != width || (!self.drops && now.bottom - now.top != height);
        if !moved && !resized {
            return;
        }
        // Labels and buttons wrap their text to the width, so the old pixels
        // are of no use.
        let copy = if resized { SWP_NOCOPYBITS } else { 0 };
        // SAFETY: Moves a control of this thread inside its parent.
        unsafe {
            SetWindowPos(
                self.control.0,
                null_mut(),
                self.at[0],
                self.at[1],
                width.max(0),
                height.max(0),
                SWP_NOZORDER | SWP_NOACTIVATE | copy,
            )
        };
    }
}

/// Creates the controls of one parent, in Tab order.
pub(super) struct Builder {
    pub(super) parent: HWND,
    pub(super) font: HFONT,
    pub(super) next_id: usize,
    pub(super) dark: bool,
    /// Why a control could not be made.
    pub(super) failure: Option<String>,
}

impl Builder {
    pub(super) fn add(&mut self, class: &str, text: &str, style: u32, extended: u32) -> Control {
        let id = self.next_id;
        self.next_id += 1;
        // SAFETY: A child of a live dialog of this thread, of a system class,
        // with strings that outlive the call. A child window takes its ID in
        // place of a menu.
        let window = unsafe {
            CreateWindowExW(
                extended,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_CHILD | style,
                0,
                0,
                0,
                0,
                self.parent,
                id as HMENU,
                null_mut(),
                null(),
            )
        };
        if window.is_null() && self.failure.is_none() {
            self.failure = Some(std::io::Error::last_os_error().to_string());
        }
        let control = Control(window);
        control.send(WM_SETFONT, self.font as usize, 0);
        if self.dark || class == LIST_VIEW || class == STATIC {
            dress(control, self.dark);
        }
        control
    }
}

/// Measures text in the dialog's fonts and converts dialog units to pixels.
pub(super) struct Ruler {
    window: HWND,
    dc: HDC,
    before: HGDIOBJ,
    font: HFONT,
    bold: HFONT,
    /// The pixels of 4 horizontal and 8 vertical dialog units.
    base: [i32; 2],
}

impl Ruler {
    pub(super) fn new(dialog: HWND, font: HFONT, bold: HFONT) -> Self {
        let mut unit = RECT {
            left: 0,
            top: 0,
            right: 4,
            bottom: 8,
        };
        // SAFETY: The DC goes back, with its first font, when the ruler drops.
        unsafe {
            MapDialogRect(dialog, &raw mut unit);
            let dc = GetDC(dialog);
            Self {
                window: dialog,
                dc,
                before: SelectObject(dc, font),
                font,
                bold,
                base: [unit.right.max(1), unit.bottom.max(1)],
            }
        }
    }

    /// Horizontal dialog units in pixels.
    pub(super) fn x(&self, units: i32) -> i32 {
        (units * self.base[0] + 2) / 4
    }

    /// Vertical dialog units in pixels.
    pub(super) fn y(&self, units: i32) -> i32 {
        (units * self.base[1] + 4) / 8
    }

    /// The width of `text` without wrapping.
    pub(super) fn width(&self, text: &str) -> i32 {
        self.measure(text, None, false)[0]
    }

    /// The height of `text` wrapped to `width`, as a label draws it.
    pub(super) fn height(&self, text: &str, width: i32, bold: bool) -> i32 {
        self.measure(text, Some(width), bold)[1]
    }

    /// The height of `text` in another font, wrapped to `width`.
    pub(super) fn large_height(&self, text: &str, width: i32, font: HFONT) -> i32 {
        let large = Self {
            window: self.window,
            // SAFETY: Goes back when this ruler drops, in its first state.
            dc: unsafe { GetDC(self.window) },
            // SAFETY: Reads the font that a new DC has.
            before: unsafe { GetStockObject(SYSTEM_FONT) },
            font,
            bold: font,
            base: self.base,
        };
        large.height(text, width, false)
    }

    /// The height of one line.
    pub(super) fn line(&self) -> i32 {
        self.measure("X", None, false)[1]
    }

    fn measure(&self, text: &str, width: Option<i32>, bold: bool) -> [i32; 2] {
        if text.is_empty() {
            return [0, 0];
        }
        let text = wide(text);
        let mut rect = RECT {
            right: width.unwrap_or(0).max(1),
            ..RECT::default()
        };
        let mut format: DRAW_TEXT_FORMAT = DT_CALCRECT | DT_NOPREFIX | DT_EXPANDTABS;
        if width.is_some() {
            format |= DT_WORDBREAK | DT_EDITCONTROL;
        }
        // SAFETY: DT_CALCRECT only writes the size into `rect`. The string is
        // terminated and both fonts outlive the ruler.
        unsafe {
            SelectObject(self.dc, if bold { self.bold } else { self.font });
            DrawTextW(self.dc, text.as_ptr(), -1, &raw mut rect, format);
        }
        [rect.right, rect.bottom]
    }
}

impl Drop for Ruler {
    fn drop(&mut self) {
        // SAFETY: Returns the DC that `new` took, in its first state.
        unsafe {
            SelectObject(self.dc, self.before);
            ReleaseDC(self.window, self.dc);
        }
    }
}
