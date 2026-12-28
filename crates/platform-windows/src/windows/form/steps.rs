//! What only an assistant has around its pages: the list of steps with what
//! was chosen in each, the question over the page, and the buttons that go
//! back, on, and do the work.

use std::ptr::null;

use arcforge_form::{Form, FormEvent, Page};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DrawFocusRect, DrawTextW, FillRect,
    GetSysColor, HBRUSH, HGDIOBJ, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{
    CDDS_ITEMPREPAINT, CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_NOTIFYITEMDRAW, CDRF_SKIPDEFAULT,
    CloseThemeData, DrawThemeBackground, LISS_HOT, LISS_HOTSELECTED, LISS_SELECTED,
    LISS_SELECTEDNOTFOCUS, LVIR_BOUNDS, LVM_GETHOTITEM, LVM_GETITEMRECT, LVNI_SELECTED,
    LVP_LISTITEM, NMLVCUSTOMDRAW, OpenThemeData,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{UISF_HIDEFOCUS, WM_GETFONT, WM_QUERYUISTATE};

use super::controls::{Control, wide};
use super::dark;
use super::rows::{Kind, RowControls, button_texts, enable};
use super::session::{ACCEPT, NEXT, Session};
use crate::system_contrast_colors;

/// The files in a drop, by their paths.
///
/// # Safety
///
/// `drop` must be that of a `WM_DROPFILES` message that nobody finished.
pub(super) unsafe fn dropped_files(drop: HDROP) -> Vec<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    // SAFETY: The caller vouches for the handle. Each buffer has the length
    // that the first call reports, and the terminator.
    unsafe {
        let count = DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0);
        let files = (0..count)
            .map(|at| {
                let length = DragQueryFileW(drop, at, std::ptr::null_mut(), 0);
                let mut name = vec![0_u16; length as usize + 1];
                let written = DragQueryFileW(drop, at, name.as_mut_ptr(), length + 1);
                name.truncate(written as usize);
                std::ffi::OsString::from_wide(&name).into()
            })
            .collect();
        DragFinish(drop);
        files
    }
}

impl Session<'_> {
    /// Let Explorer drop files on an assistant.
    pub(super) fn accept_files(&self) {
        if self.form().assistant.is_some() {
            // SAFETY: Changes a style of this thread's own window.
            unsafe { DragAcceptFiles(self.dialog(), 1) };
        }
    }

    /// The question and the buttons of an assistant. True when their places
    /// may change.
    pub(super) fn refresh_steps(&self, form: &Form, page: usize) -> bool {
        let steps = &self.steps;
        let is_on = form.assistant.is_some();
        let full = is_on && form.brief().is_none();
        let controls = [
            (steps.question.get(), full),
            (steps.status.get(), is_on),
            (steps.back.get(), is_on),
            (steps.next.get(), full),
        ];
        let mut moves = false;
        for (control, show) in controls {
            moves |= control.is_shown() != show;
            control.show(show);
        }
        let Some(assistant) = &form.assistant else {
            return moves;
        };
        let question = form.pages.get(page).map_or("", |page| &page.question);
        moves |= steps.question.get().set_text(question);
        if steps.status.get().set_text(&form.spoken_status()) {
            moves = true;
            use windows_sys::Win32::UI::Accessibility::NotifyWinEvent;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                CHILDID_SELF, EVENT_OBJECT_LIVEREGIONCHANGED, OBJID_CLIENT,
            };
            // SAFETY: The static status control belongs to this dialog.
            unsafe {
                NotifyWinEvent(
                    EVENT_OBJECT_LIVEREGIONCHANGED,
                    steps.status.get().0,
                    OBJID_CLIENT,
                    CHILDID_SELF as i32,
                )
            };
        }
        let detail = form.detail_button();
        let [back, forward, finish] = button_texts(assistant, detail.map(|(title, _)| title));
        moves |= steps.back.get().set_text(&back);
        moves |= steps.next.get().set_text(&forward);
        moves |= self.accept.get().set_text(&finish);
        moves |= self.close.get().set_text("Cancel");
        self.accept.get().show(true);
        let last = page + 1 >= form.pages.len();
        let open = !assistant.locked;
        if !open && !steps.waits.replace(true) {
            // Everything but Cancel goes off now. The keyboard must not end
            // there, because a second Return would cancel.
            // SAFETY: Both calls are about this thread's own windows.
            unsafe {
                steps.before.set(Control(GetFocus()));
                SetFocus(steps.status.get().0);
            }
        }
        // A button that is turned off gives its focus to another one, never
        // to Cancel.
        enable(self.accept.get(), assistant.can_finish, self.pages.get().0);
        enable(steps.next.get(), !last && open, self.accept.get());
        enable(
            steps.back.get(),
            (page > 0 || detail.is_some()) && open,
            self.accept.get(),
        );
        enable(self.pages.get().0, open, self.close.get());
        self.set_default(if last { ACCEPT } else { NEXT });
        moves
    }

    /// The work is over, and the window is still here: the keyboard goes back
    /// to where it was, once the page is on again.
    pub(super) fn return_focus(&self) {
        let steps = &self.steps;
        if self.form().assistant.as_ref().is_none_or(|it| it.locked) || !steps.waits.replace(false)
        {
            return;
        }
        let before = steps.before.replace(Control::NONE);
        // SAFETY: Reads this thread's focus.
        if Control(unsafe { GetFocus() }) != steps.status.get() {
            return;
        }
        self.focus(if before.exists() && before.is_enabled() {
            before
        } else {
            self.pages.get().0
        });
    }

    /// Open the page `step` pages from the one on screen, and put the
    /// keyboard in its first field.
    pub(super) fn step(&self, step: isize) {
        self.finish_focused();
        let page = *self.page.borrow().latest();
        if step < 0
            && let Some((_, steps)) = self.form().detail_button()
        {
            self.tell(FormEvent::Detail(steps));
            return;
        }
        let pages = self.form().pages.len();
        let Some(to) = page.checked_add_signed(step).filter(|to| *to < pages) else {
            return;
        };
        self.go_to(to);
        let rows = self.rows();
        let is_typed = |row: &&RowControls| matches!(row.kind, Kind::Text(_) | Kind::Password(_));
        let typed = rows.controls.iter().find(is_typed);
        let field = typed.and_then(RowControls::first_field);
        if let Some(field) = field {
            self.focus(field);
            field.select([0, u32::MAX]);
        }
    }

    /// Press the button that starts the work. False when the window is no
    /// assistant.
    pub(super) fn start(&self) -> bool {
        let form = self.form();
        let Some(assistant) = &form.assistant else {
            return false;
        };
        if assistant.can_finish {
            self.finish_focused();
            self.tell(FormEvent::Finish);
        }
        true
    }

    /// Return on an assistant: go on, or do the work on the last page.
    pub(super) fn press_default(&self) {
        let page = *self.page.borrow().latest();
        if page + 1 >= self.form().pages.len() {
            self.start();
        } else {
            self.step(1);
        }
    }

    /// Draw a row of the list of steps: its name, and under it what was
    /// chosen there. The system has no list with two lines in a row that
    /// keeps its colors in a dark window.
    pub(super) fn draw_step(&self, list: Control, draw: &NMLVCUSTOMDRAW) -> u32 {
        match draw.nmcd.dwDrawStage {
            CDDS_PREPAINT => return CDRF_NOTIFYITEMDRAW,
            CDDS_ITEMPREPAINT => {}
            _ => return CDRF_DODEFAULT,
        }
        let at = draw.nmcd.dwItemSpec;
        let form = self.form();
        let Some(page) = form.pages.get(at) else {
            return CDRF_DODEFAULT;
        };
        draw_row(list, at, page, draw);
        CDRF_SKIPDEFAULT
    }
}

fn draw_row(list: Control, at: usize, page: &Page, draw: &NMLVCUSTOMDRAW) {
    let dc = draw.nmcd.hdc;
    let mut area = RECT {
        left: LVIR_BOUNDS as i32,
        ..RECT::default()
    };
    list.send_struct(LVM_GETITEMRECT, at, &mut area);
    let selected = list.item_with(LVNI_SELECTED) == Some(at);
    let hot = usize::try_from(list.send(LVM_GETHOTITEM, 0, 0)).ok() == Some(at);
    let contrast = system_contrast_colors().is_some();
    // SAFETY: Reads system colors.
    let color = |index| unsafe { GetSysColor(index) };
    let (mut name, mut state, mut back) = if dark::is_on() {
        (dark::TEXT, dark::MUTED, dark::FIELD)
    } else {
        (
            color(COLOR_WINDOWTEXT),
            color(COLOR_GRAYTEXT),
            color(COLOR_WINDOW),
        )
    };
    // SAFETY: The class name is terminated. The handle is closed below.
    let theme = unsafe { OpenThemeData(list.0, wide("LISTVIEW").as_ptr()) };
    let plain = contrast || theme == 0;
    if plain && selected {
        name = color(COLOR_HIGHLIGHTTEXT);
        back = color(COLOR_HIGHLIGHT);
        state = name;
    } else if contrast {
        // A contrast theme keeps its gray for what is off.
        state = name;
    }
    let hidden = list.send(WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS != 0;
    // SAFETY: The DC belongs to this paint and gets its font back. The theme
    // handle is closed, the texts are terminated, and the rectangles are
    // local.
    unsafe {
        FillRect(dc, &raw const area, dark::paint(dc, name, back) as HBRUSH);
        if !plain && (selected || hot) {
            let look = match (selected, hot, list.has_focus()) {
                (true, true, _) => LISS_HOTSELECTED,
                (true, false, true) => LISS_SELECTED,
                (true, false, false) => LISS_SELECTEDNOTFOCUS,
                _ => LISS_HOT,
            };
            DrawThemeBackground(theme, dc, LVP_LISTITEM, look, &raw const area, null());
        }
        if theme != 0 {
            CloseThemeData(theme);
        }
        let font = SelectObject(dc, list.send(WM_GETFONT, 0, 0) as HGDIOBJ);
        SetBkMode(dc, TRANSPARENT as i32);
        let edge = (area.bottom - area.top) / 6;
        let middle = (area.top + area.bottom) / 2;
        let line = |top, bottom| RECT {
            left: area.left + edge,
            top,
            right: area.right - edge,
            bottom,
        };
        for (text, color, mut place) in [
            (&page.title, name, line(area.top + edge / 2, middle)),
            (&page.state, state, line(middle, area.bottom - edge / 2)),
        ] {
            SetTextColor(dc, color);
            DrawTextW(
                dc,
                wide(text).as_ptr(),
                -1,
                &raw mut place,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        if selected && list.has_focus() && !hidden {
            SetTextColor(dc, name);
            DrawFocusRect(dc, &raw const area);
        }
        SelectObject(dc, font);
    }
}
