//! A ContentDialog shares the window's XamlRoot. Keep it alive until the
//! next dispatcher tick after Closed, including when a job cancels a prompt.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use xaml_core::{EventRevoker, Interface, Result};

use super::super::bindings::*;
use super::super::{Local, dialog, string, text, theme};
use super::part;
use crate::{Alert, Answer, OwnerWindow, PasswordPrompt, PasswordReply};

type Done = Box<dyn FnOnce(Answer)>;

thread_local! {
    static CURRENT: RefCell<Option<Rc<Questions>>> = const { RefCell::new(None) };
}

pub(in crate::windows::winui) struct Questions {
    owner: OwnerWindow,
    shell: IUIElement,
    showing: RefCell<Option<Showing>>,
}

struct Showing {
    _closed: EventRevoker,
    opened: dialog::OnOpen,
    dialog: ContentDialog,
    answer: Rc<Cell<Option<Answer>>>,
    close_requested: Option<Arc<AtomicBool>>,
    done: Done,
}

impl Questions {
    pub(super) fn new(owner: OwnerWindow, shell: IUIElement) -> Rc<Self> {
        Rc::new(Self {
            owner,
            shell,
            showing: RefCell::default(),
        })
    }

    pub(super) fn during<T>(self: &Rc<Self>, update: impl FnOnce() -> T) -> T {
        let previous = CURRENT.replace(Some(Rc::clone(self)));
        self.poll();
        let value = update();
        CURRENT.set(previous);
        value
    }

    fn poll(&self) {
        let mut slot = self.showing.borrow_mut();
        let Some(showing) = slot.as_mut() else { return };
        if let Some(answer) = showing.answer.take() {
            if let Some(finished) = slot.take() {
                drop(slot);
                (finished.done)(answer);
            }
        } else if showing
            .close_requested
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Acquire))
            && showing.dialog.Hide().is_ok()
        {
            showing.close_requested = None;
        } else {
            showing.opened.retry(&showing.dialog);
        }
    }

    fn present(
        &self,
        prompt: ContentDialog,
        opened: dialog::OnOpen,
        close_requested: Option<Arc<AtomicBool>>,
        done: Done,
    ) -> Result<()> {
        // Activate returns before a new secondary window has a XamlRoot.
        // Query the live element when an actual question needs its layer.
        prompt
            .cast::<IUIElement>()?
            .SetXamlRoot(&self.shell.XamlRoot()?)?;
        let answer = Rc::new(Cell::new(None));
        let result = Local::new(Rc::clone(&answer));
        let closed = prompt.Closed(move |_, args| {
            if let Some(answer) = result.get() {
                answer.set(Some(dialog::answer(
                    args.as_ref().and_then(|event| event.Result().ok()),
                )));
            }
        })?;
        prompt.ShowAsync()?;
        self.showing.replace(Some(Showing {
            _closed: closed,
            opened,
            dialog: prompt,
            answer,
            close_requested,
            done,
        }));
        Ok(())
    }

    pub(in crate::windows::winui) fn show(
        &self,
        owner: OwnerWindow,
        alert: &Alert,
        close_requested: Option<Arc<AtomicBool>>,
        done: Done,
    ) -> std::result::Result<(), String> {
        if self.owner != owner || self.showing.borrow().is_some() {
            return Err("The archive window cannot show another question right now.".into());
        }
        let (prompt, opened) = dialog::content(alert).map_err(text)?;
        self.present(prompt, opened, close_requested, done)
            .map_err(text)
    }
}

pub(in crate::windows::winui) fn current() -> Option<Rc<Questions>> {
    CURRENT.with_borrow(Clone::clone)
}

/// An unlock question has one field. New passwords have a separate form
/// with confirmation, suggestions and mismatch feedback.
pub fn can_unlock(owner: OwnerWindow, request: &PasswordPrompt<'_>) -> bool {
    request.confirm.is_none()
        && request.new_password.is_none()
        && current().is_some_and(|window| window.owner == owner)
}

/// Present an archive password question on the active document's dispatcher.
/// The caller takes the accepted string into zeroizing storage immediately.
pub fn show_unlock(
    owner: OwnerWindow,
    request: &PasswordPrompt<'_>,
    done: impl FnOnce(PasswordReply) + 'static,
) -> std::result::Result<(), String> {
    let Some(window) =
        current().filter(|window| can_unlock(owner, request) && window.showing.borrow().is_none())
    else {
        return Err("The archive window cannot ask for a password right now.".into());
    };
    if request
        .close_requested
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Acquire))
    {
        done(PasswordReply::Cancel);
        return Ok(());
    }
    unlock(&window, request, done).map_err(text)
}

fn unlock(
    window: &Questions,
    request: &PasswordPrompt<'_>,
    done: impl FnOnce(PasswordReply) + 'static,
) -> Result<()> {
    let prompt = ContentDialog::new()?;
    prompt.SetTitle(&string(request.heading)?)?;
    prompt.SetPrimaryButtonText(request.accept)?;
    prompt.SetCloseButtonText(request.cancel)?;
    prompt.SetDefaultButton(ContentDialogButton::Primary)?;
    prompt
        .cast::<IFrameworkElement>()?
        .SetRequestedTheme(theme())?;
    let content = XamlReader::Load(include_str!("unlock.xaml"))?;
    let root = content.cast::<IFrameworkElement>()?;
    if !request.detail.is_empty() {
        let detail = part::<ITextBlock>(&root, "Detail")?;
        detail.SetText(request.detail)?;
        detail
            .cast::<IUIElement>()?
            .SetVisibility(Visibility::Visible)?;
    }
    part::<ITextBlock>(&root, "Label")?.SetText(request.field)?;
    let field = part::<IPasswordBox>(&root, "Entry")?;
    AutomationProperties::SetName(&field.cast::<DependencyObject>()?, request.field)?;
    let remember = if let Some((label, checked)) = request.remember {
        let caption = part::<ITextBlock>(&root, "Choice")?;
        caption.SetText(label)?;
        caption
            .cast::<IUIElement>()?
            .SetVisibility(Visibility::Visible)?;
        let toggle = part::<IToggleSwitch>(&root, "Remember")?;
        AutomationProperties::SetName(&toggle.cast::<DependencyObject>()?, label)?;
        toggle.SetIsOn(checked)?;
        toggle
            .cast::<IUIElement>()?
            .SetVisibility(Visibility::Visible)?;
        Some(toggle)
    } else {
        None
    };
    prompt.cast::<IContentControl>()?.SetContent(&content)?;
    let focus = Local::new(field.cast::<IUIElement>()?);
    let opened = prompt.Opened(move |_, _| {
        if let Some(field) = focus.get() {
            let _ = field.Focus(FocusState::Keyboard);
        }
    })?;
    let canceled = request.close_requested.clone();
    let closed = Box::new(move |answer| {
        let result = crate::unlock_reply(answer, canceled.as_deref(), || {
            let checked = remember
                .as_ref()
                .map(IToggleSwitch::IsOn)
                .transpose()
                .map_err(text)?;
            Ok((field.Password().map_err(text)?, checked.unwrap_or(false)))
        });
        let _ = field.SetPassword("");
        done(result);
    });
    window.present(
        prompt,
        dialog::OnOpen::once(opened),
        request.close_requested.clone(),
        closed,
    )
}
