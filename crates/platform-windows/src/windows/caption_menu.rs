//! Keep the DWM title strip connected to the native menu loop. Only the
//! calling UI thread, only while tracking this window's caption popups.

use std::{cell::RefCell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{VK_LEFT, VK_RIGHT},
        WindowsAndMessaging::{
            CallNextHookEx, EndMenu, GetCursorPos, GetSubMenu, HMENU, MF_DISABLED, MF_GRAYED,
            MF_POPUP, MSG, MSGF_MENU, SetWindowsHookExW, TPM_NOANIMATION, TPM_RETURNCMD,
            TPM_RIGHTALIGN, TPM_VERTICAL, TPMPARAMS, TrackPopupMenuEx, UnhookWindowsHookEx,
            WH_MSGFILTER, WM_INITMENUPOPUP, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
            WM_MENUSELECT, WM_MOUSEMOVE, WM_UNINITMENUPOPUP,
        },
    },
};

use crate::{
    CaptionMenu,
    caption::{Action, Strip},
};

struct Tracking {
    owner: HWND,
    root: HMENU,
    strip: Strip,
    depth: usize,
    opens_submenu: bool,
    next: Option<usize>,
}

thread_local! {
    static TRACKING: RefCell<Option<Tracking>> = const { RefCell::new(None) };
}

/// Observe the popup notifications sent to the title bar's owner. Keep
/// Left inside a child menu and Right on a submenu with native behavior.
pub(super) fn notify(owner: HWND, message: u32, wparam: WPARAM) {
    TRACKING.with_borrow_mut(|state| {
        let Some(menu) = state.as_mut().filter(|menu| menu.owner == owner) else {
            return;
        };
        match message {
            WM_INITMENUPOPUP if wparam as HMENU != menu.root => menu.depth += 1,
            WM_UNINITMENUPOPUP => menu.depth = menu.depth.saturating_sub(1),
            WM_MENUSELECT => {
                let flags = (wparam >> 16) as u32;
                menu.opens_submenu = flags & (MF_POPUP | MF_DISABLED | MF_GRAYED) == MF_POPUP;
            }
            _ => {}
        }
    });
}

unsafe extern "system" fn filter(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == MSGF_MENU as i32 && lparam != 0 {
        // SAFETY: For MSGF_MENU Windows supplies an MSG for this callback.
        let msg = unsafe { &*(lparam as *const MSG) };
        let consume = TRACKING.with_borrow_mut(|state| {
            let Some(menu) = state else { return false };
            let action = match msg.message {
                WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => menu
                    .strip
                    .pointer((msg.pt.x, msg.pt.y), msg.message != WM_MOUSEMOVE),
                WM_KEYDOWN if matches!(msg.wParam as u16, VK_LEFT | VK_RIGHT) => menu.strip.arrow(
                    msg.wParam as u16 == VK_RIGHT,
                    menu.depth != 0,
                    menu.opens_submenu,
                ),
                _ => Action::Native,
            };
            match action {
                Action::Native => return false,
                Action::Close => menu.next = None,
                Action::Switch(index) => menu.next = Some(index),
            }
            true
        });
        if consume {
            // SAFETY: This is the thread currently tracking the menu. End
            // the modal loop after releasing the borrow, never recursively
            // start the next popup from this callback.
            unsafe { EndMenu() };
            return 1;
        }
    }
    // SAFETY: Forward all other events unchanged, including negative codes.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

pub(super) fn track(owner: HWND, parent: HMENU, caption: CaptionMenu, align: u32) -> i32 {
    let CaptionMenu {
        initial,
        mut headings,
        changed,
    } = caption;
    if initial >= headings.len() || TRACKING.with_borrow(Option::is_some) {
        return 0;
    }
    // Use this window's current origin, including negative monitor offsets.
    let mut origin = POINT::default();
    let mut cursor = POINT::default();
    // SAFETY: The owner is live on this thread. Both outputs are local.
    if unsafe { ClientToScreen(owner, &mut origin) } == 0 {
        return 0;
    }
    // SAFETY: GetCursorPos fills a local POINT in screen coordinates.
    let pointer = (unsafe { GetCursorPos(&mut cursor) } != 0).then_some((cursor.x, cursor.y));
    for [left, top, right, bottom] in &mut headings {
        *left = left.saturating_add(origin.x);
        *right = right.saturating_add(origin.x);
        *top = top.saturating_add(origin.y);
        *bottom = bottom.saturating_add(origin.y);
    }
    let mut strip = Strip {
        bounds: headings,
        current: initial,
        pointer,
    };
    let result = loop {
        let index = strip.current;
        let [left, top, right, bottom] = strip.bounds[index];
        // SAFETY: The parent owns every submenu through the tracking loop.
        let root = unsafe { GetSubMenu(parent, index as i32) };
        if root.is_null() {
            break 0;
        }
        let params = TPMPARAMS {
            cbSize: size_of::<TPMPARAMS>() as u32,
            rcExclude: RECT {
                left: strip.bounds[0][0],
                top,
                right: strip.bounds[strip.bounds.len() - 1][2],
                bottom,
            },
        };
        TRACKING.set(Some(Tracking {
            owner,
            root,
            strip,
            depth: 0,
            opens_submenu: false,
            next: None,
        }));
        changed(Some(index));
        // SAFETY: The filter lives in this executable, on this thread. With
        // a null hook the current popup still works as a standalone menu.
        let hook = unsafe {
            SetWindowsHookExW(WH_MSGFILTER, Some(filter), null_mut(), GetCurrentThreadId())
        };
        // SAFETY: The owner and submenu remain live. TPM_RETURNCMD returns
        // the ID from the whole tree. Windows handles edge placement while
        // excluding the caption, Escape, access keys and child menus.
        let chosen = unsafe {
            TrackPopupMenuEx(
                root,
                align | TPM_RETURNCMD | TPM_VERTICAL | TPM_NOANIMATION,
                if align == TPM_RIGHTALIGN { right } else { left },
                bottom,
                owner,
                &params,
            )
        };
        if !hook.is_null() {
            // SAFETY: Remove only this popup's UI-thread filter.
            unsafe { UnhookWindowsHookEx(hook) };
        }
        let Some(state) = TRACKING.take() else {
            break chosen;
        };
        let Some(next) = state.next.filter(|_| chosen == 0) else {
            break chosen;
        };
        strip = state.strip;
        strip.current = next;
    };
    changed(None);
    result
}
