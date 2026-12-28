//! A question in a `ContentDialog`, as Notepad asks about unsaved changes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SC_CLOSE, SC_KEYMENU, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETFOCUS,
    WM_SIZE, WM_SYSCOMMAND,
};
use xaml_core::{EventRevoker, Interface};

use super::bindings::*;
use super::desktop::questions;
use super::watch::{Watch, Watcher};
use super::{Island, Local, Xaml, below_title, pointer, string, text, theme};
use crate::{Alert, Answer, OwnerWindow};

type Done = Box<dyn FnOnce(Answer)>;

struct Dialog {
    owner: HWND,
    island: Island,
    dialog: ContentDialog,
    opened: OnOpen,
    close_requested: Option<Arc<AtomicBool>>,
    /// The dialog has asked WinUI to close it.
    closing: Cell<bool>,
    done: Cell<Option<Done>>,
    events: RefCell<Vec<EventRevoker>>,
    watch: RefCell<Option<Watch>>,
}

/// Whether [`show_dialog`] can ask this. A ContentDialog has room for two
/// choices and Cancel, and no "See details". The first call starts WinUI.
pub fn can_ask(alert: &Alert) -> bool {
    alert.buttons.len() <= 2
        && alert.details.is_none()
        && (questions::current().is_some() || Xaml::of_thread().is_ok())
}

/// Ask `alert` over the ArcForge window `owner`. `done` gets the answer after
/// the dialog has closed and the window has the keyboard again. An error
/// means that nothing was shown.
///
/// Call it on the window's thread. The dialog closes as canceled when
/// `close_requested` becomes true.
pub fn show_dialog(
    owner: OwnerWindow,
    alert: &Alert,
    close_requested: Option<Arc<AtomicBool>>,
    done: impl FnOnce(Answer) + 'static,
) -> Result<(), String> {
    if let Some(window) = questions::current() {
        return window.show(owner, alert, close_requested, Box::new(done));
    }
    let xaml = Xaml::of_thread()?;
    show(&xaml, owner as HWND, alert, close_requested, Box::new(done)).map_err(text)
}

pub(super) struct OnOpen {
    _event: EventRevoker,
    pending: Rc<Cell<Option<MissingKeys>>>,
}

#[derive(Clone, Copy)]
struct MissingKeys {
    keys: [Option<char>; 3],
    started: Instant,
}

impl OnOpen {
    pub(super) fn once(event: EventRevoker) -> Self {
        Self {
            _event: event,
            pending: Rc::default(),
        }
    }

    // On the first question, WinUI can raise Opened before attaching
    // all three template parts. Retry only the missing keys on UI ticks.
    pub(super) fn retry(&self, dialog: &ContentDialog) {
        let Some(mut pending) = self.pending.take() else {
            return;
        };
        set_access_keys(dialog, &mut pending.keys);
        if pending.keys.iter().any(Option::is_some) {
            if pending.started.elapsed() < Duration::from_secs(2) {
                self.pending.set(Some(pending));
            } else {
                eprintln!("arcforge: WinUI could not assign all dialog access keys");
            }
        }
    }
}

pub(super) fn content(alert: &Alert) -> xaml_core::Result<(ContentDialog, OnOpen)> {
    let dialog = ContentDialog::new()?;
    dialog.SetTitle(&string(&alert.instruction)?)?;
    dialog
        .cast::<IContentControl>()?
        .SetContent(&string(&alert.content)?)?;
    let label = |index: usize| {
        alert
            .buttons
            .get(index)
            .map(|name| crate::dialog_label::split(name))
            .unwrap_or_default()
    };
    let (primary, first) = label(0);
    let (secondary, second) = label(1);
    let (close, cancel) = crate::dialog_label::split(&alert.cancel);
    dialog.SetPrimaryButtonText(&primary)?;
    dialog.SetSecondaryButtonText(&secondary)?;
    dialog.SetCloseButtonText(&close)?;
    dialog.SetDefaultButton(match alert.default_button {
        Some(0) => ContentDialogButton::Primary,
        Some(_) => ContentDialogButton::Secondary,
        None => ContentDialogButton::Close,
    })?;
    // A dialog opens in a layer of its own, which does not inherit the theme.
    dialog
        .cast::<IFrameworkElement>()?
        .SetRequestedTheme(theme())?;

    let pending = Rc::new(Cell::new(None));
    let missing = Local::new(Rc::clone(&pending));
    let event = dialog.Opened(move |sender, _| {
        if let (Some(dialog), Some(missing)) = (sender.as_ref(), missing.get()) {
            let mut keys = [first, second, cancel];
            set_access_keys(dialog, &mut keys);
            if keys.iter().any(Option::is_some) {
                missing.set(Some(MissingKeys {
                    keys,
                    started: Instant::now(),
                }));
            }
        }
    })?;
    Ok((
        dialog,
        OnOpen {
            _event: event,
            pending,
        },
    ))
}

/// Set the key on the real button after WinUI has applied its template.
/// Overriding the button style loses the key when the default action gets
/// the accent style. Leave the dialog usable if a future template changes.
fn set_access_keys(dialog: &ContentDialog, keys: &mut [Option<char>; 3]) {
    let Ok(root) = dialog.cast::<DependencyObject>() else {
        return;
    };
    let names = ["PrimaryButton", "SecondaryButton", "CloseButton"];
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if keys.iter().all(Option::is_none) {
            break;
        }
        if let Ok(button) = node.cast::<IButtonBase>() {
            if let Ok(name) = button
                .cast::<IFrameworkElement>()
                .and_then(|part| part.Name())
                && let Some(i) = names.iter().position(|part| *part == name)
                && let Some(key) = keys[i]
                && let Ok(element) = button.cast::<IUIElement>()
                && element.SetAccessKey(&key.to_string()).is_ok()
            {
                keys[i] = None;
            }
            continue;
        }
        for index in 0..VisualTreeHelper::GetChildrenCount(&node).unwrap_or_default() {
            if let Ok(child) = VisualTreeHelper::GetChild(&node, index) {
                pending.push(child);
            }
        }
    }
}

pub(super) fn answer(result: Option<ContentDialogResult>) -> Answer {
    match result {
        Some(ContentDialogResult::Primary) => Answer::Button(0),
        Some(ContentDialogResult::Secondary) => Answer::Button(1),
        _ => Answer::Cancel,
    }
}

fn show(
    xaml: &Rc<Xaml>,
    owner: HWND,
    alert: &Alert,
    close_requested: Option<Arc<AtomicBool>>,
    done: Done,
) -> xaml_core::Result<()> {
    let (dialog, opened) = content(alert)?;
    let shown = Rc::new(Dialog {
        owner,
        island: Island::new(owner, below_title(owner))?,
        dialog,
        opened,
        close_requested,
        closing: Cell::new(false),
        done: Cell::new(None),
        events: RefCell::default(),
        watch: RefCell::new(None),
    });
    let mut events = Vec::new();
    let opening = Local::new(Rc::downgrade(&shown));
    events.push(shown.island.element.Loaded(move |_, _| {
        if let Some(shown) = opening.get().and_then(std::rc::Weak::upgrade)
            && let Err(error) = shown.open()
        {
            shown.finish(Answer::Unavailable(text(error)), true);
        }
    })?);
    let closed = Local::new((Rc::downgrade(&shown), Rc::downgrade(xaml)));
    events.push(shown.dialog.Closed(move |_, arguments| {
        let Some((shown, xaml)) = closed
            .get()
            .and_then(|(shown, xaml)| Some((shown.upgrade()?, xaml.upgrade()?)))
        else {
            return;
        };
        let answer = answer(arguments.as_ref().and_then(|closed| closed.Result().ok()));
        // The island cannot go away while WinUI calls this handler. The
        // queue must not keep the dialog: WinUI may end before its turn.
        let ending = Rc::downgrade(&shown);
        if let Err(reason) = xaml.later(move || {
            if let Some(shown) = ending.upgrade() {
                shown.finish(answer, true);
            }
        }) {
            eprintln!("arcforge: the WinUI dialog did not close: {reason}");
        }
    })?);
    shown.done.set(Some(done));
    *shown.events.borrow_mut() = events;
    // The watch holds the dialog until `finish`.
    *shown.watch.borrow_mut() = Watch::start(owner, Rc::clone(&shown) as Rc<dyn Watcher>);
    if shown.watch.borrow().is_none() {
        shown.events.borrow_mut().clear();
        return Err(xaml_core::Error::from_hresult(xaml_core::HRESULT(
            0x8000_4005_u32 as i32,
        )));
    }
    Ok(())
}

impl Dialog {
    fn open(&self) -> xaml_core::Result<()> {
        // The dialog selects its default button only in a window that has
        // the keyboard.
        self.island.focus_window();
        let root = self.island.root.cast::<IUIElement>()?.XamlRoot()?;
        self.dialog.cast::<IUIElement>()?.SetXamlRoot(&root)?;
        // The Closed event brings the answer.
        self.dialog.ShowAsync()?;
        Ok(())
    }

    fn finish(self: Rc<Self>, answer: Answer, keyboard: bool) {
        let Some(done) = self.done.take() else {
            return;
        };
        self.events.borrow_mut().clear();
        self.watch.borrow_mut().take();
        // Not into a window that is being destroyed.
        if keyboard {
            self.island.return_focus();
        }
        drop(self);
        done(answer);
    }
}

impl Watcher for Dialog {
    fn message(&self, message: u32, wparam: WPARAM, _: LPARAM) -> bool {
        match message {
            WM_SIZE => {
                if let Err(error) = self.island.place(below_title(self.owner)) {
                    eprintln!("arcforge: cannot resize the WinUI dialog: {}", text(error));
                }
                false
            }
            // The window gets the keyboard when the user returns to it.
            WM_SETFOCUS => {
                self.island.focus_window();
                true
            }
            // The menu bar and the close box wait for the answer. Moving,
            // minimizing and maximizing the window do not.
            WM_SYSCOMMAND => {
                let command = wparam as u32 & 0xfff0;
                command == SC_CLOSE || command == SC_KEYMENU
            }
            // The menu headings are in the title row, beside the island.
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP
            | WM_MOUSEMOVE => true,
            // The mouse comes back as the messages above.
            WM_POINTERDOWN | WM_POINTERUP | WM_POINTERUPDATE => !pointer::is_mouse(wparam),
            _ => false,
        }
    }

    fn end(self: Rc<Self>) {
        self.finish(Answer::Cancel, false);
    }

    fn tick(&self) {
        self.opened.retry(&self.dialog);
        let asked = self
            .close_requested
            .as_ref()
            .is_some_and(|asked| asked.load(Ordering::Relaxed));
        if asked && !self.closing.replace(true) {
            let _ = self.dialog.Hide();
        }
    }
}
