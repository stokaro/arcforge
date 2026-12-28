//! A context menu in a `MenuFlyout`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    WA_INACTIVE, WM_ACTIVATE, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEWHEEL,
    WM_NCLBUTTONDOWN, WM_NCRBUTTONDOWN, WM_POINTERDOWN, WM_RBUTTONDOWN, WM_SIZE,
};
use xaml_core::{EventRevoker, Interface};

use super::bindings::*;
use super::watch::{Watch, Watcher};
use super::{Island, Local, Xaml, pointer, text};
use crate::{MenuItem, MenuRequest};

type Done = Box<dyn FnOnce(Option<usize>)>;

struct Menu {
    island: Island,
    flyout: MenuFlyout,
    chosen: Rc<Cell<Option<usize>>>,
    dismiss: RefCell<Option<Box<dyn Fn() -> bool>>>,
    done: Cell<Option<Done>>,
    events: RefCell<Vec<EventRevoker>>,
    watch: RefCell<Option<Watch>>,
}

/// Open `request` as a WinUI menu, or give it back with the reason: open it
/// with `open_menu` of the Win32 module then.
pub fn open_menu(request: MenuRequest) -> Result<(), Box<(MenuRequest, String)>> {
    let xaml = match Xaml::of_thread() {
        Ok(xaml) => xaml,
        Err(reason) => return Err(Box::new((request, reason))),
    };
    match build(&xaml, &request) {
        Ok(menu) => {
            *menu.dismiss.borrow_mut() = request.dismiss;
            menu.done.set(Some(request.done));
            Ok(())
        }
        Err(error) => Err(Box::new((request, text(error)))),
    }
}

fn build(xaml: &Rc<Xaml>, request: &MenuRequest) -> xaml_core::Result<Rc<Menu>> {
    let owner = request.owner as HWND;
    let (x, y) = request.point;
    let chosen = Rc::new(Cell::new(None));
    let flyout = MenuFlyout::new()?;
    let mut events = Vec::new();
    let mut next = 0;
    add_items(
        &flyout.Items()?,
        &request.items,
        &mut next,
        &chosen,
        &mut events,
    )?;
    let base = flyout.cast::<IFlyoutBase>()?;
    // A menu near the bottom of the window continues below it.
    base.SetShouldConstrainToRootBounds(false)?;
    let menu = Rc::new(Menu {
        island: Island::new(
            owner,
            RECT {
                left: x,
                top: y,
                right: x + 1,
                bottom: y + 1,
            },
        )?,
        flyout,
        chosen,
        dismiss: RefCell::new(None),
        done: Cell::new(None),
        events: RefCell::default(),
        watch: RefCell::new(None),
    });
    let opening = Local::new(Rc::downgrade(&menu));
    events.push(menu.island.element.Loaded(move |_, _| {
        if let Some(menu) = opening.get().and_then(std::rc::Weak::upgrade)
            && let Err(error) = menu.open()
        {
            eprintln!("arcforge: cannot show the WinUI menu: {}", text(error));
            menu.finish(true);
        }
    })?);
    let closed = Local::new((Rc::downgrade(&menu), Rc::downgrade(xaml)));
    events.push(base.Closed(move |_, _| {
        if let Some((menu, xaml)) = closed
            .get()
            .and_then(|(menu, xaml)| Some((menu.upgrade()?, xaml.upgrade()?)))
        {
            // The click of the chosen item can come after this event. The
            // queue must not keep the menu: WinUI may end before its turn.
            let ending = Rc::downgrade(&menu);
            if let Err(reason) = xaml.later(move || {
                if let Some(menu) = ending.upgrade() {
                    menu.finish(true);
                }
            }) {
                eprintln!("arcforge: the WinUI menu did not close: {reason}");
            }
        }
    })?);
    *menu.events.borrow_mut() = events;
    let watch = Watch::start(owner, Rc::clone(&menu) as Rc<dyn Watcher>);
    if watch.is_none() {
        menu.events.borrow_mut().clear();
        return Err(xaml_core::Error::from_hresult(xaml_core::HRESULT(
            0x8000_4005_u32 as i32,
        )));
    }
    *menu.watch.borrow_mut() = watch;
    Ok(menu)
}

/// Add `items` in the numbering of `MenuItem`: a submenu's items follow it,
/// and every line counts.
pub(super) fn add_items(
    list: &xaml_collections::IVector<MenuFlyoutItemBase>,
    items: &[MenuItem],
    next: &mut usize,
    chosen: &Rc<Cell<Option<usize>>>,
    events: &mut Vec<EventRevoker>,
) -> xaml_core::Result<()> {
    for item in items {
        let index = *next;
        *next += 1;
        let line: MenuFlyoutItemBase = match item {
            MenuItem::Separator => MenuFlyoutSeparator::new()?.cast()?,
            MenuItem::Submenu {
                title,
                enabled,
                access_key,
                items,
            } => {
                let line = MenuFlyoutSubItem::new()?;
                line.SetText(title)?;
                add_items(&line.Items()?, items, next, chosen, events)?;
                prepare(&line, *enabled, *access_key)?;
                line.cast()?
            }
            MenuItem::Item {
                title,
                shortcut,
                enabled,
                checked,
                radio,
                access_key,
                // The bold default item and Shell icons are not in this
                // prototype.
                default: _,
                icon: _,
            } => {
                let line: MenuFlyoutItem = if *checked && *radio {
                    let line = RadioMenuFlyoutItem::new()?;
                    line.SetIsChecked(true)?;
                    line.cast()?
                } else if *checked {
                    let line = ToggleMenuFlyoutItem::new()?;
                    line.SetIsChecked(true)?;
                    line.cast()?
                } else {
                    MenuFlyoutItem::new()?
                };
                line.SetText(title)?;
                if let Some(shortcut) = shortcut {
                    line.SetKeyboardAcceleratorTextOverride(shortcut)?;
                }
                prepare(&line, *enabled, *access_key)?;
                let choice = Local::new(Rc::clone(chosen));
                events.push(line.Click(move |_, _| {
                    if let Some(chosen) = choice.get() {
                        chosen.set(Some(index));
                    }
                })?);
                line.cast()?
            }
        };
        list.Append(&line)?;
    }
    Ok(())
}

fn prepare(line: &impl Interface, enabled: bool, key: Option<char>) -> xaml_core::Result<()> {
    line.cast::<IControl>()?.SetIsEnabled(enabled)?;
    if let Some(key) = key {
        line.cast::<IUIElement>()?
            .SetAccessKey(&key.to_uppercase().to_string())?;
    }
    Ok(())
}

impl Menu {
    fn open(&self) -> xaml_core::Result<()> {
        self.island.focus_window();
        self.flyout
            .ShowAt(&self.island.root, Point { x: 0.0, y: 0.0 })
    }

    fn close(&self) {
        if let Ok(flyout) = self.flyout.cast::<IFlyoutBase>() {
            let _ = flyout.Hide();
        }
    }

    fn finish(self: Rc<Self>, keyboard: bool) {
        let Some(done) = self.done.take() else {
            return;
        };
        self.events.borrow_mut().clear();
        self.watch.borrow_mut().take();
        // Not into a window that is being destroyed.
        if keyboard {
            self.island.return_focus();
        }
        let chosen = self.chosen.get();
        drop(self);
        done(chosen);
    }
}

impl Watcher for Menu {
    fn message(&self, message: u32, wparam: WPARAM, _: LPARAM) -> bool {
        match message {
            // A click outside the menu only closes it, as elsewhere in
            // Windows 11.
            WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                self.close();
                true
            }
            WM_POINTERDOWN if !pointer::is_mouse(wparam) => {
                self.close();
                true
            }
            WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_SIZE => {
                self.close();
                false
            }
            WM_ACTIVATE => {
                if wparam as u32 & 0xffff == WA_INACTIVE {
                    self.close();
                }
                false
            }
            _ => false,
        }
    }

    fn end(self: Rc<Self>) {
        self.chosen.set(None);
        self.finish(false);
    }

    fn tick(&self) {
        if self
            .dismiss
            .borrow()
            .as_ref()
            .is_some_and(|dismiss| dismiss())
        {
            self.close();
        }
    }
}
