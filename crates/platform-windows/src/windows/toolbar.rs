//! The native command bar at the top of an archive window.

use std::cell::{Cell, RefCell};
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::UI::Controls::{
    BTNS_SEP, BTNS_SHOWTEXT, BTNS_WHOLEDROPDOWN, CCS_NODIVIDER, CCS_NOPARENTALIGN, CCS_NORESIZE,
    ICC_BAR_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, NMHDR, NMTOOLBARW, TB_ADDBUTTONSW,
    TB_AUTOSIZE, TB_BUTTONSTRUCTSIZE, TB_GETRECT, TB_SETBUTTONINFOW, TB_SETEXTENDEDSTYLE,
    TB_SETSTATE, TBBUTTON, TBBUTTONINFOW, TBIF_SIZE, TBN_DROPDOWN, TBSTATE_CHECKED,
    TBSTATE_ENABLED, TBSTYLE_EX_DRAWDDARROWS, TBSTYLE_EX_MIXEDBUTTONS, TBSTYLE_FLAT, TBSTYLE_LIST,
    TBSTYLE_TOOLTIPS, TOOLBARCLASSNAMEW,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyMenu, DestroyWindow, DrawMenuBar, GetClientRect, HMENU, HWND_TOP,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SendMessageW, SetMenu, SetWindowPos, WM_COMMAND,
    WM_ENTERMENULOOP, WM_EXITMENULOOP, WM_NCDESTROY, WM_NOTIFY, WS_CHILD, WS_CLIPSIBLINGS,
};

use super::{MenuImages, build_menu, toolbar_graphics::ToolbarGraphics};
use crate::{MenuItem, OwnerWindow};

const MENU_COMMAND_BASE: usize = 0x1000;

struct MenuBar {
    menu: HMENU,
    _images: MenuImages,
}

impl Drop for MenuBar {
    fn drop(&mut self) {
        if !self.menu.is_null() {
            // SAFETY: Nobody owns the menu once it is removed from the HWND.
            unsafe { DestroyMenu(self.menu) };
        }
    }
}

/// The meaning of each Windows command-bar button. The host resolves these
/// into workspace commands or menus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum ToolbarAction {
    Open = 1,
    Add,
    Extract,
    Save,
    Delete,
    View,
    Search,
    Inspector,
}

// Action, accessible label, Segoe Fluent glyph, logical width, and native style.
const BUTTONS: [(ToolbarAction, &str, u16, f32, u32); 8] = [
    (ToolbarAction::Open, "Open", 0xe838, 76.0, BTNS_SHOWTEXT),
    (ToolbarAction::Add, "Add files", 0xe710, 94.0, BTNS_SHOWTEXT),
    (
        ToolbarAction::Extract,
        "Extract",
        0xe896,
        99.0,
        BTNS_SHOWTEXT | BTNS_WHOLEDROPDOWN,
    ),
    (ToolbarAction::Save, "Save", 0xe74e, 38.0, 0),
    (ToolbarAction::Delete, "Delete selected", 0xe74d, 38.0, 0),
    (
        ToolbarAction::View,
        "View",
        0xe8a9,
        86.0,
        BTNS_SHOWTEXT | BTNS_WHOLEDROPDOWN,
    ),
    (ToolbarAction::Search, "Search", 0xe721, 38.0, 0),
    (
        ToolbarAction::Inspector,
        "Inspector",
        0xe8a0,
        100.0,
        BTNS_SHOWTEXT,
    ),
];

struct Events {
    toolbar: HWND,
    button: Cell<Option<ToolbarAction>>,
    command: Cell<Option<usize>>,
    menu_open: Cell<bool>,
    live: Cell<bool>,
    repaint: Box<dyn Fn()>,
}

/// A Common Controls toolbar owned by the window's UI thread.
pub struct Toolbar {
    owner: HWND,
    events: Box<Events>,
    bounds: Cell<(i32, i32)>,
    menu_bar: Option<MenuBar>,
    graphics: Option<ToolbarGraphics>,
    appearance: Option<(i32, bool)>,
    state: RefCell<[u8; BUTTONS.len()]>,
}

impl Toolbar {
    pub fn attach(owner: OwnerWindow, repaint: impl Fn() + 'static) -> Option<Self> {
        let owner = owner as HWND;
        let classes = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        };
        // SAFETY: Initialization and creation run on the owner's UI thread.
        // The size-tagged class request and the static class name are valid.
        let toolbar = unsafe {
            if InitCommonControlsEx(&classes) == 0 {
                return None;
            }
            CreateWindowExW(
                0,
                TOOLBARCLASSNAMEW,
                null(),
                WS_CHILD
                    | WS_CLIPSIBLINGS
                    | TBSTYLE_FLAT
                    | TBSTYLE_LIST
                    | TBSTYLE_TOOLTIPS
                    | (CCS_NOPARENTALIGN | CCS_NORESIZE | CCS_NODIVIDER) as u32,
                0,
                0,
                0,
                0,
                owner,
                null_mut(),
                null_mut(),
                null(),
            )
        };
        if toolbar.is_null() {
            return None;
        }
        let shell = Self {
            owner,
            events: Box::new(Events {
                toolbar,
                button: Cell::new(None),
                command: Cell::new(None),
                menu_open: Cell::new(false),
                live: Cell::new(true),
                repaint: Box::new(repaint),
            }),
            bounds: Cell::new((0, 0)),
            menu_bar: None,
            graphics: None,
            appearance: None,
            state: RefCell::new([0; BUTTONS.len()]),
        };
        let labels = BUTTONS.map(|(_, label, _, _, _)| super::wide(label));
        let mut buttons = Vec::with_capacity(BUTTONS.len() + 2);
        for (index, (action, _, _, _, style)) in BUTTONS.into_iter().enumerate() {
            buttons.push(TBBUTTON {
                idCommand: action as i32,
                iBitmap: index as i32,
                fsStyle: style as u8,
                iString: labels[index].as_ptr() as isize,
                ..TBBUTTON::default()
            });
            if matches!(action, ToolbarAction::Extract | ToolbarAction::Delete) {
                buttons.push(TBBUTTON {
                    iBitmap: 8,
                    fsStyle: BTNS_SEP as u8,
                    ..TBBUTTON::default()
                });
            }
        }
        // SAFETY: The control copies button definitions and text while
        // handling TB_ADDBUTTONSW. The subclass borrows stable boxed data.
        let added = unsafe {
            SendMessageW(toolbar, TB_BUTTONSTRUCTSIZE, size_of::<TBBUTTON>(), 0);
            SendMessageW(
                toolbar,
                TB_SETEXTENDEDSTYLE,
                0,
                (TBSTYLE_EX_DRAWDDARROWS | TBSTYLE_EX_MIXEDBUTTONS) as LPARAM,
            );
            SendMessageW(
                toolbar,
                TB_ADDBUTTONSW,
                buttons.len(),
                buttons.as_ptr() as LPARAM,
            ) != 0
                && SetWindowSubclass(
                    owner,
                    Some(on_owner_message),
                    0,
                    std::ptr::from_ref(shell.events.as_ref()) as usize,
                ) != 0
        };
        added.then_some(shell)
    }

    /// Replace the menu bar between tracking sessions. The host keeps the
    /// corresponding command tree only when the replacement succeeds.
    pub fn set_menu_bar(&mut self, items: &[MenuItem]) -> bool {
        if !self.events.live.get() || self.events.menu_open.get() {
            return false;
        }
        let mut images = MenuImages::default();
        let Some(menu) = build_menu(items, MENU_COMMAND_BASE - 1, &mut images, true) else {
            return false;
        };
        let bar = MenuBar {
            menu,
            _images: images,
        };
        // SAFETY: The menu is live and not attached to any other window.
        // SetMenu disassociates the previous menu but leaves it owned by us.
        if unsafe { SetMenu(self.owner, bar.menu) } == 0 {
            return false;
        }
        self.menu_bar = Some(bar);
        // SAFETY: Update the menu bar of the same top-level window.
        unsafe { DrawMenuBar(self.owner) };
        true
    }

    pub fn take_menu_command(&self) -> Option<usize> {
        self.events.command.take()
    }

    /// Size the child in physical pixels and report its occupied height.
    pub fn layout(&mut self, scale: f32, dark: bool) -> i32 {
        if !self.events.live.get() {
            return 0;
        }
        let mut client = RECT::default();
        // SAFETY: This is the live owner on the same thread, and the rect is local.
        if unsafe { GetClientRect(self.owner, &mut client) } == 0 {
            return 0;
        }
        let dpi = (96.0 * scale).round() as i32;
        if self.appearance.replace((dpi, dark)) != Some((dpi, dark)) {
            let glyphs = BUTTONS.map(|(_, _, glyph, _, _)| glyph);
            if let Some(graphics) =
                ToolbarGraphics::install(self.events.toolbar, &glyphs, scale, dark)
            {
                self.graphics = Some(graphics);
            }
            // SAFETY: Each width record lives through this synchronous call.
            // Explicit widths keep the full labels when buttons are disabled.
            unsafe {
                for (action, _, _, width, _) in BUTTONS {
                    let size = TBBUTTONINFOW {
                        cbSize: size_of::<TBBUTTONINFOW>() as u32,
                        dwMask: TBIF_SIZE,
                        cx: (width * scale).round() as u16,
                        ..TBBUTTONINFOW::default()
                    };
                    SendMessageW(
                        self.events.toolbar,
                        TB_SETBUTTONINFOW,
                        action as usize,
                        (&raw const size) as LPARAM,
                    );
                }
                SendMessageW(self.events.toolbar, TB_AUTOSIZE, 0, 0);
            }
        }
        let height = (36.0 * scale).round() as i32;
        let next = (client.right, height);
        if self.bounds.replace(next) != next {
            // SAFETY: The toolbar is this owner's child and has no retained inputs.
            unsafe {
                SetWindowPos(
                    self.events.toolbar,
                    HWND_TOP,
                    0,
                    0,
                    next.0,
                    next.1,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            };
        }
        height
    }

    pub fn update(&self, button_state: impl Fn(ToolbarAction) -> (bool, bool)) {
        if !self.events.live.get() {
            return;
        }
        let mut state = self.state.borrow_mut();
        for (index, (action, _, _, _, _)) in BUTTONS.into_iter().enumerate() {
            let (enabled, checked) = button_state(action);
            let next = (if enabled { TBSTATE_ENABLED } else { 0 })
                | (if checked { TBSTATE_CHECKED } else { 0 });
            if state[index] != next as u8 {
                state[index] = next as u8;
                // SAFETY: The control is live and recipients get integer arguments.
                unsafe {
                    SendMessageW(
                        self.events.toolbar,
                        TB_SETSTATE,
                        action as usize,
                        next as LPARAM,
                    )
                };
            }
        }
    }

    /// A button activation and its lower-left corner in owner client pixels.
    pub fn take_click(&self) -> Option<(ToolbarAction, [i32; 2])> {
        let action = self
            .events
            .button
            .take()
            .filter(|_| self.events.live.get())?;
        let mut rect = RECT::default();
        // SAFETY: The control is live, located at the owner client origin.
        // TB_GETRECT fills the local RECT for this command.
        unsafe {
            SendMessageW(
                self.events.toolbar,
                TB_GETRECT,
                action as usize,
                (&raw mut rect) as LPARAM,
            )
        };
        Some((action, [rect.left, rect.bottom]))
    }
}

impl Drop for Toolbar {
    fn drop(&mut self) {
        // SAFETY: Remove the callback before releasing its borrowed data.
        // WM_NCDESTROY clears `live` when the owner destroys the control.
        if self.events.live.get() {
            if self.menu_bar.is_some() {
                // SAFETY: Detach the bar before dropping its menu handle.
                if unsafe { SetMenu(self.owner, null_mut()) } == 0
                    && let Some(menu) = &mut self.menu_bar
                {
                    menu.menu = null_mut();
                }
            }
            unsafe { RemoveWindowSubclass(self.owner, Some(on_owner_message), 0) };
            // SAFETY: This child was created on the current thread.
            unsafe { DestroyWindow(self.events.toolbar) };
        } else if let Some(menu) = &mut self.menu_bar {
            // Windows destroys the attached bar with the window.
            menu.menu = null_mut();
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
    // SAFETY: The owning Toolbar keeps this allocation alive until it removes
    // the subclass. Calls and removal are serialized by the window's thread.
    let events = unsafe { &*(reference as *const Events) };
    let toolbar_button = if message == WM_COMMAND && lparam == events.toolbar as LPARAM {
        Some(wparam as u16)
    } else if message == WM_NOTIFY && lparam != 0 {
        // SAFETY: WM_NOTIFY carries an NMHDR. Only the toolbar's dropdown
        // notification uses the containing NMTOOLBARW layout.
        let header = unsafe { &*(lparam as *const NMHDR) };
        if header.hwndFrom == events.toolbar && header.code == TBN_DROPDOWN {
            Some(unsafe { (*(lparam as *const NMTOOLBARW)).iItem } as u16)
        } else {
            None
        }
    } else {
        None
    };
    if let Some(id) = toolbar_button
        && let Some((action, _, _, _, _)) = BUTTONS
            .iter()
            .find(|(action, _, _, _, _)| *action as u16 == id)
    {
        events.button.set(Some(*action));
        (events.repaint)();
        return 0;
    }
    if message == WM_COMMAND
        && lparam == 0
        && wparam >> 16 == 0
        && let Some(index) = wparam.checked_sub(MENU_COMMAND_BASE)
    {
        events.command.set(Some(index));
        (events.repaint)();
        return 0;
    }
    match message {
        WM_ENTERMENULOOP => events.menu_open.set(true),
        WM_EXITMENULOOP => events.menu_open.set(false),
        _ => {}
    }
    if message == WM_NCDESTROY {
        events.live.set(false);
        // SAFETY: This is the subclass currently handling the message.
        unsafe { RemoveWindowSubclass(window, Some(on_owner_message), 0) };
    }
    // SAFETY: Forward unhandled messages using the original arguments.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}
