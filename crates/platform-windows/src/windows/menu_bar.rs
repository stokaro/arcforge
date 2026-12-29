//! The system menu attached to the archive window.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DestroyMenu, DrawMenuBar, HMENU, SetMenu, WM_COMMAND, WM_ENTERMENULOOP, WM_EXITMENULOOP,
    WM_NCDESTROY, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE, WM_THEMECHANGED, WM_UNINITMENUPOPUP,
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
    observe(window, message, wparam, lparam);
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
        WM_UNINITMENUPOPUP => leave_system_menu(window, wparam, lparam),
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
    // SAFETY: Forward unhandled messages using the original arguments.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

/// After Escape from Alt+Space Windows can leave the hidden menu bar
/// tracking. It would take the next character away from the editor.
/// Keep arrows between menus, ordinary submenus and system commands native.
pub(super) fn leave_system_menu(window: HWND, menu: WPARAM, _: LPARAM) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_ESCAPE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{EndMenu, GetSystemMenu};

    // SAFETY: the owner is live on this menu loop's UI thread.
    unsafe {
        if GetKeyState(i32::from(VK_ESCAPE)) < 0 && GetSystemMenu(window, 0) == menu as HMENU {
            EndMenu();
        }
    }
}
pub(super) fn observe(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) {
    use std::io::Write;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_ESCAPE};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if matches!(
        message,
        WM_UNINITMENUPOPUP
            | WM_INITMENUPOPUP
            | WM_ENTERMENULOOP
            | WM_EXITMENULOOP
            | WM_MENUSELECT
            | WM_SYSCOMMAND
            | WM_SYSCHAR
            | WM_ENTERIDLE
    ) {
        if let Some(p) = std::env::var_os("ARCFORGE_TEST_MENU") {
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(p)
            {
                let mut info = GUITHREADINFO {
                    cbSize: size_of::<GUITHREADINFO>() as u32,
                    ..Default::default()
                };
                unsafe {
                    GetGUIThreadInfo(
                        windows_sys::Win32::System::Threading::GetCurrentThreadId(),
                        &raw mut info,
                    );
                    let _ = writeln!(
                        f,
                        "msg {message:x} w {wparam:x} l {lparam:x} sys {:x} esc {} flags {:x}",
                        GetSystemMenu(window, 0) as usize,
                        GetKeyState(i32::from(VK_ESCAPE)),
                        info.flags
                    );
                }
            }
        }
    }
}
