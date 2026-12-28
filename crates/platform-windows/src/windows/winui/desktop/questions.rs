//! A ContentDialog shares the window's XamlRoot. Keep it alive until the
//! next dispatcher tick after Closed, including when a job cancels a prompt.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use xaml_core::{EventRevoker, Interface, Result};

use super::super::bindings::*;
use super::super::{Local, dialog, text};
use crate::{Alert, Answer, OwnerWindow};

type Done = Box<dyn FnOnce(Answer)>;

thread_local! {
    static CURRENT: RefCell<Option<Rc<Questions>>> = const { RefCell::new(None) };
}

pub(in crate::windows::winui) struct Questions {
    owner: OwnerWindow,
    root: XamlRoot,
    showing: RefCell<Option<Showing>>,
}

struct Showing {
    _closed: EventRevoker,
    dialog: ContentDialog,
    answer: Rc<Cell<Option<Answer>>>,
    close_requested: Option<Arc<AtomicBool>>,
    done: Done,
}

impl Questions {
    pub(super) fn new(owner: OwnerWindow, root: XamlRoot) -> Rc<Self> {
        Rc::new(Self {
            owner,
            root,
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
        }
    }

    fn ask(
        &self,
        alert: &Alert,
        close_requested: Option<Arc<AtomicBool>>,
        done: Done,
    ) -> Result<()> {
        let prompt = dialog::content(alert)?;
        prompt.cast::<IUIElement>()?.SetXamlRoot(&self.root)?;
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
        self.ask(alert, close_requested, done).map_err(text)
    }
}

pub(in crate::windows::winui) fn current() -> Option<Rc<Questions>> {
    CURRENT.with_borrow(Clone::clone)
}
