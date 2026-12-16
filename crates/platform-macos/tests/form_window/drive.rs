//! Uses a form window as a person does, through its AppKit views.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use arcforge_form::{Form, FormEvent};
use arcforge_platform_macos::FormWindow;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{DowncastTarget, Message};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSControl, NSEvent, NSEventModifierFlags, NSEventType,
    NSSearchField, NSTableView, NSText, NSTextField, NSTextInputClient, NSTextView, NSView,
    NSWindow,
};
use objc2_foundation::{NSDate, NSIndexSet, NSNotFound, NSPoint, NSRange, NSRunLoop, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// A window that was never put on screen, and the events it sent.
pub(crate) struct Driven {
    pub(crate) form: Rc<FormWindow>,
    pub(crate) window: Retained<NSWindow>,
    events: Rc<RefCell<Vec<FormEvent>>>,
    /// How many texts the window has reported.
    pub(crate) edits: Rc<Cell<u64>>,
}

impl Driven {
    pub(crate) fn new(form: Form) -> Self {
        Self::answered(form, |_, _| {})
    }

    /// A window whose workspace is `answer`.
    pub(crate) fn answered(
        contents: Form,
        answer: impl Fn(&FormWindow, &FormEvent) + 'static,
    ) -> Self {
        let events = Rc::new(RefCell::new(Vec::new()));
        let sent = events.clone();
        let edits = Rc::new(Cell::new(0));
        let reported = edits.clone();
        let form = Rc::new_cyclic(|itself: &Weak<FormWindow>| {
            let itself = itself.clone();
            FormWindow::prepare(None, "", contents, move |event| {
                if matches!(event, FormEvent::Edit { .. }) {
                    reported.set(reported.get() + 1);
                }
                sent.borrow_mut().push(event.clone());
                if let Some(form) = itself.upgrade() {
                    answer(&form, &event);
                }
            })
            .expect("a form window")
        });
        let window = window(&form);
        window.layoutIfNeeded();
        let driven = Self {
            form,
            window,
            events,
            edits,
        };
        assert_eq!(driven.events(), [], "opening is not an event");
        assert!(!driven.form.is_visible(), "the window must stay hidden");
        driven
    }

    /// Answer with `form` after every event so far.
    pub(crate) fn update(&self, form: Form) {
        self.answer(form, self.edits.get());
    }

    /// Answer with a form from after `edits` texts.
    pub(crate) fn answer(&self, form: Form, edits: u64) {
        self.form.update(Form { edits, ..form });
    }

    /// The events since the last call.
    pub(crate) fn events(&self) -> Vec<FormEvent> {
        self.events.take()
    }

    /// Pump the main run loop until the form reports a deferred event.
    pub(crate) fn deferred_events(&self) -> Vec<FormEvent> {
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.events.borrow().is_empty() && Instant::now() < deadline {
            run_loop_turn();
        }
        self.events()
    }

    /// The view with the accessibility identifier `name`.
    pub(crate) fn view<T: DowncastTarget + Message>(&self, name: &str) -> Retained<T> {
        self.find(name)
            .unwrap_or_else(|| panic!("no view is named {name}"))
            .downcast::<T>()
            .unwrap_or_else(|view| panic!("{name} is a {view:?}"))
    }

    pub(crate) fn find(&self, name: &str) -> Option<Retained<NSView>> {
        find(&self.window.contentView().expect("a content view"), name)
    }

    pub(crate) fn click(&self, name: &str) {
        // SAFETY: nil is a valid sender.
        unsafe { self.view::<NSButton>(name).performClick(None) };
    }

    /// Type in the search field in place of its text.
    pub(crate) fn search(&self, query: &str) {
        search(&self.view::<NSSearchField>("search"), query);
    }

    /// Select a row of a table, as a click does.
    pub(crate) fn select(&self, name: &str, row: usize) {
        self.view::<NSTableView>(name)
            .selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(row), false);
    }

    /// Put the keyboard in a control.
    pub(crate) fn focus(&self, name: &str) {
        let view = self.view::<NSView>(name);
        assert!(self.window.makeFirstResponder(Some(&view)), "{name}");
    }

    /// The text being edited in the control with the keyboard.
    pub(crate) fn editor(&self) -> Retained<NSText> {
        self.window
            .firstResponder()
            .and_then(|responder| responder.downcast::<NSText>().ok())
            .expect("a text has the keyboard")
    }

    /// Type `text` at the cursor.
    pub(crate) fn type_text(&self, text: &str) {
        // SAFETY: insertText: takes a string. The field editor then
        // reports the change to its field, as for a key.
        unsafe {
            let editor = self.editor();
            let _: () = objc2::msg_send![&*editor, insertText: &*NSString::from_str(text)];
        }
    }

    /// Show `text` as the unfinished text of an input method, in place of
    /// the one before it.
    pub(crate) fn compose(&self, text: &str) {
        let editor = self.editor().downcast::<NSTextView>().unwrap();
        let end = NSRange::new(text.encode_utf16().count(), 0);
        // SAFETY: The text is a string, as the method documents.
        unsafe {
            editor.setMarkedText_selectedRange_replacementRange(
                &NSString::from_str(text),
                end,
                NSRange::new(NSNotFound as usize, 0),
            )
        };
    }

    pub(crate) fn composes(&self) -> bool {
        let editor = self.editor().downcast::<NSTextView>().unwrap();
        editor.hasMarkedText()
    }

    /// Send a command to the text with the keyboard, as AppKit's key
    /// bindings do.
    pub(crate) fn command(&self, command: Sel) {
        // SAFETY: doCommandBySelector: takes a selector.
        unsafe {
            let editor = self.editor();
            let _: () = objc2::msg_send![&*editor, doCommandBySelector: command];
        }
    }

    /// Give a key press to this window's first responder. It goes to no
    /// other window or application.
    pub(crate) fn key(&self, characters: &str, code: u16) {
        self.window.sendEvent(&key(
            &self.window,
            characters,
            code,
            NSEventModifierFlags::empty(),
        ));
    }

    /// Ask this window for its meaning of Command and a key.
    pub(crate) fn shortcut(&self, characters: &str) -> bool {
        self.window.performKeyEquivalent(&key(
            &self.window,
            characters,
            0,
            NSEventModifierFlags::Command,
        ))
    }

    pub(crate) fn value(&self, name: &str) -> String {
        self.view::<NSControl>(name).stringValue().to_string()
    }
}

/// The window behind the handle that alerts get.
pub(crate) fn window(form: &FormWindow) -> Retained<NSWindow> {
    let handle = form.window_handle().expect("a form window has a view");
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        panic!("not an AppKit handle");
    };
    // SAFETY: The handle borrows the window's live content view.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    view.window().expect("the view is in the window")
}

pub(crate) fn sheet(mtm: objc2::MainThreadMarker, window: &NSWindow) -> Retained<NSWindow> {
    // With a hidden owner, AppKit may not publish attachedSheet on the
    // parent. The child still identifies its own sheet parent.
    objc2_app_kit::NSApplication::sharedApplication(mtm)
        .windows()
        .into_iter()
        .find(|child| {
            child
                .sheetParent()
                .is_some_and(|parent| std::ptr::eq(&*parent, window))
        })
        .expect("the owner's sheet")
}

pub(crate) fn find(root: &NSView, name: &str) -> Option<Retained<NSView>> {
    root.subviews().iter().find_map(|view| {
        let named = view
            .accessibilityIdentifier()
            .is_some_and(|identifier| identifier.to_string() == name);
        if named { Some(view) } else { find(&view, name) }
    })
}

/// The texts on screen that nobody can edit.
pub(crate) fn labels(root: &NSView) -> Vec<String> {
    let mut found = Vec::new();
    for view in root.subviews() {
        if let Some(label) = view.downcast_ref::<NSTextField>()
            && !label.isEditable()
            && !view.isHiddenOrHasHiddenAncestor()
        {
            found.push(label.stringValue().to_string());
        }
        found.extend(labels(&view));
    }
    found
}

pub(crate) fn search(field: &NSSearchField, query: &str) {
    field.setStringValue(&NSString::from_str(query));
    send(field);
}

/// Make `control` send its action.
pub(crate) fn send(control: &NSControl) {
    // SAFETY: The control sends its own action to its own target.
    unsafe { control.sendAction_to(control.action(), control.target().as_deref()) };
}

/// Let timers and delayed messages run.
pub(crate) fn wait() {
    for _ in 0..5 {
        run_loop_turn();
    }
}

fn run_loop_turn() {
    NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
}

pub(crate) fn key(
    window: &NSWindow,
    characters: &str,
    code: u16,
    modifiers: NSEventModifierFlags,
) -> Retained<NSEvent> {
    let characters = NSString::from_str(characters);
    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        NSEventType::KeyDown,
        NSPoint::new(0.0, 0.0),
        modifiers,
        0.0,
        window.windowNumber(),
        None,
        &characters,
        &characters,
        false,
        code,
    )
    .expect("a key event")
}

/// A pointer that tells two AppKit objects apart.
pub(crate) fn address(object: &AnyObject) -> *const AnyObject {
    object
}
