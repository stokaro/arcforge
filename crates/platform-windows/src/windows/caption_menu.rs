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
            TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TPM_VERTICAL, TPMPARAMS, TrackPopupMenuEx,
            UnhookWindowsHookEx, WH_MSGFILTER, WM_ENTERIDLE, WM_INITMENUPOPUP, WM_KEYDOWN,
            WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MENUSELECT, WM_MOUSEMOVE, WM_UNINITMENUPOPUP,
        },
    },
};

use crate::{
    CaptionMenu, MenuTrigger,
    caption::{Action, Strip},
};

struct Tracking {
    owner: HWND,
    root: HMENU,
    strip: Strip,
    depth: usize,
    opens_submenu: bool,
    next: Option<(usize, bool)>,
    opening: bool,
}

thread_local! {
    static TRACKING: RefCell<Option<Tracking>> = const { RefCell::new(None) };
}

/// Closing one popup can send a synchronous paint to the owner before
/// Windows shows the next popup. Keep the last composited frame in that
/// interval instead of rendering the whole workspace between siblings.
pub(super) fn between_popups(owner: HWND) -> bool {
    TRACKING.with_borrow(|state| {
        state
            .as_ref()
            .is_some_and(|menu| menu.owner == owner && (menu.opening || menu.next.is_some()))
    })
}

/// A busy input queue may have no idle gap. The menu loop's own timer
/// also lets the pending heading repaint through on the next frame.
pub(super) fn allow_frame(owner: HWND) {
    TRACKING.with_borrow_mut(|state| {
        if let Some(menu) = state.as_mut().filter(|menu| menu.owner == owner) {
            menu.opening = false;
        }
    });
}

/// Observe the popup notifications sent to the title bar's owner. Keep
/// Left inside a child menu and Right on a submenu with native behavior.
pub(super) fn notify(owner: HWND, message: u32, wparam: WPARAM) {
    TRACKING.with_borrow_mut(|state| {
        let Some(menu) = state.as_mut().filter(|menu| menu.owner == owner) else {
            return;
        };
        match message {
            WM_ENTERIDLE if wparam == MSGF_MENU as usize => menu.opening = false,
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
                Action::Switch(index) => menu.next = Some((index, msg.message == WM_MOUSEMOVE)),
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

fn cursor_position() -> Option<(i32, i32)> {
    let mut cursor = POINT::default();
    // SAFETY: GetCursorPos fills a local POINT in screen coordinates.
    (unsafe { GetCursorPos(&mut cursor) } != 0).then_some((cursor.x, cursor.y))
}

pub(super) fn track(owner: HWND, parent: HMENU, trigger: MenuTrigger, align: u32) -> i32 {
    let (initial, mut headings, changed) = match trigger {
        MenuTrigger::Headings(CaptionMenu {
            initial,
            headings,
            changed,
        }) => (initial, headings, Some(changed)),
        MenuTrigger::Button(bounds) => (0, vec![bounds], None),
    };
    if initial >= headings.len() || TRACKING.with_borrow(Option::is_some) {
        return 0;
    }
    // Use this window's current origin, including negative monitor offsets.
    let mut origin = POINT::default();
    // SAFETY: The owner is live on this thread. Both outputs are local.
    if unsafe { ClientToScreen(owner, &mut origin) } == 0 {
        return 0;
    }
    for [left, top, right, bottom] in &mut headings {
        *left = left.saturating_add(origin.x);
        *right = right.saturating_add(origin.x);
        *top = top.saturating_add(origin.y);
        *bottom = bottom.saturating_add(origin.y);
    }
    let mut strip = Strip {
        bounds: headings,
        current: initial,
        pointer: cursor_position(),
    };
    // SAFETY: One thread-local filter serves all the headings. With a
    // null hook the current popup still works as a standalone menu.
    let hook =
        unsafe { SetWindowsHookExW(WH_MSGFILTER, Some(filter), null_mut(), GetCurrentThreadId()) };
    let mut opening = false;
    let result = loop {
        let index = strip.current;
        let [left, top, right, bottom] = strip.bounds[index];
        let (root, flags) = if changed.is_some() {
            // SAFETY: The parent owns its submenus throughout tracking.
            (unsafe { GetSubMenu(parent, index as i32) }, TPM_NOANIMATION)
        } else {
            // This button owns the whole menu, including its first item.
            (parent, TPM_RIGHTBUTTON)
        };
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
            opening,
        }));
        if let Some(changed) = &changed {
            changed(Some(index));
        }
        // SAFETY: The owner and submenu remain live. TPM_RETURNCMD returns
        // the ID from the whole tree. Windows handles edge placement while
        // excluding the caption, Escape, access keys and child menus.
        let chosen = unsafe {
            TrackPopupMenuEx(
                root,
                align | TPM_RETURNCMD | TPM_VERTICAL | flags,
                if align == TPM_RIGHTALIGN { right } else { left },
                bottom,
                owner,
                &params,
            )
        };
        let Some(state) = TRACKING.take() else {
            break chosen;
        };
        let Some((next, hover)) = state.next.filter(|_| chosen == 0) else {
            break chosen;
        };
        strip = state.strip;
        strip.switch_to(next, if hover { cursor_position() } else { None });
        opening = true;
    };
    if !hook.is_null() {
        // SAFETY: This is the UI thread's matching filter registration.
        unsafe { UnhookWindowsHookEx(hook) };
    }
    if let Some(changed) = changed {
        changed(None);
    }
    result
}
