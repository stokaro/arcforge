//! The dark appearance of a form window.
//!
//! Windows has dark styles for its Win32 controls and uses them in Explorer
//! and in the file dialogs, but documents no way to ask for them. This names
//! the theme classes that those windows use, as Windows Terminal, Notepad++
//! and others do. What a class does not color, the window colors through the
//! documented messages. A system without these classes keeps the light
//! controls: `set_menu_appearance` fails there, and nothing here turns dark.

use std::ptr::null;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_GRAYTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, DC_BRUSH, DRAW_TEXT_FORMAT, DT_CALCRECT,
    DT_EDITCONTROL, DT_END_ELLIPSIS, DT_HIDEPREFIX, DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK,
    DrawFocusRect, DrawTextW, FillRect, GetDC, GetStockObject, GetSysColor, GetTextMetricsW,
    HBRUSH, HDC, HGDIOBJ, ReleaseDC, SelectObject, SetBkColor, SetBkMode, SetDCBrushColor,
    SetTextColor, TEXTMETRICW, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{
    BP_CHECKBOX, CBS_CHECKEDNORMAL, CBS_UNCHECKEDNORMAL, CDDS_ITEMPREPAINT, CDDS_PREPAINT,
    CDIS_DISABLED, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED, CDRF_DODEFAULT, CDRF_NOTIFYITEMDRAW,
    CDRF_SKIPDEFAULT, COMBOBOXINFO, CloseThemeData, DrawThemeBackground, EM_GETCUEBANNER,
    EM_GETRECT, GetComboBoxInfo, GetThemePartSize, LVM_GETHEADER, LVM_GETTOOLTIPS, LVM_SETBKCOLOR,
    LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR, OpenThemeData,
    SetWindowTheme, TS_DRAW,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BS_TOP, GetClassNameW, GetWindowTextLengthW, HideCaret, SendMessageW, ShowCaret,
    UISF_HIDEACCEL, UISF_HIDEFOCUS, WM_GETFONT, WM_NCDESTROY, WM_NOTIFY, WM_PAINT, WM_QUERYUISTATE,
    WS_DISABLED, WS_VSCROLL,
};

use super::controls::{BUTTON, COMBO, Control, EDIT, LIST_VIEW, wide};
use crate::system_contrast_colors;

/// Gray levels near those of Explorer's dark windows.
pub(super) const BACK: u32 = 0x20_20_20;
pub(super) const FIELD: u32 = 0x2b_2b_2b;
pub(super) const TEXT: u32 = 0xff_ff_ff;
pub(super) const MUTED: u32 = 0xab_ab_ab;
pub(super) const OFF: u32 = 0x80_80_80;

/// Whether the dark controls are in use. ArcForge has one appearance for its
/// menus and windows.
static DARK: AtomicBool = AtomicBool::new(false);

pub(in crate::windows) fn set(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

/// A contrast theme has colors of its own.
pub(super) fn is_on() -> bool {
    DARK.load(Ordering::Relaxed) && system_contrast_colors().is_none()
}

pub(super) fn set_caption(dialog: HWND, dark: bool) {
    let dark = i32::from(dark);
    // SAFETY: The attribute is a BOOL, which the call copies. A system that
    // does not know it refuses, and the caption stays as it is.
    unsafe {
        DwmSetWindowAttribute(
            dialog,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const dark).cast(),
            size_of::<i32>() as u32,
        )
    };
}

fn set_theme(window: HWND, class: Option<&str>) {
    let class = class.map(wide);
    let class = class.as_ref().map_or(null(), |class| class.as_ptr());
    // SAFETY: The name is terminated and copied. A contrast theme and a
    // system without themes ignore it.
    unsafe { SetWindowTheme(window, class, null()) };
}

/// Give a scrolling window its scroll bars.
pub(super) fn dress_scroller(window: HWND, dark: bool) {
    set_theme(window, dark.then_some("DarkMode_Explorer"));
}

/// Give a control its theme and the colors that the theme leaves out.
pub(super) fn dress(control: Control, dark: bool) {
    let mut name = [0_u16; 32];
    // SAFETY: The buffer has the stated length.
    let length = unsafe { GetClassNameW(control.0, name.as_mut_ptr(), name.len() as i32) };
    let name = String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0)]);
    let is = |class: &str| name.eq_ignore_ascii_case(class);
    if is(LIST_VIEW) {
        dress_list(control, dark);
    } else if is(COMBO) {
        set_theme(control.0, dark.then_some("DarkMode_CFD"));
        let mut parts = COMBOBOXINFO {
            cbSize: size_of::<COMBOBOXINFO>() as u32,
            ..COMBOBOXINFO::default()
        };
        // SAFETY: The structure states its size.
        if unsafe { GetComboBoxInfo(control.0, &raw mut parts) } != 0 {
            dress_scroller(parts.hwndList, dark);
        }
    } else if is(EDIT) && control.style() & WS_VSCROLL == 0 {
        set_theme(control.0, dark.then_some("DarkMode_CFD"));
        set_proc(control, field_proc, dark);
    } else if is(EDIT) || is(BUTTON) {
        dress_scroller(control.0, dark);
    }
}

fn dress_list(list: Control, dark: bool) {
    let class = if dark {
        "DarkMode_Explorer"
    } else {
        "Explorer"
    };
    set_theme(list.0, Some(class));
    set_theme(
        list.send(LVM_GETTOOLTIPS, 0, 0) as HWND,
        dark.then_some("DarkMode_Explorer"),
    );
    set_theme(
        list.send(LVM_GETHEADER, 0, 0) as HWND,
        dark.then_some("DarkMode_ItemsView"),
    );
    let [text, back] = if dark {
        [TEXT, FIELD]
    } else {
        // SAFETY: Reads system colors.
        unsafe { [GetSysColor(COLOR_WINDOWTEXT), GetSysColor(COLOR_WINDOW)] }
    };
    list.send(LVM_SETTEXTCOLOR, 0, text as isize);
    list.send(LVM_SETTEXTBKCOLOR, 0, back as isize);
    list.send(LVM_SETBKCOLOR, 0, back as isize);
    set_proc(list, list_proc, dark);
}

type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT;

/// Put `procedure`, one of those below, before the control's own one, or
/// take it away again.
fn set_proc(control: Control, procedure: Proc, on: bool) {
    // SAFETY: Both procedures keep no state and go with their window.
    unsafe {
        if on {
            SetWindowSubclass(control.0, Some(procedure), 1, 0);
        } else {
            RemoveWindowSubclass(control.0, Some(procedure), 1);
        }
    }
}

/// The dark theme leaves the hint of an empty field too dark to read. This
/// writes the same hint over it.
unsafe extern "system" fn field_proc(
    field: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        // SAFETY: Takes this procedure off the window that goes away.
        unsafe { RemoveWindowSubclass(field, Some(field_proc), id) };
    }
    // SAFETY: Passes on the arguments of the window's own message.
    let answer = unsafe { DefSubclassProc(field, message, wparam, lparam) };
    if message == WM_PAINT {
        draw_hint(Control(field));
    }
    answer
}

fn draw_hint(field: Control) {
    let mut hint = [0_u16; 128];
    // SAFETY: The message writes a terminated string of at most the stated
    // length into the buffer.
    let has_hint = unsafe {
        GetWindowTextLengthW(field.0) == 0
            && SendMessageW(
                field.0,
                EM_GETCUEBANNER,
                hint.as_mut_ptr() as usize,
                hint.len() as isize,
            ) != 0
    };
    if !has_hint || !field.is_enabled() {
        return;
    }
    let mut room = RECT::default();
    field.send_struct(EM_GETRECT, 0, &mut room);
    let font = field.send(WM_GETFONT, 0, 0) as HGDIOBJ;
    // SAFETY: The DC of this thread's window gets its font back and is
    // released. The caret is hidden only meanwhile.
    unsafe {
        HideCaret(field.0);
        let dc = GetDC(field.0);
        let before = SelectObject(dc, font);
        FillRect(dc, &raw const room, paint(dc, MUTED, FIELD) as HBRUSH);
        let format = DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS;
        DrawTextW(dc, hint.as_ptr(), -1, &raw mut room, format);
        SelectObject(dc, before);
        ReleaseDC(field.0, dc);
        ShowCaret(field.0);
    }
}

/// The dark column titles have dark text unless the list, which is their
/// parent, says otherwise.
unsafe extern "system" fn list_proc(
    list: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_NOTIFY && lparam != 0 {
        // SAFETY: Every such message points to an NMHDR. This code comes with
        // an NMCUSTOMDRAW, whose DC belongs to the paint. Only the column
        // titles send it to the list.
        unsafe {
            if (*(lparam as *const NMHDR)).code == NM_CUSTOMDRAW {
                let draw = &*(lparam as *const NMCUSTOMDRAW);
                match draw.dwDrawStage {
                    CDDS_PREPAINT => return CDRF_NOTIFYITEMDRAW as LRESULT,
                    CDDS_ITEMPREPAINT => {
                        SetTextColor(draw.hdc, TEXT);
                        return CDRF_DODEFAULT as LRESULT;
                    }
                    _ => {}
                }
            }
        }
    }
    if message == WM_NCDESTROY {
        // SAFETY: Takes this procedure off the window that goes away.
        unsafe { RemoveWindowSubclass(list, Some(list_proc), id) };
    }
    // SAFETY: Passes on the arguments of the window's own message.
    unsafe { DefSubclassProc(list, message, wparam, lparam) }
}

/// Set the colors of a control that asks its parent for them. The answer is
/// the brush behind its text.
pub(super) fn paint(dc: HDC, text: u32, back: u32) -> isize {
    // SAFETY: The DC belongs to this paint. Its own brush is a stock object.
    unsafe {
        SetTextColor(dc, text);
        SetBkColor(dc, back);
        SetDCBrushColor(dc, back);
        GetStockObject(DC_BRUSH) as isize
    }
}

/// The color of disabled text.
pub(super) fn off() -> u32 {
    if is_on() {
        OFF
    } else {
        // SAFETY: Reads a system color.
        unsafe { GetSysColor(COLOR_GRAYTEXT) }
    }
}

/// Draw a check box. The dark theme has the box and no light text for it.
/// The answer tells the control that it is drawn.
pub(super) fn draw_check_box(control: Control, draw: &NMCUSTOMDRAW) -> u32 {
    if draw.dwDrawStage != CDDS_PREPAINT {
        return CDRF_DODEFAULT;
    }
    let state = |flag: u32| draw.uItemState & flag != 0;
    let off = control.style() & WS_DISABLED != 0 || state(CDIS_DISABLED);
    let step = if off {
        3
    } else if state(CDIS_SELECTED) {
        2
    } else {
        i32::from(state(CDIS_HOT))
    };
    let checked = control.send(BM_GETCHECK, 0, 0) != 0;
    let first = if checked {
        CBS_CHECKEDNORMAL
    } else {
        CBS_UNCHECKEDNORMAL
    };
    let hidden = control.send(WM_QUERYUISTATE, 0, 0) as u32;
    let text = wide(&control.text());
    let dc = draw.hdc;
    let area = draw.rc;
    // SAFETY: The DC belongs to this paint and gets its font back. The theme
    // handle is closed, the text is terminated, and the rectangles are local.
    unsafe {
        let theme = OpenThemeData(control.0, wide("BUTTON").as_ptr());
        if theme == 0 {
            return CDRF_DODEFAULT;
        }
        let font = SelectObject(dc, control.send(WM_GETFONT, 0, 0) as HGDIOBJ);
        let mut metrics = TEXTMETRICW::default();
        GetTextMetricsW(dc, &raw mut metrics);
        let mut size = SIZE::default();
        GetThemePartSize(
            theme,
            dc,
            BP_CHECKBOX,
            first + step,
            null(),
            TS_DRAW,
            &raw mut size,
        );
        FillRect(dc, &raw const area, paint(dc, TEXT, BACK) as HBRUSH);

        let mut label = area;
        label.left += size.cx + metrics.tmAveCharWidth / 2;
        let mut format: DRAW_TEXT_FORMAT = DT_WORDBREAK | DT_EDITCONTROL;
        if hidden & UISF_HIDEACCEL != 0 {
            format |= DT_HIDEPREFIX;
        }
        let mut lines = label;
        DrawTextW(dc, text.as_ptr(), -1, &raw mut lines, format | DT_CALCRECT);
        let height = lines.bottom - lines.top;
        let middle = |height: i32| (area.bottom - area.top - height).max(0) / 2;
        let (mut top, mut box_top) = (middle(height), middle(size.cy));
        if control.style() & BS_TOP as u32 != 0 {
            (top, box_top) = (0, (metrics.tmHeight - size.cy).max(0) / 2);
        }
        label.top += top;
        label.bottom = label.top + height;
        label.right = lines.right;
        let glyph = RECT {
            left: area.left,
            top: area.top + box_top,
            right: area.left + size.cx,
            bottom: area.top + box_top + size.cy,
        };
        DrawThemeBackground(
            theme,
            dc,
            BP_CHECKBOX,
            first + step,
            &raw const glyph,
            null(),
        );
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, if off { OFF } else { TEXT });
        DrawTextW(dc, text.as_ptr(), -1, &raw mut label, format);
        if state(CDIS_FOCUS) && hidden & UISF_HIDEFOCUS == 0 {
            SetTextColor(dc, TEXT);
            DrawFocusRect(dc, &raw const label);
        }
        SelectObject(dc, font);
        CloseThemeData(theme);
    }
    CDRF_SKIPDEFAULT
}
