//! The password dialog (#49): a modal dialog from an in-memory template
//! with password edit controls, run by `DialogBoxIndirectParamW`. CredUI
//! is not used: its prompts carry a user-name field. The crate README
//! records the audit.
//!
//! The dialog procedure reaches the session through the dialog's
//! `GWLP_USERDATA`, set from the `lParam` of `WM_INITDIALOG`. The session
//! lives on the frame of [`ask_password`], which `DialogBoxIndirectParamW`
//! does not leave until the dialog and its controls are destroyed.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering, compiler_fence};

use windows_sys::Win32::Foundation::{COLORREF, GetLastError, HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_3DFACE, CreateFontIndirectW, DT_CALCRECT, DT_EDITCONTROL, DT_EXPANDTABS, DT_NOPREFIX,
    DT_SINGLELINE, DT_WORDBREAK, DeleteObject, DrawTextW, GetDC, GetMonitorInfoW, GetObjectW,
    GetSysColor, GetSysColorBrush, HDC, HFONT, InvalidateRect, LOGFONTW, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromWindow, ReleaseDC, SelectObject, SetBkColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, CloseThemeData, EM_EMPTYUNDOBUFFER, EM_GETPASSWORDCHAR, EM_SETPASSWORDCHAR,
    GetThemeColor, GetThemeFont, OpenThemeData, TEXT_BODYTEXT, TEXT_MAININSTRUCTION, TMT_FONT,
    TMT_TEXTCOLOR,
};
use windows_sys::Win32::UI::HiDpi::SystemParametersInfoForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BN_CLICKED, DLGTEMPLATE, DialogBoxIndirectParamW, EN_CHANGE,
    EndDialog, GWLP_USERDATA, GetClientRect, GetDlgItem, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, KillTimer, MapDialogRect, NONCLIENTMETRICSW,
    PostMessageW, SPI_GETHIGHCONTRAST, SPI_GETNONCLIENTMETRICS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetTimer, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, SystemParametersInfoW, WM_APP, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_DPICHANGED, WM_GETFONT, WM_INITDIALOG, WM_SETFONT, WM_TIMER,
};

use crate::password_dialog::{
    self as layout, CONFIRM, CONFIRM_LABEL, DETAIL, FIELD, FIELD_LABEL, Font, Frame, HEADING,
    Heights, IDCANCEL, IDOK, MATCH, REMEMBER, REVEAL, SUGGEST, Spacing, Texts, utf16,
};
use crate::{OwnerWindow, PasswordPrompt, PasswordReply};

// The template's styles, written without windows-sys so that it is tested
// on every platform, are the Win32 values.
const _: () = {
    assert!(layout::WS_POPUP == wm::WS_POPUP);
    assert!(layout::WS_CHILD == wm::WS_CHILD);
    assert!(layout::WS_VISIBLE == wm::WS_VISIBLE);
    assert!(layout::WS_CAPTION == wm::WS_CAPTION);
    assert!(layout::WS_SYSMENU == wm::WS_SYSMENU);
    assert!(layout::WS_GROUP == wm::WS_GROUP);
    assert!(layout::WS_TABSTOP == wm::WS_TABSTOP);
    assert!(layout::WS_EX_CLIENTEDGE == wm::WS_EX_CLIENTEDGE);
    assert!(layout::DS_SETFONT == wm::DS_SETFONT as u32);
    assert!(layout::DS_MODALFRAME == wm::DS_MODALFRAME as u32);
    assert!(layout::ES_LEFT == wm::ES_LEFT as u32);
    assert!(layout::ES_PASSWORD == wm::ES_PASSWORD as u32);
    assert!(layout::ES_AUTOHSCROLL == wm::ES_AUTOHSCROLL as u32);
    assert!(layout::BS_PUSHBUTTON == wm::BS_PUSHBUTTON as u32);
    assert!(layout::BS_DEFPUSHBUTTON == wm::BS_DEFPUSHBUTTON as u32);
    assert!(layout::BS_AUTOCHECKBOX == wm::BS_AUTOCHECKBOX as u32);
    assert!(layout::IDOK as i32 == wm::IDOK);
    assert!(layout::IDCANCEL as i32 == wm::IDCANCEL);
};
// The static styles are in SystemServices, a feature this crate does not
// otherwise need; their values are fixed by WinUser.h.
const _: () = {
    assert!(layout::SS_LEFT == 0x00);
    assert!(layout::SS_NOPREFIX == 0x80);
    assert!(layout::SS_EDITCONTROL == 0x2000);
};

/// The timer that polls the dismissal flag.
const DISMISSAL_TIMER: usize = 1;
const DISMISSAL_POLL_MS: u32 = 100;
/// Posted after a DPI change, once the dialog manager has scaled the
/// dialog, to measure the text again.
const RELAYOUT: u32 = WM_APP + 1;

/// Text formats matching how each kind of static draws.
const PARAGRAPH: u32 = DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX | DT_EXPANDTABS;
const LABEL: u32 = DT_WORDBREAK | DT_EXPANDTABS;
const BUTTON_TEXT: u32 = DT_SINGLELINE;

/// What the user typed, overwritten when dropped.
struct Typed {
    password: String,
    confirmation: Option<String>,
    remember: bool,
}

impl Drop for Typed {
    fn drop(&mut self) {
        wipe_string(&mut self.password);
        if let Some(confirmation) = &mut self.confirmation {
            wipe_string(confirmation);
        }
    }
}

/// The main instruction's look in the current theme.
#[derive(Clone, Copy, Default)]
struct HeadingTheme {
    color: Option<COLORREF>,
    main: Option<LOGFONTW>,
    body: Option<LOGFONTW>,
}

/// Makes a suggested passphrase and hands its text to the function given.
type Suggester<'a> = dyn Fn(&dyn Fn(&str)) -> bool + 'a;

/// A new-password dialog's Show password, Suggest and match line.
struct Aids<'a> {
    suggest: Vec<u16>,
    matching: Vec<u16>,
    differing: Vec<u16>,
    make_suggestion: &'a Suggester<'a>,
    /// The character the edits mask with, restored when the text is
    /// hidden again.
    mask: Cell<usize>,
}

struct Session<'a> {
    owner: HWND,
    close_requested: Option<Arc<AtomicBool>>,
    /// NUL-terminated copies of the control texts, for measuring.
    heading: Vec<u16>,
    detail: Vec<u16>,
    field: Vec<u16>,
    confirm: Option<Vec<u16>>,
    accept: Vec<u16>,
    cancel: Vec<u16>,
    aids: Option<Aids<'a>>,
    /// The remember check box starts checked.
    remember: Option<bool>,
    theme: Cell<HeadingTheme>,
    /// The heading's font, created for the dialog's DPI and deleted after
    /// the dialog is gone.
    heading_font: Cell<HFONT>,
    ended: Cell<bool>,
    typed: RefCell<Option<Typed>>,
}

pub(crate) fn ask_password(
    owner: Option<OwnerWindow>,
    prompt: &PasswordPrompt<'_>,
) -> PasswordReply {
    let closing = || {
        prompt
            .close_requested
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    };
    let texts = Texts::new(prompt);
    let (face, points) = message_font();
    let template = layout::template(
        prompt.title,
        &texts,
        &Font {
            face: &face,
            points,
        },
    );
    let owner = owner.map_or(std::ptr::null_mut(), |hwnd| hwnd as HWND);
    let session =
        Session {
            owner,
            close_requested: prompt.close_requested.clone(),
            heading: utf16(&texts.heading),
            detail: utf16(&texts.detail),
            field: utf16(&texts.field),
            confirm: texts.confirm.as_deref().map(utf16),
            accept: utf16(&texts.accept),
            cancel: utf16(&texts.cancel),
            aids: prompt.new_password.as_ref().zip(texts.aids.as_ref()).map(
                |(aids, (_, suggest))| Aids {
                    suggest: utf16(suggest),
                    matching: utf16(aids.matching),
                    differing: utf16(aids.differing),
                    make_suggestion: &*aids.make_suggestion,
                    mask: Cell::new(0),
                },
            ),
            remember: prompt.remember.map(|(_, checked)| checked),
            theme: Cell::default(),
            heading_font: Cell::new(std::ptr::null_mut()),
            ended: Cell::new(false),
            typed: RefCell::new(None),
        };
    // SAFETY: A null name asks for the executable's own module handle,
    // which needs no release.
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    // SAFETY: `template` is a complete DLGTEMPLATE with its items, 4-byte
    // aligned as a Vec<u32>, and `session` outlives the call: the dialog
    // and every message to it end before DialogBoxIndirectParamW returns.
    // The owner is a window handle value Windows validates.
    let result = unsafe {
        DialogBoxIndirectParamW(
            instance,
            template.as_ptr().cast::<DLGTEMPLATE>(),
            owner,
            Some(dialog_procedure),
            std::ptr::from_ref(&session) as LPARAM,
        )
    };
    // SAFETY: Reads this thread's last error, before another call sets it.
    let error = unsafe { GetLastError() };
    let font = session.heading_font.replace(std::ptr::null_mut());
    if !font.is_null() {
        // SAFETY: The font was created by this module and its static was
        // destroyed with the dialog, so nothing selects it any longer.
        unsafe { DeleteObject(font) };
    }
    let typed = session.typed.take();
    if closing() {
        return PasswordReply::Cancel;
    }
    match result {
        -1 => {
            PasswordReply::Unavailable(format!("DialogBoxIndirectParamW failed with error {error}"))
        }
        0 => PasswordReply::Unavailable("the password dialog's owner window is not valid".into()),
        result if result == IDOK as isize => match typed {
            Some(mut typed) => PasswordReply::Typed {
                password: std::mem::take(&mut typed.password),
                confirmation: typed.confirmation.take(),
                remember: typed.remember,
            },
            None => PasswordReply::Cancel,
        },
        _ => PasswordReply::Cancel,
    }
}

/// The system message font, the one task dialogs use, and its size in
/// points. Segoe UI 9 pt when Windows does not report it.
fn message_font() -> (String, u16) {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    // SAFETY: `metrics` is a live NONCLIENTMETRICSW whose cbSize is its
    // size, as the call requires. At 96 DPI the height is unscaled.
    let read = unsafe {
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS,
            metrics.cbSize,
            (&raw mut metrics).cast(),
            0,
            96,
        )
    } != 0;
    let font = metrics.lfMessageFont;
    let length = font.lfFaceName.iter().position(|unit| *unit == 0);
    let face = length.and_then(|length| String::from_utf16(&font.lfFaceName[..length]).ok());
    match (read, face, layout::points_at_96_dpi(font.lfHeight)) {
        (true, Some(face), Some(points)) if !face.is_empty() => (face, points),
        _ => ("Segoe UI".into(), 9),
    }
}

/// High Contrast replaces theme colors with the user's.
fn high_contrast() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: `contrast` is a live HIGHCONTRASTW whose cbSize is its size;
    // the call only fills it.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&raw mut contrast).cast(),
            0,
        )
    } != 0;
    read && contrast.dwFlags & HCF_HIGHCONTRASTON != 0
}

unsafe extern "system" fn dialog_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    if message == WM_INITDIALOG {
        // SAFETY: `window` is this dialog, on this thread. `lparam` is the
        // session pointer ask_password passed, valid until the dialog ends.
        unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, lparam) };
    }
    // SAFETY: Reads this dialog's own user data on its thread.
    let session = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const Session<'_>;
    if session.is_null() {
        // Messages before WM_INITDIALOG, such as WM_SETFONT.
        return 0;
    }
    // SAFETY: The value was stored from `&Session` above, which lives on
    // ask_password's frame until DialogBoxIndirectParamW returns, after
    // the last message. It is only read through shared references.
    let session = unsafe { &*session };
    session.handle(window, message, wparam, lparam)
}

impl Session<'_> {
    fn handle(&self, window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
        match message {
            WM_INITDIALOG => {
                self.start(window);
                // TRUE: the dialog manager focuses the first tab stop, the
                // password field.
                1
            }
            WM_COMMAND => match ((wparam & 0xFFFF) as u16, ((wparam >> 16) & 0xFFFF) as u32) {
                // Enter with the fields still differing does nothing, as
                // the disabled OK button does.
                // SAFETY: Asks whether this dialog's OK button is enabled.
                (IDOK, _) if unsafe { IsWindowEnabled(item(window, IDOK)) } == 0 => 1,
                (IDOK, _) => {
                    self.finish(window, true);
                    1
                }
                (IDCANCEL, _) => {
                    self.finish(window, false);
                    1
                }
                (FIELD | CONFIRM, EN_CHANGE) if self.aids.is_some() && !self.ended.get() => {
                    self.update_match(window);
                    1
                }
                (REVEAL, BN_CLICKED) => {
                    self.reveal(window, checked(item(window, REVEAL)));
                    1
                }
                (SUGGEST, BN_CLICKED) => {
                    self.suggest(window);
                    1
                }
                _ => 0,
            },
            WM_TIMER if wparam == DISMISSAL_TIMER => {
                if self.closing() {
                    self.finish(window, false);
                }
                1
            }
            WM_CTLCOLORSTATIC => self.heading_colors(window, wparam, lparam),
            WM_DPICHANGED => {
                // SAFETY: Posts a private message to this dialog.
                unsafe { PostMessageW(window, RELAYOUT, 0, 0) };
                // FALSE: the dialog manager scales the dialog first.
                0
            }
            RELAYOUT => {
                if !self.ended.get() {
                    self.relayout(window);
                }
                1
            }
            WM_DESTROY => {
                // Destroyed without OK or Cancel, as when the owner closes:
                // the children still exist, so clear the fields.
                if !self.ended.replace(true) {
                    scrub(item(window, FIELD));
                    if self.confirm.is_some() {
                        scrub(item(window, CONFIRM));
                    }
                }
                0
            }
            _ => 0,
        }
    }

    fn closing(&self) -> bool {
        self.close_requested
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
    }

    fn start(&self, window: HWND) {
        if self.close_requested.is_some() {
            // SAFETY: A thread timer on this dialog, killed when it ends;
            // without a callback it arrives as WM_TIMER.
            unsafe { SetTimer(window, DISMISSAL_TIMER, DISMISSAL_POLL_MS, None) };
        }
        self.theme.set(heading_theme(window));
        if self.remember == Some(true) {
            // SAFETY: Checks this dialog's check box; no pointer passes.
            unsafe {
                SendMessageW(
                    item(window, REMEMBER),
                    BM_SETCHECK,
                    BST_CHECKED as WPARAM,
                    0,
                )
            };
        }
        if let Some(aids) = &self.aids {
            // SAFETY: Asks the dialog's edit for its mask; no pointer passes.
            aids.mask.set(
                unsafe { SendMessageW(item(window, FIELD), EM_GETPASSWORDCHAR, 0, 0) } as usize,
            );
            self.update_match(window);
        }
        super::form::dark_dialog::dress(window);
        self.relayout(window);
        self.center(window);
    }

    /// Say whether the two fields match, and enable OK only when they do.
    fn update_match(&self, window: HWND) {
        let Some(aids) = &self.aids else {
            return;
        };
        let mut password = text_units(item(window, FIELD));
        let mut confirmation = text_units(item(window, CONFIRM));
        let empty = password.len() <= 1 && confirmation.len() <= 1;
        let same = password == confirmation;
        wipe(&mut password);
        wipe(&mut confirmation);
        let line: &[u16] = if empty {
            &[0]
        } else if same {
            &aids.matching
        } else {
            &aids.differing
        };
        // SAFETY: `line` is NUL-terminated and outlives the calls; both
        // controls are this dialog's.
        unsafe {
            SetWindowTextW(item(window, MATCH), line.as_ptr());
            EnableWindow(item(window, IDOK), i32::from(same && !empty));
        }
    }

    /// Show the fields' text, or mask it again.
    fn reveal(&self, window: HWND, shown: bool) {
        let Some(aids) = &self.aids else {
            return;
        };
        let mask = if shown { 0 } else { aids.mask.get() };
        for id in [FIELD, CONFIRM] {
            let edit = item(window, id);
            // SAFETY: Changes the mask of this dialog's edit and repaints
            // it; no pointer passes but the null rectangle for all of it.
            unsafe {
                SendMessageW(edit, EM_SETPASSWORDCHAR, mask, 0);
                InvalidateRect(edit, std::ptr::null(), 1);
            }
        }
    }

    /// Fill both fields with a suggested passphrase and show it, as it is
    /// meant to be read and written down.
    fn suggest(&self, window: HWND) {
        let Some(aids) = &self.aids else {
            return;
        };
        let filled = (aids.make_suggestion)(&|text| {
            let mut units = utf16(text);
            for id in [FIELD, CONFIRM] {
                // SAFETY: `units` is NUL-terminated and outlives the call.
                unsafe { SetWindowTextW(item(window, id), units.as_ptr()) };
            }
            wipe(&mut units);
        });
        if !filled {
            return;
        }
        let reveal = item(window, REVEAL);
        if !checked(reveal) {
            // SAFETY: Checks this dialog's check box; no pointer passes.
            unsafe { SendMessageW(reveal, BM_SETCHECK, BST_CHECKED as WPARAM, 0) };
            self.reveal(window, true);
        }
        self.update_match(window);
    }

    /// Read what was typed on OK, clear the fields, and close.
    fn finish(&self, window: HWND, accepted: bool) {
        if self.ended.replace(true) {
            return;
        }
        if self.close_requested.is_some() {
            // SAFETY: The timer start set on this dialog.
            unsafe { KillTimer(window, DISMISSAL_TIMER) };
        }
        let field = item(window, FIELD);
        let confirm = self.confirm.as_ref().map(|_| item(window, CONFIRM));
        if accepted {
            *self.typed.borrow_mut() = Some(Typed {
                password: take_text(field),
                confirmation: confirm.map(take_text),
                remember: self.remember.is_some() && checked(item(window, REMEMBER)),
            });
        }
        scrub(field);
        if let Some(confirm) = confirm {
            scrub(confirm);
        }
        let result = if accepted { IDOK } else { IDCANCEL };
        // SAFETY: Ends this modal dialog from its own procedure.
        unsafe { EndDialog(window, result as isize) };
    }

    /// Give the heading the main instruction's font: the dialog font,
    /// which the dialog manager made for the dialog's DPI, scaled as the
    /// theme scales the main instruction. Returns the font to measure it in.
    fn update_heading_font(&self, heading: HWND, dialog_font: HFONT) -> HFONT {
        if dialog_font.is_null() {
            return dialog_font;
        }
        let mut font = LOGFONTW::default();
        let size = std::mem::size_of::<LOGFONTW>() as i32;
        // SAFETY: `dialog_font` is the dialog's live font; `font` is a
        // LOGFONTW of `size` bytes for the call to fill.
        if unsafe { GetObjectW(dialog_font, size, (&raw mut font).cast()) } == 0 {
            return dialog_font;
        }
        let theme = self.theme.get();
        font.lfHeight = layout::heading_height(
            font.lfHeight,
            theme.main.map(|main| main.lfHeight),
            theme.body.map(|body| body.lfHeight),
        );
        if let Some(main) = theme.main {
            font.lfFaceName = main.lfFaceName;
            font.lfWeight = main.lfWeight;
        }
        // SAFETY: `font` is a complete LOGFONTW.
        let created = unsafe { CreateFontIndirectW(&font) };
        if created.is_null() {
            return dialog_font;
        }
        // SAFETY: `heading` is this dialog's static. The font outlives its
        // use: it is replaced here or deleted after the dialog is gone.
        unsafe { SendMessageW(heading, WM_SETFONT, created as WPARAM, 0) };
        let previous = self.heading_font.replace(created);
        if !previous.is_null() {
            // SAFETY: The static no longer uses the previous heading font.
            unsafe { DeleteObject(previous) };
        }
        created
    }

    /// Measure the text in the dialog's current font and place the
    /// controls, then fit the dialog's height to them.
    fn relayout(&self, window: HWND) {
        let mut base = RECT {
            left: 0,
            top: 0,
            right: 4,
            bottom: 8,
        };
        // SAFETY: `window` is this dialog; `base` is a live RECT.
        if unsafe { MapDialogRect(window, &mut base) } == 0 || base.right <= 0 || base.bottom <= 0 {
            return;
        }
        let spacing = Spacing::DIALOG_UNITS.in_pixels(base.right, base.bottom);
        let mut client = RECT::default();
        // SAFETY: `window` is this dialog; `client` is a live RECT.
        if unsafe { GetClientRect(window, &mut client) } == 0 {
            return;
        }
        let width = client.right - client.left;
        let text_width = (width - 2 * spacing.margin_x).max(1);
        // SAFETY: Asks this dialog for its font handle; no pointer passes.
        let dialog_font = unsafe { SendMessageW(window, WM_GETFONT, 0, 0) } as HFONT;
        let heading_font = self.update_heading_font(item(window, HEADING), dialog_font);
        let height = |id: u16, font: HFONT, text: &[u16], format: u32, fallback: i32| {
            text_extent(item(window, id), font, text, text_width, format)
                .map_or(fallback, |(_, height)| height)
        };
        let heights = Heights {
            heading: height(
                HEADING,
                heading_font,
                &self.heading,
                PARAGRAPH,
                spacing.line * 4 / 3,
            ),
            detail: if self.detail.len() > 1 {
                height(DETAIL, dialog_font, &self.detail, PARAGRAPH, spacing.line)
            } else {
                0
            },
            field: height(FIELD_LABEL, dialog_font, &self.field, LABEL, spacing.line),
            confirm: self
                .confirm
                .as_ref()
                .map(|text| height(CONFIRM_LABEL, dialog_font, text, LABEL, spacing.line)),
            suggest: None,
            remember: self.remember.is_some(),
        };
        let button = |id: u16, text: &[u16]| {
            text_extent(item(window, id), dialog_font, text, width, BUTTON_TEXT)
                .map_or(0, |(width, _)| width + 2 * spacing.button_padding)
        };
        let heights = Heights {
            suggest: self
                .aids
                .as_ref()
                .map(|aids| button(SUGGEST, &aids.suggest)),
            ..heights
        };
        let placed = layout::layout(
            width,
            &spacing,
            &heights,
            (button(IDOK, &self.accept), button(IDCANCEL, &self.cancel)),
        );
        place(item(window, HEADING), placed.heading);
        if let Some(detail) = placed.detail {
            place(item(window, DETAIL), detail);
        }
        place(item(window, FIELD_LABEL), placed.field_label);
        place(item(window, FIELD), placed.field);
        if let Some((label, edit)) = placed.confirm {
            place(item(window, CONFIRM_LABEL), label);
            place(item(window, CONFIRM), edit);
        }
        if let Some((line, reveal, suggest)) = placed.aids {
            place(item(window, MATCH), line);
            place(item(window, REVEAL), reveal);
            place(item(window, SUGGEST), suggest);
        }
        if let Some(remember) = placed.remember {
            place(item(window, REMEMBER), remember);
        }
        place(item(window, IDOK), placed.accept);
        place(item(window, IDCANCEL), placed.cancel);

        let mut outer = RECT::default();
        // SAFETY: `window` is this dialog; `outer` is a live RECT.
        if unsafe { GetWindowRect(window, &mut outer) } == 0 {
            return;
        }
        let chrome = (outer.bottom - outer.top) - (client.bottom - client.top);
        // SAFETY: Resizes this dialog on its own thread.
        unsafe {
            SetWindowPos(
                window,
                std::ptr::null_mut(),
                0,
                0,
                outer.right - outer.left,
                chrome + placed.height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }

    /// Center the dialog on its owner, as task dialogs open, inside the
    /// owner's monitor work area.
    fn center(&self, window: HWND) {
        let mut dialog = RECT::default();
        // SAFETY: `window` is this dialog; `dialog` is a live RECT.
        if unsafe { GetWindowRect(window, &mut dialog) } == 0 {
            return;
        }
        let mut owner = RECT::default();
        // SAFETY: GetWindowRect accepts any window handle value and fails
        // for one that is not a window; `owner` is a live RECT.
        let owner = (!self.owner.is_null()
            && unsafe { GetWindowRect(self.owner, &mut owner) } != 0)
            .then_some(owner);
        let anchor = if owner.is_some() { self.owner } else { window };
        // SAFETY: MonitorFromWindow takes a window handle value and falls
        // back to the nearest monitor.
        let monitor = unsafe { MonitorFromWindow(anchor, MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `monitor` came from MonitorFromWindow; `info` is a live
        // MONITORINFO whose cbSize is its size.
        if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
            return;
        }
        let (x, y) = layout::centered(frame(dialog), owner.map(frame), frame(info.rcWork));
        // SAFETY: Moves this dialog on its own thread.
        unsafe {
            SetWindowPos(
                window,
                std::ptr::null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }

    /// Draw the heading in the main instruction's theme color.
    fn heading_colors(&self, window: HWND, wparam: WPARAM, lparam: LPARAM) -> isize {
        let Some(color) = self.theme.get().color else {
            return 0;
        };
        if lparam as HWND != item(window, HEADING) {
            return 0;
        }
        let dc = wparam as HDC;
        // SAFETY: WM_CTLCOLORSTATIC passes the static's device context for
        // this paint. The system color brush is shared and never deleted.
        unsafe {
            SetTextColor(dc, color);
            SetBkColor(dc, GetSysColor(COLOR_3DFACE));
            GetSysColorBrush(COLOR_3DFACE) as isize
        }
    }
}

/// The color and fonts of the theme's main instruction and body text, as
/// task dialogs draw them. No color under High Contrast.
fn heading_theme(window: HWND) -> HeadingTheme {
    let class = utf16("TEXTSTYLE");
    // SAFETY: `window` is the dialog; `class` is a NUL-terminated buffer
    // that outlives the call.
    let theme = unsafe { OpenThemeData(window, class.as_ptr()) };
    if theme == 0 {
        return HeadingTheme::default();
    }
    let color = if high_contrast() {
        None
    } else {
        let mut color: COLORREF = 0;
        // SAFETY: `theme` is open; `color` is a live COLORREF to fill.
        let read = unsafe {
            GetThemeColor(
                theme,
                TEXT_MAININSTRUCTION,
                0,
                TMT_TEXTCOLOR as i32,
                &mut color,
            )
        };
        (read == 0).then_some(color)
    };
    let font = |part: i32| {
        let mut font = LOGFONTW::default();
        // SAFETY: `theme` is open; `font` is a live LOGFONTW to fill. A
        // null DC is allowed; both parts are read at the same scale.
        let read = unsafe {
            GetThemeFont(
                theme,
                std::ptr::null_mut(),
                part,
                0,
                TMT_FONT as i32,
                &mut font,
            )
        };
        (read == 0).then_some(font)
    };
    let main = font(TEXT_MAININSTRUCTION);
    let body = font(TEXT_BODYTEXT);
    // SAFETY: Closes the handle OpenThemeData returned, once.
    unsafe { CloseThemeData(theme) };
    HeadingTheme { color, main, body }
}

/// Whether a check box is checked.
fn checked(button: HWND) -> bool {
    // SAFETY: Asks one of this dialog's buttons for its state; a null
    // handle answers zero.
    unsafe { SendMessageW(button, BM_GETCHECK, 0, 0) == BST_CHECKED as isize }
}

/// An edit's text as NUL-terminated UTF-16, for comparing; wipe it after.
fn text_units(edit: HWND) -> Vec<u16> {
    // SAFETY: `edit` is the dialog's edit control, read on its thread.
    let length = usize::try_from(unsafe { GetWindowTextLengthW(edit) }).unwrap_or(0);
    let mut units = vec![0_u16; length + 1];
    let capacity = i32::try_from(units.len()).unwrap_or(i32::MAX);
    // SAFETY: `units` holds `capacity` writable u16s, and GetWindowTextW
    // writes at most that many, the NUL included.
    let copied = unsafe { GetWindowTextW(edit, units.as_mut_ptr(), capacity) };
    units.truncate(usize::try_from(copied).unwrap_or(0).min(length) + 1);
    if let Some(last) = units.last_mut() {
        *last = 0;
    }
    units
}

fn item(window: HWND, id: u16) -> HWND {
    // SAFETY: Looks up a child of this dialog by ID; a missing one is null,
    // which the calls taking it reject.
    unsafe { GetDlgItem(window, i32::from(id)) }
}

fn place(control: HWND, frame: Frame) {
    // SAFETY: Moves a child of the dialog, on the dialog's thread.
    unsafe {
        SetWindowPos(
            control,
            std::ptr::null_mut(),
            frame.x,
            frame.y,
            frame.width,
            frame.height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
}

fn frame(rect: RECT) -> Frame {
    Frame {
        x: rect.left,
        y: rect.top,
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
    }
}

/// The width and height `text` takes in `font`, wrapped at `width` unless
/// the format is a single line.
fn text_extent(
    control: HWND,
    font: HFONT,
    text: &[u16],
    width: i32,
    format: u32,
) -> Option<(i32, i32)> {
    if control.is_null() || text.last() != Some(&0) {
        return None;
    }
    // SAFETY: `control` is a live child of the dialog; its DC is released
    // below.
    let dc = unsafe { GetDC(control) };
    if dc.is_null() {
        return None;
    }
    // SAFETY: `dc` is the DC just taken and `font` a live font handle; the
    // previous object is selected back before the DC is released.
    let previous = (!font.is_null()).then(|| unsafe { SelectObject(dc, font) });
    let mut bounds = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: 0,
    };
    // SAFETY: `text` is NUL-terminated (checked above), so a count of -1
    // stops at the NUL; `bounds` is a live RECT that DT_CALCRECT fills.
    let height = unsafe { DrawTextW(dc, text.as_ptr(), -1, &mut bounds, format | DT_CALCRECT) };
    // SAFETY: Restores the DC's font and releases the DC GetDC returned.
    unsafe {
        if let Some(previous) = previous {
            SelectObject(dc, previous);
        }
        ReleaseDC(control, dc);
    }
    (height > 0).then_some((bounds.right - bounds.left, bounds.bottom - bounds.top))
}

/// The text of a password edit, copied without a reallocation that would
/// leave a copy behind; the UTF-16 buffer is overwritten.
pub(super) fn take_text(edit: HWND) -> String {
    // SAFETY: `edit` is the dialog's edit control, read on its thread.
    let length = unsafe { GetWindowTextLengthW(edit) };
    let Ok(length) = usize::try_from(length) else {
        return String::new();
    };
    let mut units = vec![0_u16; length + 1];
    let capacity = i32::try_from(units.len()).unwrap_or(i32::MAX);
    // SAFETY: `units` holds `capacity` writable u16s, and GetWindowTextW
    // writes at most that many, the NUL included.
    let copied = unsafe { GetWindowTextW(edit, units.as_mut_ptr(), capacity) };
    let copied = usize::try_from(copied).unwrap_or(0).min(length);
    // A UTF-16 unit becomes at most three UTF-8 bytes, so the string never
    // grows into a new allocation.
    let mut text = String::with_capacity(copied * 3);
    text.extend(
        char::decode_utf16(units[..copied].iter().copied())
            .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER)),
    );
    wipe(&mut units);
    text
}

/// Overwrite an edit's text with spaces of the same length, then empty it
/// and its undo buffer. The control's memory belongs to Windows, so this
/// is the most the dialog can do.
pub(super) fn scrub(edit: HWND) {
    // SAFETY: `edit` is the dialog's edit control, on its thread.
    let length = unsafe { GetWindowTextLengthW(edit) };
    if let Ok(length @ 1..) = usize::try_from(length) {
        let spaces: Vec<u16> = std::iter::repeat_n(u16::from(b' '), length)
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `spaces` is NUL-terminated and outlives the call.
        unsafe { SetWindowTextW(edit, spaces.as_ptr()) };
    }
    let empty = [0_u16];
    // SAFETY: `empty` is NUL-terminated and outlives the call; the undo
    // message takes no pointer.
    unsafe {
        SetWindowTextW(edit, empty.as_ptr());
        SendMessageW(edit, EM_EMPTYUNDOBUFFER, 0, 0);
    }
}

/// Zero `units` with writes the optimizer keeps.
pub(super) fn wipe(units: &mut [u16]) {
    for unit in units.iter_mut() {
        // SAFETY: `unit` is an exclusive reference to an initialized u16.
        unsafe { std::ptr::write_volatile(unit, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

/// Zero a string's bytes with writes the optimizer keeps, then empty it.
fn wipe_string(text: &mut String) {
    // SAFETY: Only zero bytes are written, and NUL bytes are valid UTF-8,
    // so the string stays valid.
    let bytes = unsafe { text.as_mut_vec() };
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is an exclusive reference to an initialized u8.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
    text.clear();
}
