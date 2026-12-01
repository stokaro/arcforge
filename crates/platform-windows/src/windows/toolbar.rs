//! The native command bar at the top of an archive window.

use std::cell::{Cell, RefCell};
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::UI::Controls::{
    BTNS_AUTOSIZE, BTNS_SHOWTEXT, CCS_NODIVIDER, CCS_NOPARENTALIGN, CCS_NORESIZE, I_IMAGENONE,
    ICC_BAR_CLASSES, IDB_STD_SMALL_COLOR, INITCOMMONCONTROLSEX, InitCommonControlsEx, STD_COPY,
    STD_DELETE, STD_FILENEW, STD_FILEOPEN, STD_FILESAVE, STD_FIND, STD_PRINTPRE, TB_ADDBUTTONSW,
    TB_BUTTONSTRUCTSIZE, TB_GETRECT, TB_LOADIMAGES, TB_SETSTATE, TBBUTTON, TBSTATE_CHECKED,
    TBSTATE_ENABLED, TBSTYLE_FLAT, TBSTYLE_LIST, TOOLBARCLASSNAMEW,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetClientRect, HWND_TOP, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SendMessageW, SetWindowPos, WM_COMMAND, WM_NCDESTROY, WS_CHILD, WS_CLIPSIBLINGS,
};

use crate::OwnerWindow;

/// The meaning of each Windows command-bar button. The host resolves these
/// into workspace commands or menus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum ToolbarAction {
    Open = 1,
    Add,
    Extract,
    Save,
    Preview,
    Delete,
    View,
    Search,
    More,
}

// The HINST_COMMCTRL pseudo-instance selects comctl32 stock images.
const SYSTEM_TOOLBAR_IMAGES: LPARAM = -1;

const BUTTONS: [(ToolbarAction, &str, Option<u32>); 9] = [
    (ToolbarAction::Open, "Open", Some(STD_FILEOPEN)),
    (ToolbarAction::Add, "Add", Some(STD_FILENEW)),
    (ToolbarAction::Extract, "Extract", Some(STD_COPY)),
    (ToolbarAction::Save, "Save", Some(STD_FILESAVE)),
    (ToolbarAction::Preview, "Preview", Some(STD_PRINTPRE)),
    (ToolbarAction::Delete, "Delete", Some(STD_DELETE)),
    (ToolbarAction::View, "View", None),
    (ToolbarAction::Search, "Search", Some(STD_FIND)),
    (ToolbarAction::More, "More", None),
];

struct Events {
    toolbar: HWND,
    button: Cell<Option<ToolbarAction>>,
    live: Cell<bool>,
    repaint: Box<dyn Fn()>,
}

/// A Common Controls toolbar owned by the window's UI thread.
pub struct Toolbar {
    owner: HWND,
    events: Box<Events>,
    bounds: Cell<(i32, i32)>,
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
                live: Cell::new(true),
                repaint: Box::new(repaint),
            }),
            bounds: Cell::new((0, 0)),
            state: RefCell::new([0; BUTTONS.len()]),
        };
        let labels = BUTTONS.map(|(_, label, _)| super::wide(label));
        let buttons = std::array::from_fn::<_, { BUTTONS.len() }, _>(|index| {
            let (action, _, image) = BUTTONS[index];
            TBBUTTON {
                idCommand: action as i32,
                iBitmap: image.map_or(I_IMAGENONE, |image| image as i32),
                fsStyle: (BTNS_AUTOSIZE | BTNS_SHOWTEXT) as u8,
                iString: labels[index].as_ptr() as isize,
                ..TBBUTTON::default()
            }
        });
        // SAFETY: The control copies button definitions and text while
        // handling TB_ADDBUTTONSW. The subclass borrows stable boxed data.
        let added = unsafe {
            SendMessageW(toolbar, TB_BUTTONSTRUCTSIZE, size_of::<TBBUTTON>(), 0);
            SendMessageW(
                toolbar,
                TB_LOADIMAGES,
                IDB_STD_SMALL_COLOR as usize,
                SYSTEM_TOOLBAR_IMAGES,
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

    /// Size the child in physical pixels and report its occupied height.
    pub fn layout(&self, scale: f32) -> i32 {
        if !self.events.live.get() {
            return 0;
        }
        let mut client = RECT::default();
        // SAFETY: This is the live owner on the same thread, and the rect is local.
        if unsafe { GetClientRect(self.owner, &mut client) } == 0 {
            return 0;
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

    pub fn update(&self, buttons: [(bool, bool); BUTTONS.len()]) {
        if !self.events.live.get() {
            return;
        }
        let mut state = self.state.borrow_mut();
        for (index, (enabled, checked)) in buttons.into_iter().enumerate() {
            let next = (if enabled { TBSTATE_ENABLED } else { 0 })
                | (if checked { TBSTATE_CHECKED } else { 0 });
            if state[index] != next as u8 {
                state[index] = next as u8;
                // SAFETY: The control is live and recipients get integer arguments.
                unsafe {
                    SendMessageW(
                        self.events.toolbar,
                        TB_SETSTATE,
                        BUTTONS[index].0 as usize,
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
            unsafe { RemoveWindowSubclass(self.owner, Some(on_owner_message), 0) };
            // SAFETY: This child was created on the current thread.
            unsafe { DestroyWindow(self.events.toolbar) };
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
    if message == WM_COMMAND
        && lparam == events.toolbar as LPARAM
        && let Some((action, _, _)) = BUTTONS
            .iter()
            .find(|(action, _, _)| *action as u16 == wparam as u16)
    {
        events.button.set(Some(*action));
        (events.repaint)();
        return 0;
    }
    if message == WM_NCDESTROY {
        events.live.set(false);
        // SAFETY: This is the subclass currently handling the message.
        unsafe { RemoveWindowSubclass(window, Some(on_owner_message), 0) };
    }
    // SAFETY: Forward unhandled messages using the original arguments.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}
