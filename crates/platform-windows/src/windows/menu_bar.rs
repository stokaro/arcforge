//! The system menu attached to the archive window.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyMenu, DrawMenuBar, HMENU, SetMenu, WM_COMMAND, WM_ENTERMENULOOP, WM_EXITMENULOOP,
    WM_NCDESTROY, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE, WM_THEMECHANGED,
};

use super::{MenuImages, build_menu};
use crate::{MenuItem, OwnerWindow};

const MENU_COMMAND_BASE: usize = 0x1000;

struct Menu {
    handle: HMENU,
    _images: MenuImages,
}

impl Drop for Menu {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: The menu is no longer attached to the owner.
            unsafe { DestroyMenu(self.handle) };
        }
    }
}

struct Events {
    commands: RefCell<VecDeque<usize>>,
    tracking: Cell<bool>,
    live: Cell<bool>,
    repaint: Box<dyn Fn()>,
}

/// A menu bar handled on the owner window's UI thread.
pub struct DesktopMenuBar {
    owner: HWND,
    events: Box<Events>,
    menu: Option<Menu>,
}

impl DesktopMenuBar {
    pub fn attach(owner: OwnerWindow, repaint: impl Fn() + 'static) -> Option<Self> {
        let owner = owner as HWND;
        let events = Box::new(Events {
            commands: RefCell::default(),
            tracking: Cell::new(false),
            live: Cell::new(true),
            repaint: Box::new(repaint),
        });
        // SAFETY: The subclass is installed on the owner's UI thread. The
        // box remains at a stable address until the subclass is removed.
        let attached = unsafe {
            SetWindowSubclass(
                owner,
                Some(on_owner_message),
                0,
                (&*events as *const Events) as usize,
            )
        } != 0;
        attached.then(|| Self {
            owner,
            events,
            menu: None,
        })
    }

    /// Replace the installed menu between tracking sessions, after the host
    /// has delivered any commands from the previous menu tree.
    pub fn set_items(&mut self, items: &[MenuItem]) -> bool {
        if !self.events.live.get()
            || self.events.tracking.get()
            || !self.events.commands.borrow().is_empty()
        {
            return false;
        }
        let mut images = MenuImages::default();
        let Some(handle) = build_menu(items, MENU_COMMAND_BASE - 1, &mut images, true) else {
            return false;
        };
        let menu = Menu {
            handle,
            _images: images,
        };
        // SAFETY: The new menu is live and not attached elsewhere. SetMenu
        // detaches the previous handle, which remains owned by this adapter.
        if unsafe { SetMenu(self.owner, handle) } == 0 {
            return false;
        }
        self.menu = Some(menu);
        // SAFETY: Refresh this live top-level window's menu.
        unsafe { DrawMenuBar(self.owner) };
        true
    }

    pub fn take_command(&self) -> Option<usize> {
        self.events.commands.borrow_mut().pop_front()
    }
}

impl Drop for DesktopMenuBar {
    fn drop(&mut self) {
        if self.events.live.get() {
            // SAFETY: Remove the callback before releasing its borrowed data.
            unsafe { RemoveWindowSubclass(self.owner, Some(on_owner_message), 0) };
            if let Some(menu) = &mut self.menu {
                // SAFETY: Detach before destroying the handle. If the owner
                // kept it, Windows will destroy it with the window.
                if unsafe { SetMenu(self.owner, null_mut()) } == 0 {
                    menu.handle = null_mut();
                }
            }
        } else if let Some(menu) = &mut self.menu {
            menu.handle = null_mut();
        }
    }
}

unsafe extern "system" fn on_owner_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    reference: usize,
) -> LRESULT {
    // SAFETY: The adapter's boxed state outlives the callback. Calls and
    // removal are serialized on the window thread.
    let events = unsafe { &*(reference as *const Events) };
    if message == WM_COMMAND
        && lparam == 0
        && wparam >> 16 == 0
        && let Some(index) = wparam.checked_sub(MENU_COMMAND_BASE)
    {
        events.commands.borrow_mut().push_back(index);
        (events.repaint)();
        return 0;
    }
    match message {
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => (events.repaint)(),
        WM_ENTERMENULOOP => events.tracking.set(true),
        WM_EXITMENULOOP => {
            events.tracking.set(false);
            (events.repaint)();
        }
        WM_NCDESTROY => {
            events.live.set(false);
            // SAFETY: This is the subclass currently handling the message.
            unsafe { RemoveWindowSubclass(window, Some(on_owner_message), 0) };
        }
        _ => {}
    }
    let _menu = SystemMenu::track(message, wparam, lparam);
    // SAFETY: Forward unhandled messages using the original arguments.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

// Alt+Space can leave the hidden menu bar tracking after Escape. The
// native popup is already gone, but Windows takes the editor's next key.
// Limit the filter to the synchronous system menu command on this window.
pub(super) struct SystemMenu(windows_sys::Win32::UI::WindowsAndMessaging::HHOOK);

impl SystemMenu {
    pub(super) fn track(message: u32, command: WPARAM, key: LPARAM) -> Option<Self> {
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_SPACE;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SC_KEYMENU, SetWindowsHookExW, WH_MSGFILTER, WM_SYSCOMMAND,
        };
        if message != WM_SYSCOMMAND
            || command & 0xfff0 != SC_KEYMENU as usize
            || key != VK_SPACE as isize
        {
            return None;
        }
        // SAFETY: the callback lives in this executable and only runs on
        // this UI thread, during the system command below.
        let hook = unsafe {
            SetWindowsHookExW(
                WH_MSGFILTER,
                Some(filter_escape),
                null_mut(),
                GetCurrentThreadId(),
            )
        };
        (!hook.is_null()).then(|| Self(hook))
    }
}

impl Drop for SystemMenu {
    fn drop(&mut self) {
        // SAFETY: we own the successful registration on this thread.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::UnhookWindowsHookEx(self.0) };
    }
}

unsafe extern "system" fn filter_escape(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, EndMenu, MSG, MSGF_MENU, WM_KEYDOWN,
    };
    if code == MSGF_MENU as i32 && l != 0 {
        // SAFETY: Windows supplies a live MSG during menu filtering.
        let msg = unsafe { &*(l as *const MSG) };
        if msg.message == WM_KEYDOWN && msg.wParam == usize::from(VK_ESCAPE) {
            // SAFETY: exit only the current native menu on the UI thread.
            if unsafe { EndMenu() } != 0 {
                return 1;
            }
        }
    }
    // SAFETY: forward the untouched arguments, including negative codes.
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}
