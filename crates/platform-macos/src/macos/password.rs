//! The archive password sheet (#49): an NSAlert whose accessory view holds
//! one or two NSSecureTextField controls, and for a new password a Show
//! Password check box, a line saying whether the fields match and a
//! Suggest Password button. A check box below offers to remember the
//! password in the keychain. See ../../README.md.

use std::cell::RefCell;
use std::sync::atomic::Ordering;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSApplication, NSButton, NSColor,
    NSControlStateValueOff, NSControlStateValueOn, NSControlTextEditingDelegate, NSFont,
    NSResponder, NSSecureTextField, NSTextField, NSTextFieldDelegate, NSView, NSWindow,
};
use objc2_foundation::{
    MainThreadMarker, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSRunLoop,
    NSRunLoopCommonModes, NSSize, NSString,
};
use raw_window_handle::RawWindowHandle;

use crate::{PasswordPrompt, PasswordReply};

/// The width of a password field, as in Keychain Access and the Finder's
/// Connect to Server sheets, and the height of a regular text field.
const FIELD_SIZE: NSSize = NSSize::new(280.0, 24.0);
/// The space between the password field and its confirmation.
const FIELD_GAP: f64 = 8.0;
/// The space above a row of buttons or check boxes.
const ROW_GAP: f64 = 8.0;
/// The space between the fields and the line below them.
const LINE_GAP: f64 = 4.0;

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

/// Set the VoiceOver label and placeholder of a field.
fn label_field(field: &NSTextField, label: &str) {
    let label = NSString::from_str(label);
    field.setUsesSingleLineMode(true);
    field.setMaximumNumberOfLines(1);
    if let Some(cell) = field.cell() {
        cell.setWraps(false);
        cell.setScrollable(true);
    }
    field.setPlaceholderString(Some(&label));
    // SAFETY: NSTextField's NSAccessibility label setter takes one NSString
    // and copies it.
    unsafe {
        let _: () = msg_send![field, setAccessibilityLabel: &*label];
    }
}

/// A single-line secure field labeled `label` for VoiceOver and as its
/// placeholder.
pub(super) fn secure_field(mtm: MainThreadMarker, label: &str) -> Retained<NSSecureTextField> {
    let field = NSSecureTextField::initWithFrame(
        NSSecureTextField::alloc(mtm),
        NSRect::new(NSPoint::ZERO, FIELD_SIZE),
    );
    label_field(&field, label);
    field
}

/// The plain field shown in a secure field's place while Show Password is
/// checked. AppKit's secure field has no reveal mode of its own.
pub(super) fn plain_field(mtm: MainThreadMarker, label: &str) -> Retained<NSTextField> {
    let field = NSTextField::initWithFrame(
        NSTextField::alloc(mtm),
        NSRect::new(NSPoint::ZERO, FIELD_SIZE),
    );
    label_field(&field, label);
    field.setHidden(true);
    field
}

/// What `field` holds now, including text still in its field editor.
pub(super) fn current_text(field: &NSTextField) -> Retained<NSString> {
    field
        .currentEditor()
        .map_or_else(|| field.stringValue(), |editor| editor.string())
}

/// What `field` holds; then discard the edit and empty the field, so the
/// control keeps no copy once the alert is released.
pub(super) fn take_text(field: &NSTextField) -> String {
    let text = current_text(field).to_string();
    field.abortEditing();
    field.setStringValue(&NSString::from_str(""));
    text
}

/// The fields and controls of a new-password sheet.
struct Aids {
    /// The password field and its confirmation, secure and plain.
    secure: [Retained<NSSecureTextField>; 2],
    plain: [Retained<NSTextField>; 2],
    reveal: Retained<NSButton>,
    indicator: Retained<NSTextField>,
    accept: Retained<NSButton>,
    matching: String,
    differing: String,
    make_suggestion: crate::MakeSuggestion,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants; this class has no custom
    // Drop. MainThreadOnly keeps AppKit state and callbacks on the main
    // thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Aids]
    struct PasswordAidsTarget;

    // SAFETY: NSObjectProtocol imposes no additional safety requirements.
    unsafe impl NSObjectProtocol for PasswordAidsTarget {}

    // SAFETY: AppKit calls this on the main thread for the four fields this
    // object is the delegate of.
    unsafe impl NSControlTextEditingDelegate for PasswordAidsTarget {
        #[unsafe(method(controlTextDidChange:))]
        fn text_changed(&self, _notification: &NSNotification) {
            self.update();
        }
    }

    // SAFETY: No NSTextFieldDelegate method is implemented beyond the
    // inherited editing delegate's.
    unsafe impl NSTextFieldDelegate for PasswordAidsTarget {}

    impl PasswordAidsTarget {
        // SAFETY: NSButton sends this action with itself as the sole
        // argument.
        #[unsafe(method(suggestPassword:))]
        fn suggest_password(&self, _sender: &NSButton) {
            let state = self.ivars();
            let filled = (state.make_suggestion)(&|text| {
                let text = NSString::from_str(text);
                for field in &state.secure {
                    field.abortEditing();
                    field.setStringValue(&text);
                }
                for field in &state.plain {
                    field.abortEditing();
                    field.setStringValue(&text);
                }
            });
            if filled {
                // A suggestion is meant to be read and written down, as
                // Safari shows its strong passwords.
                if state.reveal.state() != NSControlStateValueOn {
                    state.reveal.setState(NSControlStateValueOn);
                    self.show(true);
                }
                self.update();
            } else {
                beep();
            }
        }

        // SAFETY: NSButton sends this action with itself as the sole
        // argument.
        #[unsafe(method(revealPassword:))]
        fn reveal_password(&self, sender: &NSButton) {
            self.show(sender.state() == NSControlStateValueOn);
        }
    }
);

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    fn NSBeep();
}

/// Play the alert sound.
pub(super) fn beep() {
    // SAFETY: NSBeep takes no arguments and plays the alert sound.
    unsafe { NSBeep() };
}

/// `control` as the view it is, retained.
fn view(control: &impl AsRef<NSView>) -> Retained<NSView> {
    control.as_ref().retain()
}

impl PasswordAidsTarget {
    fn new(mtm: MainThreadMarker, aids: Aids) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(aids);
        // SAFETY: NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }

    /// The two fields' text, from whichever pair is shown.
    fn texts(&self) -> [Retained<NSString>; 2] {
        let state = self.ivars();
        if state.reveal.state() == NSControlStateValueOn {
            [current_text(&state.plain[0]), current_text(&state.plain[1])]
        } else {
            [
                current_text(&state.secure[0]),
                current_text(&state.secure[1]),
            ]
        }
    }

    /// Say whether the fields match, and let Return choose the default
    /// button only when they do.
    fn update(&self) {
        let state = self.ivars();
        let [password, confirmation] = self.texts();
        let both_empty = password.length() == 0 && confirmation.length() == 0;
        let same = password.isEqualToString(&confirmation);
        let line = if both_empty {
            ""
        } else if same {
            &state.matching
        } else {
            &state.differing
        };
        state.indicator.setStringValue(&NSString::from_str(line));
        let color = if same || both_empty {
            NSColor::secondaryLabelColor()
        } else {
            NSColor::systemRedColor()
        };
        state.indicator.setTextColor(Some(&color));
        state.accept.setEnabled(same && !both_empty);
    }

    /// Show the plain fields, or the secure ones, carrying the text and the
    /// keyboard focus across.
    fn show(&self, plain: bool) {
        let state = self.ivars();
        let window = state.secure[0].window();
        for index in 0..2 {
            let secure: &NSTextField = &state.secure[index];
            let shown: &NSTextField = &state.plain[index];
            let (from, to) = if plain {
                (secure, shown)
            } else {
                (shown, secure)
            };
            let focused = from.currentEditor().is_some();
            to.setStringValue(&current_text(from));
            from.abortEditing();
            from.setStringValue(&NSString::from_str(""));
            from.setHidden(true);
            to.setHidden(false);
            if focused && let Some(window) = &window {
                let responder: &NSResponder = to.as_ref();
                window.makeFirstResponder(Some(responder));
            }
        }
    }
}

/// Lay out `rows` top to bottom in a view `FIELD_SIZE.width` wide. Each
/// row is its views, which share its frame's height, and the space above
/// it. A view keeps its own width unless it is `stretch`ed to the row;
/// `trailing` views align to the right edge.
struct Row {
    views: Vec<(Retained<NSView>, Place)>,
    height: f64,
    gap: f64,
}

#[derive(Clone, Copy)]
enum Place {
    Stretch,
    Leading,
    Trailing,
}

fn stack(mtm: MainThreadMarker, rows: &[Row]) -> Retained<NSView> {
    let height: f64 = rows.iter().map(|row| row.height + row.gap).sum();
    let container = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::ZERO, NSSize::new(FIELD_SIZE.width, height)),
    );
    // AppKit views count from the bottom.
    let mut top = height;
    for row in rows {
        top -= row.gap + row.height;
        for (view, place) in &row.views {
            let width = view.frame().size.width;
            let frame = match place {
                Place::Stretch => NSRect::new(
                    NSPoint::new(0.0, top),
                    NSSize::new(FIELD_SIZE.width, row.height),
                ),
                Place::Leading => {
                    NSRect::new(NSPoint::new(0.0, top), NSSize::new(width, row.height))
                }
                Place::Trailing => NSRect::new(
                    NSPoint::new(FIELD_SIZE.width - width, top),
                    NSSize::new(width, row.height),
                ),
            };
            view.setFrame(frame);
            container.addSubview(view);
        }
    }
    container
}

/// A check box sized to its title.
fn checkbox(mtm: MainThreadMarker, title: &str) -> Retained<NSButton> {
    // SAFETY: No target or action; the sheet reads its state when it ends.
    let button = unsafe {
        NSButton::checkboxWithTitle_target_action(&NSString::from_str(title), None, None, mtm)
    };
    button.sizeToFit();
    button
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
    let accept = alert.addButtonWithTitle(&NSString::from_str(prompt.accept));
    let cancel = alert.addButtonWithTitle(&NSString::from_str(prompt.cancel));
    cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));

    let mut rows = Vec::new();
    let password = secure_field(mtm, prompt.field);
    let confirmation = prompt.confirm.map(|label| secure_field(mtm, label));
    // The aids need both fields; a prompt without a confirmation has none.
    let aids = prompt
        .new_password
        .zip(prompt.confirm)
        .map(|(controls, label)| {
            let plain = [plain_field(mtm, prompt.field), plain_field(mtm, label)];
            let indicator = NSTextField::labelWithString(&NSString::from_str(""), mtm);
            indicator.setFont(Some(&NSFont::systemFontOfSize(
                NSFont::smallSystemFontSize(),
            )));
            indicator.setTextColor(Some(&NSColor::secondaryLabelColor()));
            let reveal = checkbox(mtm, controls.reveal);
            // SAFETY: The target is set below, once it exists.
            let suggest = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(controls.suggest),
                    None,
                    None,
                    mtm,
                )
            };
            suggest.sizeToFit();
            (controls, plain, indicator, reveal, suggest)
        });

    let field_row = |secure: &NSSecureTextField, plain: Option<&NSTextField>, gap| Row {
        views: std::iter::once(view(secure))
            .chain(plain.map(view))
            .map(|view| (view, Place::Stretch))
            .collect(),
        height: FIELD_SIZE.height,
        gap,
    };
    let plain = aids.as_ref().map(|(_, plain, ..)| plain);
    rows.push(field_row(&password, plain.map(|plain| &*plain[0]), 0.0));
    if let Some(confirmation) = &confirmation {
        rows.push(field_row(
            confirmation,
            plain.map(|plain| &*plain[1]),
            FIELD_GAP,
        ));
    }
    if let Some((_, _, indicator, reveal, suggest)) = &aids {
        rows.push(Row {
            views: vec![(view(&**indicator), Place::Stretch)],
            height: indicator.fittingSize().height,
            gap: LINE_GAP,
        });
        rows.push(Row {
            views: vec![
                (view(&**reveal), Place::Leading),
                (view(&**suggest), Place::Trailing),
            ],
            height: reveal.frame().size.height.max(suggest.frame().size.height),
            gap: ROW_GAP,
        });
    }
    let remember = prompt.remember.map(|(title, checked)| {
        let button = checkbox(mtm, title);
        button.setState(if checked {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        button
    });
    if let Some(button) = &remember {
        rows.push(Row {
            views: vec![(view(&**button), Place::Leading)],
            height: button.frame().size.height,
            gap: ROW_GAP,
        });
    }
    let container = stack(mtm, &rows);

    // The key view loop runs through the fields shown; hidden ones are
    // skipped.
    let text_field = |field: &NSSecureTextField| -> Retained<NSTextField> {
        let field: &NSTextField = field.as_ref();
        field.retain()
    };
    let mut fields = vec![text_field(&password)];
    if let Some(confirmation) = &confirmation {
        fields.push(text_field(confirmation));
    }
    if let Some((_, plain, ..)) = &aids {
        fields.extend(plain.iter().cloned());
    }
    for (index, field) in fields.iter().enumerate() {
        let next = &fields[(index + 1) % fields.len()];
        if fields.len() > 1 {
            // SAFETY: the key view loop is unretained. Every field is
            // retained by `container`, the alert's accessory view, and by
            // the completion block below until the sheet has ended.
            unsafe { field.setNextKeyView(Some(next)) };
        }
    }

    let target = aids.map(|(controls, plain, indicator, reveal, suggest)| {
        let target = PasswordAidsTarget::new(
            mtm,
            Aids {
                secure: [
                    password.clone(),
                    confirmation.clone().expect("aids come with a confirmation"),
                ],
                plain,
                reveal: reveal.clone(),
                indicator,
                accept: accept.clone(),
                matching: controls.matching.to_owned(),
                differing: controls.differing.to_owned(),
                make_suggestion: controls.make_suggestion,
            },
        );
        let delegate = ProtocolObject::from_ref(&*target);
        let object: &AnyObject = target.as_ref();
        // SAFETY: Delegates and targets are unretained; the completion
        // block below keeps `target` alive until the sheet has ended. The
        // selectors are this class's one-argument action methods.
        unsafe {
            for field in &target.ivars().secure {
                field.setDelegate(Some(delegate));
            }
            for field in &target.ivars().plain {
                field.setDelegate(Some(delegate));
            }
            reveal.setTarget(Some(object));
            reveal.setAction(Some(sel!(revealPassword:)));
            suggest.setTarget(Some(object));
            suggest.setAction(Some(sel!(suggestPassword:)));
        }
        target.update();
        target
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
        // AppKit retains the block until it ends the sheet; the alert, its
        // fields and the aids' target stay alive through the response.
        let _held = (&held, &target);
        if let Some(timer) = &stop {
            timer.invalidate();
        }
        let accepted = response == NSAlertFirstButtonReturn;
        // Every field is emptied whatever the answer; the text comes from
        // the pair that is shown.
        let revealed = target
            .as_ref()
            .is_some_and(|target| target.ivars().reveal.state() == NSControlStateValueOn);
        let secure = (
            take_text(&password),
            confirmation.as_deref().map(|field| take_text(field)),
        );
        let shown = target.as_ref().map(|target| {
            let plain = &target.ivars().plain;
            (take_text(&plain[0]), Some(take_text(&plain[1])))
        });
        let (typed, confirmed) = match shown {
            Some(shown) if revealed => shown,
            _ => secure,
        };
        let reply = if accepted {
            PasswordReply::Typed {
                password: typed,
                confirmation: confirmed,
                remember: remember
                    .as_ref()
                    .is_some_and(|button| button.state() == NSControlStateValueOn),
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
