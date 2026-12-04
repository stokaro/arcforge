//! The archive password sheet (#49): an NSAlert with one or two
//! NSSecureTextField controls as its accessory view. See ../../README.md.

use std::cell::RefCell;
use std::sync::atomic::Ordering;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{MainThreadOnly, msg_send};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSApplication, NSSecureTextField, NSView,
    NSWindow,
};
use objc2_foundation::{
    MainThreadMarker, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString,
};
use raw_window_handle::RawWindowHandle;

use crate::{PasswordPrompt, PasswordReply};

/// The width of a password field, as in Keychain Access and the Finder's
/// Connect to Server sheets, and the height of a regular text field.
const FIELD_SIZE: NSSize = NSSize::new(280.0, 24.0);
/// The space between the password field and its confirmation.
const FIELD_GAP: f64 = 8.0;

/// Show the sheet on the archive window and call `answer` once it ends.
pub fn ask_password(
    parent: RawWindowHandle,
    prompt: PasswordPrompt<'_>,
    answer: impl FnOnce(PasswordReply) + 'static,
) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("the password sheet requires the main thread")?;
    if prompt
        .close_requested
        .as_ref()
        .is_some_and(|closed| closed.load(Ordering::Acquire))
    {
        answer(PasswordReply::Cancel);
        return Ok(());
    }
    let RawWindowHandle::AppKit(handle) = parent else {
        return Err("the password sheet requires an AppKit window".into());
    };
    let window = NSApplication::sharedApplication(mtm)
        .windows()
        .into_iter()
        .find(|window| super::window_owns_view(window, handle.ns_view.as_ptr().cast_const()))
        .ok_or("could not find the archive window")?;
    present(window, prompt, answer);
    Ok(())
}

/// A single-line secure field labeled `label` for VoiceOver and as its
/// placeholder.
fn secure_field(
    mtm: MainThreadMarker,
    origin: NSPoint,
    label: &str,
) -> Retained<NSSecureTextField> {
    let field = NSSecureTextField::initWithFrame(
        NSSecureTextField::alloc(mtm),
        NSRect::new(origin, FIELD_SIZE),
    );
    let label = NSString::from_str(label);
    field.setUsesSingleLineMode(true);
    field.setMaximumNumberOfLines(1);
    if let Some(cell) = field.cell() {
        cell.setWraps(false);
        cell.setScrollable(true);
    }
    field.setPlaceholderString(Some(&label));
    // SAFETY: NSSecureTextField inherits NSTextField's NSAccessibility label
    // setter, which takes one NSString and copies it.
    unsafe {
        let _: () = msg_send![&*field, setAccessibilityLabel: &*label];
    }
    field
}

/// What `field` holds now, including text still in its field editor; then
/// discard the edit and empty the field, so the control keeps no copy once
/// the alert is released.
fn take_text(field: &NSSecureTextField) -> String {
    let text = field
        .currentEditor()
        .map_or_else(|| field.stringValue(), |editor| editor.string())
        .to_string();
    field.abortEditing();
    field.setStringValue(&NSString::from_str(""));
    text
}

fn present(
    window: Retained<NSWindow>,
    prompt: PasswordPrompt<'_>,
    answer: impl FnOnce(PasswordReply) + 'static,
) {
    let mtm = window.mtm();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(prompt.heading));
    alert.setInformativeText(&NSString::from_str(prompt.detail));
    alert.setAlertStyle(if prompt.retry {
        NSAlertStyle::Warning
    } else {
        NSAlertStyle::Informational
    });
    // The first button is the default and answers Return.
    alert.addButtonWithTitle(&NSString::from_str(prompt.accept));
    let cancel = alert.addButtonWithTitle(&NSString::from_str(prompt.cancel));
    cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));

    let rows = if prompt.confirm.is_some() { 2.0 } else { 1.0 };
    let height = FIELD_SIZE.height * rows + FIELD_GAP * (rows - 1.0);
    let container = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::ZERO, NSSize::new(FIELD_SIZE.width, height)),
    );
    // AppKit views count from the bottom, so the password field is placed
    // above its confirmation.
    let password = secure_field(
        mtm,
        NSPoint::new(0.0, height - FIELD_SIZE.height),
        prompt.field,
    );
    container.addSubview(&password);
    let confirmation = prompt.confirm.map(|label| {
        let field = secure_field(mtm, NSPoint::ZERO, label);
        container.addSubview(&field);
        // SAFETY: the key view loop is unretained. Both fields are retained
        // by `container`, the alert's accessory view, and by the completion
        // block below until the sheet has ended.
        unsafe {
            password.setNextKeyView(Some(&field));
            field.setNextKeyView(Some(&password));
        }
        field
    });
    alert.setAccessoryView(Some(&container));
    alert.layout();
    alert.window().setInitialFirstResponder(Some(&password));

    let answer = RefCell::new(Some(answer));
    let held = alert.clone();
    let dismissal = prompt.close_requested.map(|requested| {
        super::sheet_dismissal_timer(mtm, window.clone(), alert.window(), requested)
    });
    let stop = dismissal.clone();
    let handler = RcBlock::new(move |response: isize| {
        // AppKit retains the block until it ends the sheet; the alert and
        // its fields stay alive through the response.
        let _held = &held;
        if let Some(timer) = &stop {
            timer.invalidate();
        }
        let accepted = response == NSAlertFirstButtonReturn;
        // Both fields are emptied whatever the answer.
        let typed = take_text(&password);
        let confirmed = confirmation.as_deref().map(take_text);
        let reply = if accepted {
            PasswordReply::Typed {
                password: typed,
                confirmation: confirmed,
            }
        } else {
            PasswordReply::Cancel
        };
        if let Some(answer) = answer.borrow_mut().take() {
            answer(reply);
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&handler));
    if let Some(timer) = dismissal {
        // SAFETY: scheduled only on the AppKit main thread, in the common
        // modes, as the input review's timer is.
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
    }
}
