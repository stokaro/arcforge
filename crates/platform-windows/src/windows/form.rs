//! A window that shows an [`arcforge_form::Form`] with system controls.
//!
//! The window has a thread of its own, so it answers while the archive window
//! works. The archive window leaves a new form in a mailbox and posts a
//! message, and the form's thread calls `notify`. Neither waits for the
//! other, with one exception: `close` returns when the window is gone. It
//! answers the messages that the form's thread sends to the archive window
//! meanwhile, or both would wait forever.

mod contents;
mod controls;
pub(super) mod dark;
pub(super) mod dark_dialog;
mod icon_previews;
mod layout;
mod list;
mod messages;
mod password;
mod rows;
mod session;
mod steps;
#[cfg(feature = "winui")]
pub(super) use steps::dropped_files;
mod table;
#[cfg(test)]
pub(super) mod tests;

use std::num::NonZeroIsize;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use arcforge_form::{Form, FormEvent};
use raw_window_handle::{HandleError, HasWindowHandle, Win32WindowHandle, WindowHandle};
use windows_sys::Win32::Foundation::{HWND, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, IsDialogMessageW, IsWindow, MSG, MWMO_INPUTAVAILABLE,
    MsgWaitForMultipleObjectsEx, PM_NOREMOVE, PM_QS_SENDMESSAGE, PeekMessageW, PostMessageW,
    QS_SENDMESSAGE, TranslateMessage, WM_APP, WM_MOUSEMOVE,
};

use super::dialog_template::FONT_POINTS;
use crate::OwnerWindow;
use session::Session;

const SS_NOPREFIX: u32 = crate::password_dialog::SS_NOPREFIX;
const SS_CENTER: u32 = 1;
const SS_RIGHT: u32 = 2;
const SS_CENTERIMAGE: u32 = 0x200;
/// Break a word that is wider than the label, as an edit control does.
const SS_EDITCONTROL: u32 = 0x2000;

/// The mailbox has something for the window.
const WM_MAIL: u32 = WM_APP + 1;

/// How long `close` waits before it makes sure that its message got through,
/// in milliseconds. A full message queue refuses one.
const RETRY: u32 = 100;

/// A window that shows a [`Form`]. Dropping it closes the window.
pub struct FormWindow {
    link: Arc<Link>,
    thread: JoinHandle<()>,
}

/// What the archive window's thread and the form's thread share.
#[derive(Default)]
struct Link(Mutex<Mail>);

#[derive(Default)]
struct Mail {
    /// The form window while it exists.
    window: OwnerWindow,
    form: Option<Form>,
    activate: bool,
    close: bool,
    /// Show the last lines of the text below a list.
    #[cfg(feature = "native-capture")]
    detail_end: bool,
    /// A message about the contents is on its way.
    posted: bool,
    /// Why the window could not be shown or go on.
    error: Option<String>,
}

impl Link {
    fn mail(&self) -> MutexGuard<'_, Mail> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Leave something in the mailbox. Posting a message does not wait for
    /// the window, and the window cannot go away meanwhile: it takes its
    /// handle out of the mailbox first.
    fn post(&self, put: impl FnOnce(&mut Mail)) {
        let mut mail = self.mail();
        put(&mut mail);
        if mail.window != 0 && !mail.posted {
            // SAFETY: The handle names the live form window of this process.
            mail.posted = unsafe { PostMessageW(mail.window as HWND, WM_MAIL, 0, 0) } != 0;
        }
    }
}

impl FormWindow {
    /// Open a window for `form` on a thread of its own. `modal` turns the
    /// owner off while the window is open. `notify` runs on that thread and
    /// must not wait for the owner's thread.
    ///
    /// The last event is [`FormEvent::Closed`], once the window is gone and
    /// the owner is on again. It comes when the user closes the window, and
    /// when the window goes away without [`FormWindow::close`]: its owner was
    /// destroyed, or Windows could not make it. [`FormWindow::error`] then
    /// has the reason. This call itself does not wait for the window.
    pub fn open(
        owner: OwnerWindow,
        form: Form,
        modal: bool,
        notify: impl Fn(FormEvent) + Send + 'static,
    ) -> Result<Self, String> {
        Self::open_with_font(owner, form, modal, FONT_POINTS, notify)
    }

    fn open_with_font(
        owner: OwnerWindow,
        form: Form,
        modal: bool,
        points: u16,
        notify: impl Fn(FormEvent) + Send + 'static,
    ) -> Result<Self, String> {
        // SAFETY: Checks the handle that the desktop shell passed.
        if unsafe { IsWindow(owner as HWND) } == 0 {
            return Err("the archive window is unavailable".into());
        }
        let link = Arc::new(Link::default());
        let for_window = Arc::clone(&link);
        let thread = std::thread::Builder::new()
            .name("arcforge-form".into())
            .spawn(move || {
                let shown = run(owner as HWND, form, modal, points, &for_window, &notify);
                let asked = {
                    let mut mail = for_window.mail();
                    mail.error = shown.err();
                    mail.close
                };
                // Who calls `close` knows that the window is gone.
                if !asked {
                    notify(FormEvent::Closed);
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self { link, thread })
    }

    /// Show `form` in place of the one on screen. A form that the window has
    /// not shown yet is replaced.
    pub fn update(&self, form: Form) {
        self.link.post(|mail| mail.form = Some(form));
    }

    /// Bring the window to the front.
    pub fn activate(&self) {
        self.link.post(|mail| mail.activate = true);
    }

    /// Close the window. On return it is gone, its owner is on again and
    /// `notify` is not called anymore, so the owner can show its next
    /// question. A text that the user was typing is reported first;
    /// [`FormEvent::Closed`] is not.
    ///
    /// Called from `notify`, this returns at once, and the window closes
    /// when `notify` is done.
    pub fn close(&self) {
        self.link.post(|mail| mail.close = true);
        if self.thread.thread().id() == std::thread::current().id() {
            return;
        }
        let thread = self.thread.as_raw_handle();
        loop {
            // The window turns its owner on and gives it the focus, which
            // sends messages to this thread. They are answered here. Posted
            // messages and input stay in the queue.
            // SAFETY: The handle is open as long as `self.thread`. The peek
            // only dispatches sent messages.
            unsafe {
                let woken = MsgWaitForMultipleObjectsEx(
                    1,
                    &raw const thread,
                    RETRY,
                    QS_SENDMESSAGE,
                    MWMO_INPUTAVAILABLE,
                );
                if woken == WAIT_OBJECT_0 + 1 {
                    let mut message = MSG::default();
                    let sent = PM_NOREMOVE | PM_QS_SENDMESSAGE;
                    PeekMessageW(&raw mut message, null_mut(), 0, 0, sent);
                } else if woken == WAIT_TIMEOUT {
                    self.link.post(|_| {});
                } else {
                    return;
                }
            }
        }
    }

    /// Why Windows could not show the window, once [`FormEvent::Closed`]
    /// came.
    pub fn error(&self) -> Option<String> {
        self.link.mail().error.clone()
    }

    /// Show the last lines of the text below a list, for a capture of them.
    #[cfg(feature = "native-capture")]
    pub fn show_detail_end(&self) {
        self.link.post(|mail| mail.detail_end = true);
    }

    /// The window's handle while it is open, to own an alert about it.
    pub fn window(&self) -> Option<OwnerWindow> {
        Some(self.link.mail().window).filter(|&window| window != 0)
    }
}

/// For an alert or a file panel about the form.
impl HasWindowHandle for FormWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let window = self.window().and_then(NonZeroIsize::new);
        let window = window.ok_or(HandleError::Unavailable)?;
        // SAFETY: The handle named the form window a moment ago. The user can
        // close that window at any time, and user32 refuses a handle that is
        // gone. Nothing in this process reads memory through it.
        Ok(unsafe { WindowHandle::borrow_raw(Win32WindowHandle::new(window).into()) })
    }
}

impl Drop for FormWindow {
    fn drop(&mut self) {
        self.close();
    }
}

/// Show the window and handle its messages until it is gone.
fn run(
    owner: HWND,
    form: Form,
    modal: bool,
    points: u16,
    link: &Link,
    notify: &dyn Fn(FormEvent),
) -> Result<(), String> {
    let session = Session::new(owner, form, link, notify);
    session.open(modal, points)?;
    let mut message = MSG::default();
    loop {
        // SAFETY: `message` receives the next message of this thread. The
        // window is this thread's and may be gone, which user32 notices.
        unsafe {
            if GetMessageW(&raw mut message, null_mut(), 0, 0) <= 0 {
                break;
            }
            if !session.key(&message) && IsDialogMessageW(session.dialog(), &raw const message) == 0
            {
                TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
        }
        session.follow_focus();
        if message.message == WM_MOUSEMOVE {
            session.follow_pointer();
        }
    }
    session.failure()
}
