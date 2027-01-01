//! Document alerts: an `NSAlert` of ArcForge, a sheet on the archive window
//! or modal to the application when there is no window. See
//! ../../README.md.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertStyle, NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua,
    NSAppearanceNameDarkAqua, NSApplication, NSBezelStyle, NSBorderType, NSButton, NSButtonType,
    NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSFont,
    NSModalPanelRunLoopMode, NSScrollView, NSSelectionDirection, NSTextView, NSView, NSWindow,
};
use objc2_foundation::{
    MainThreadMarker, NSDefaultRunLoopMode, NSObject, NSObjectProtocol, NSPoint, NSRect, NSRunLoop,
    NSRunLoopCommonModes, NSSize, NSString, NSTimer,
};
use raw_window_handle::RawWindowHandle;

use crate::{
    Alert, AlertButton, Appearance, DETAILS_GAP, DETAILS_ROW, DETAILS_WIDTH, alert_answer,
    alert_buttons, destructive_button, details_frame, details_text_height,
};

/// Show `alert` as a sheet on the window that holds the `parent` view, or
/// modal to the application when there is no such window, and call
/// `answer` once it ends: with the index of the chosen action, or None for
/// Cancel or OK, Escape and a close request.
pub fn show_alert(
    parent: Option<RawWindowHandle>,
    alert: Alert<'_>,
    answer: impl FnOnce(Option<usize>) + 'static,
) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("an alert requires the main thread")?;
    if alert
        .close_requested
        .as_ref()
        .is_some_and(|closed| closed.load(Ordering::Acquire))
    {
        answer(None);
        return Ok(());
    }
    let buttons = alert_buttons(alert.actions.len(), alert.dismiss_is_default);
    let shown = new_alert(mtm, alert.question, alert.detail, alert.warning);
    add_buttons(&shown, &buttons, alert.actions, alert.dismiss);
    mark_destructive(&shown, &buttons, alert.destructive);
    let details = alert
        .details
        .filter(|details| !details.trim().is_empty())
        .map(|details| Retained::into_super(details_accessory(mtm, &shown, details)));
    match parent.and_then(|parent| owning_window(mtm, parent)) {
        Some(window) => begin_sheet(
            window,
            shown,
            buttons,
            alert.close_requested,
            details,
            answer,
        ),
        None => run_app_modal(
            mtm,
            ModalAlert {
                alert: shown,
                buttons,
                close_requested: alert.close_requested,
                answer: Cell::new(Some(Box::new(answer))),
                _details: details,
            },
            alert.appearance,
        ),
    }
    Ok(())
}

/// The window whose content holds the `parent` view.
pub(super) fn owning_window(
    mtm: MainThreadMarker,
    parent: RawWindowHandle,
) -> Option<Retained<NSWindow>> {
    let RawWindowHandle::AppKit(handle) = parent else {
        return None;
    };
    NSApplication::sharedApplication(mtm)
        .windows()
        .into_iter()
        .find(|window| super::window_owns_view(window, handle.ns_view.as_ptr().cast_const()))
}

/// An alert with its message, informative text and style; the application
/// icon in each style.
pub(super) fn new_alert(
    mtm: MainThreadMarker,
    message: &str,
    informative: &str,
    warning: bool,
) -> Retained<NSAlert> {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(message));
    alert.setInformativeText(&NSString::from_str(informative));
    alert.setAlertStyle(if warning {
        NSAlertStyle::Warning
    } else {
        NSAlertStyle::Informational
    });
    alert
}

/// Add the buttons in the order from [`alert_buttons`].
pub(super) fn add_buttons(
    alert: &NSAlert,
    buttons: &[AlertButton],
    actions: &[&str],
    dismiss: &str,
) {
    for button in buttons {
        let title = match *button {
            AlertButton::Action(index) => actions[index],
            AlertButton::Dismiss => dismiss,
        };
        alert.addButtonWithTitle(&NSString::from_str(title));
    }
}

pub(super) struct ApprovalControls {
    apply: Retained<NSButton>,
    checks: Vec<Retained<NSButton>>,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants. The controls and their
    // callbacks stay on AppKit's main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ApprovalControls]
    pub(super) struct ApprovalTarget;

    // SAFETY: NSObjectProtocol has no additional requirements.
    unsafe impl NSObjectProtocol for ApprovalTarget {}

    impl ApprovalTarget {
        // SAFETY: Only the checkboxes below send this one-argument action.
        #[unsafe(method(approvalChanged:))]
        fn approval_changed(&self, _sender: &NSButton) {
            self.ivars().apply.setEnabled(self.approved());
        }
    }
);

impl ApprovalTarget {
    pub(super) fn approved(&self) -> bool {
        self.ivars()
            .checks
            .iter()
            .all(|check| check.state() == NSControlStateValueOn)
    }

    pub(super) fn install(
        alert: &NSAlert,
        buttons: &[AlertButton],
        labels: &[&str],
    ) -> Option<Retained<Self>> {
        if labels.is_empty() {
            return None;
        }
        let index = buttons
            .iter()
            .position(|button| *button == AlertButton::Action(0))?;
        let apply = alert.buttons().objectAtIndex(index);
        apply.setEnabled(false);
        let mtm = alert.mtm();
        let list = alert.accessoryView();
        let size = list
            .as_ref()
            .map_or(NSSize::new(460.0, 0.0), |view| view.frame().size);
        let extra = labels.len() as f64 * 24.0 + 8.0;
        let container = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(size.width, size.height + extra),
            ),
        );
        if let Some(view) = list {
            alert.setAccessoryView(None);
            view.setFrameOrigin(NSPoint::new(0.0, extra));
            container.addSubview(&view);
        }
        let mut checks = Vec::with_capacity(labels.len());
        for (index, label) in labels.iter().enumerate() {
            // SAFETY: No target or action until the target is initialized.
            let button = unsafe {
                NSButton::checkboxWithTitle_target_action(
                    &NSString::from_str(label),
                    None,
                    None,
                    mtm,
                )
            };
            button.setState(NSControlStateValueOff);
            let y = (labels.len() - index - 1) as f64 * 24.0;
            button.setFrame(NSRect::new(
                NSPoint::new(0.0, y),
                NSSize::new(size.width, 22.0),
            ));
            container.addSubview(&button);
            checks.push(button);
        }
        let target = Self::alloc(mtm).set_ivars(ApprovalControls { apply, checks });
        // SAFETY: NSObject's designated initializer.
        let target: Retained<Self> = unsafe { msg_send![super(target), init] };
        for check in &target.ivars().checks {
            // SAFETY: The sheet callback retains the target through dismissal.
            // The selector takes a single NSButton sender.
            unsafe {
                check.setTarget(Some(target.as_ref()));
                check.setAction(Some(sel!(approvalChanged:)));
            }
        }
        alert.setAccessoryView(Some(&container));
        Some(target)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReviewKey {
    DefaultButton,
    Next,
    Previous,
}

fn review_key(key: &str, flags: NSEventModifierFlags) -> Option<ReviewKey> {
    use NSEventModifierFlags as Flags;

    let held = flags & (Flags::Shift | Flags::Control | Flags::Option | Flags::Command);
    match key {
        "\r" | "\u{3}" if held.is_empty() => Some(ReviewKey::DefaultButton),
        "\t" if held.is_empty() => Some(ReviewKey::Next),
        "\t" | "\u{19}" if held == Flags::Shift => Some(ReviewKey::Previous),
        _ => None,
    }
}

/// Some AppKit key loops put the enclosing scroll view immediately beside
/// its text. Selecting it sends focus straight back to the same list. Only
/// in that case, continue from the scroll view in the system's key loop.
fn leave_review(text: &NSTextView, window: &NSWindow, forward: bool) {
    // SAFETY: The presented alert owns the text, scroll view and buttons
    // throughout this main-thread key event. AppKit maintains their links.
    let neighbor = unsafe {
        if forward {
            text.nextValidKeyView()
        } else {
            text.previousValidKeyView()
        }
    };
    let scroll = text.enclosingScrollView();
    let from: &NSView = match (neighbor.as_deref(), scroll.as_deref()) {
        (Some(view), Some(owner)) if std::ptr::eq(view, owner.as_ref()) => owner,
        _ => text,
    };
    if forward {
        window.selectKeyViewFollowingView(from);
    } else {
        window.selectKeyViewPrecedingView(from);
    }
}

define_class!(
    // SAFETY: NSTextView supports subclassing. This view has no custom
    // state or Drop and is initialized with initWithFrame:.
    #[unsafe(super = NSTextView)]
    #[thread_kind = MainThreadOnly]
    struct ReviewText;

    impl ReviewText {
        // SAFETY: The signature matches NSResponder's keyDown:.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let key = event.charactersIgnoringModifiers().and_then(|characters| {
                review_key(&characters.to_string(), event.modifierFlags())
            });
            match (key, self.window()) {
                (Some(ReviewKey::DefaultButton), Some(window))
                    if let Some(cell) = window.defaultButtonCell() && cell.isEnabled() =>
                {
                    // SAFETY: The sheet owns the enabled default button.
                    // A nil sender is valid. Respect a default of Cancel.
                    unsafe { cell.performClick(None) };
                }
                (Some(ReviewKey::Next), Some(window)) => leave_review(self, &window, true),
                (Some(ReviewKey::Previous), Some(window)) => leave_review(self, &window, false),
                _ => {
                    // SAFETY: NSTextView implements keyDown:. Preserve native
                    // text selection, copying, scrolling and key equivalents.
                    let _: () = unsafe { msg_send![super(self), keyDown: event] };
                }
            }
        }
    }
);

define_class!(
    // SAFETY: NSScrollView supports subclassing and the main thread owns it.
    #[unsafe(super = NSScrollView)]
    #[thread_kind = MainThreadOnly]
    struct ReviewScroll;

    impl ReviewScroll {
        // SAFETY: This override matches NSResponder's BOOL result.
        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            let scroll: &NSView = self;
            // On macOS 26, stepping back into this loop skips the list and
            // jumps straight to Cancel. Earlier loops have an intermediate
            // clip view: overriding that path would trap Shift-Tab instead.
            if let Some(window) = self.window()
                && window.keyViewSelectionDirection() == NSSelectionDirection::SelectingPrevious
                && let Some(text) = self.documentView()
                // SAFETY: The sheet owns the key views during this transition.
                && unsafe { text.previousValidKeyView() }.as_deref()
                    .is_some_and(|view| std::ptr::eq(view, scroll))
                && text.acceptsFirstResponder()
            {
                window.makeFirstResponder(Some(&text))
            } else {
                // SAFETY: NSScrollView handles every other focus change.
                unsafe { msg_send![super(self), becomeFirstResponder] }
            }
        }
    }
);

/// Scrolling text in a review accepts focus for selection and copying.
/// AppKit can otherwise consume Return and, on macOS 26, Tab (#765).
pub(super) fn review_views(
    mtm: MainThreadMarker,
    frame: NSRect,
) -> (Retained<NSScrollView>, Retained<NSTextView>) {
    let allocated = ReviewScroll::alloc(mtm).set_ivars(());
    // SAFETY: NSScrollView initializes the view. There is no additional state.
    let scroll: Retained<ReviewScroll> =
        unsafe { msg_send![super(allocated), initWithFrame: frame] };
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    let allocated = ReviewText::alloc(mtm).set_ivars(());
    // SAFETY: NSTextView initializes a default text system for this frame.
    let text: Retained<ReviewText> = unsafe { msg_send![super(allocated), initWithFrame: frame] };
    text.setEditable(false);
    text.setSelectable(true);
    text.setVerticallyResizable(true);
    text.setHorizontallyResizable(false);
    (Retained::into_super(scroll), Retained::into_super(text))
}

/// The Details disclosure of an alert (#504): a disclosure triangle titled
/// Details, closed, over the technical text in the small system font,
/// selectable and scrolling when long. AppKit's alert has no Details
/// control of its own.
struct Details {
    alert: Weak<NSAlert>,
    container: Retained<NSView>,
    triangle: Retained<NSButton>,
    title: Retained<NSButton>,
    scroll: Retained<NSScrollView>,
    text_height: f64,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants; this class has no custom
    // Drop. MainThreadOnly keeps AppKit state and callbacks on the main
    // thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Details]
    struct DetailsTarget;

    // SAFETY: NSObjectProtocol imposes no additional safety requirements.
    unsafe impl NSObjectProtocol for DetailsTarget {}

    impl DetailsTarget {
        // SAFETY: NSButton sends this action with itself as the sole
        // argument: the triangle, or the title beside it.
        #[unsafe(method(toggleDetails:))]
        fn toggle_details(&self, sender: &NSButton) {
            let triangle = &self.ivars().triangle;
            if !std::ptr::eq(sender, &**triangle) {
                triangle.setState(if triangle.state() == NSControlStateValueOn {
                    NSControlStateValueOff
                } else {
                    NSControlStateValueOn
                });
            }
            self.show(triangle.state() == NSControlStateValueOn);
        }
    }
);

impl DetailsTarget {
    /// Open or close the text, and lay the alert out around it.
    fn show(&self, open: bool) {
        let state = self.ivars();
        let (height, row) = details_frame(open, state.text_height);
        state
            .container
            .setFrameSize(NSSize::new(DETAILS_WIDTH, height));
        state.triangle.setFrameOrigin(NSPoint::new(0.0, row));
        state.title.setFrameOrigin(NSPoint::new(DETAILS_ROW, row));
        state.scroll.setHidden(!open);
        if let Some(alert) = state.alert.load() {
            alert.layout();
        }
    }
}

/// A closed Details disclosure for `details`, set as `alert`'s accessory
/// view. The returned target opens it; the caller keeps it while the alert
/// is shown, since a button does not retain its target.
fn details_accessory(
    mtm: MainThreadMarker,
    alert: &Retained<NSAlert>,
    details: &str,
) -> Retained<DetailsTarget> {
    let frame = |x: f64, y: f64, width: f64, height: f64| {
        NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
    };
    let small = NSFont::systemFontOfSize(NSFont::smallSystemFontSize());
    let text_height = details_text_height(details);
    let container = NSView::initWithFrame(
        NSView::alloc(mtm),
        frame(0.0, 0.0, DETAILS_WIDTH, DETAILS_ROW),
    );
    let triangle = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        frame(0.0, 0.0, DETAILS_ROW, DETAILS_ROW),
    );
    triangle.setButtonType(NSButtonType::PushOnPushOff);
    triangle.setBezelStyle(NSBezelStyle::Disclosure);
    triangle.setTitle(&NSString::from_str(""));
    triangle.setState(NSControlStateValueOff);
    let title = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        frame(DETAILS_ROW, 0.0, DETAILS_WIDTH - DETAILS_ROW, DETAILS_ROW),
    );
    title.setBordered(false);
    title.setTitle(&NSString::from_str("Details"));
    title.setFont(Some(&small));
    title.setAlignment(objc2_app_kit::NSTextAlignment::Left);
    let (scroll, text) = review_views(mtm, frame(0.0, 0.0, DETAILS_WIDTH, text_height));
    scroll.setBorderType(NSBorderType::BezelBorder);
    scroll.setHidden(true);
    text.setMaxSize(NSSize::new(DETAILS_WIDTH, 1_000_000.0));
    text.setTextContainerInset(NSSize::new(3.0, DETAILS_GAP / 2.0));
    text.setFont(Some(&small));
    text.setString(&NSString::from_str(details));
    super::extraction_form::accessibility_label(&text, "Details");
    super::show_scrolled_text(&scroll, &text);
    container.addSubview(&triangle);
    container.addSubview(&title);
    container.addSubview(&scroll);

    let target = DetailsTarget::alloc(mtm).set_ivars(Details {
        alert: Weak::from_retained(alert),
        container: container.clone(),
        triangle: triangle.clone(),
        title: title.clone(),
        scroll,
        text_height,
    });
    // SAFETY: NSObject's designated initializer.
    let target: Retained<DetailsTarget> = unsafe { msg_send![super(target), init] };
    let object: &AnyObject = target.as_ref();
    // SAFETY: A button does not retain its target; the caller keeps
    // `target` until the alert has ended. The selector is this class's
    // one-argument action method.
    unsafe {
        triangle.setTarget(Some(object));
        triangle.setAction(Some(sel!(toggleDetails:)));
        title.setTarget(Some(object));
        title.setAction(Some(sel!(toggleDetails:)));
        let label = NSString::from_str("Details");
        let _: () = msg_send![&*triangle, setAccessibilityLabel: &*label];
    }
    alert.setAccessoryView(Some(&container));
    alert.layout();
    target
}

/// Draw the `destructive` action's button in red, as AppKit's own alerts
/// draw Delete. `hasDestructiveAction` is new in macOS 11; an older system
/// draws the button as it is.
pub(super) fn mark_destructive(
    alert: &NSAlert,
    buttons: &[AlertButton],
    destructive: Option<usize>,
) {
    let Some(position) = destructive_button(buttons, destructive) else {
        return;
    };
    let shown = alert.buttons();
    if position < shown.count() {
        let button = shown.objectAtIndex(position);
        if button.respondsToSelector(sel!(setHasDestructiveAction:)) {
            button.setHasDestructiveAction(true);
        }
    }
}

/// The way back of a question about work that goes on.
const KEEPS_THE_WORK: &str = "Keep Writing";

/// AppKit gives Return to the first button and Escape to a button titled
/// Cancel. A Cancel added first gets only Escape, which leaves the alert
/// without a default button (#434). Give it Return, which makes it the
/// window's default button with the accent fill, and keep Escape and
/// Command-period on it with a key monitor, as the save panel's replace
/// confirmation does. The same keys belong to a way back with another name.
/// The caller removes the returned monitor when the alert ends.
fn default_cancel(alert: &NSAlert) -> Option<Retained<AnyObject>> {
    alert
        .buttons()
        .firstObject()
        .filter(|first| {
            first.keyEquivalent().to_string() == super::ESCAPE
                || first.title().to_string() == KEEPS_THE_WORK
        })
        .and_then(|cancel| {
            cancel.setKeyEquivalent(&NSString::from_str("\r"));
            super::monitor_cancel_keys(&alert.window(), &cancel)
        })
}

/// Show `alert`, whose buttons are `buttons`, as a sheet on `window`.
/// `keep`, such as the target of a Details disclosure, lives as long as the
/// sheet.
pub(super) fn begin_sheet(
    window: Retained<NSWindow>,
    alert: Retained<NSAlert>,
    buttons: Vec<AlertButton>,
    close_requested: Option<Arc<AtomicBool>>,
    keep: Option<Retained<NSObject>>,
    answer: impl FnOnce(Option<usize>) + 'static,
) {
    let mtm = window.mtm();
    let cancel_keys = Cell::new(default_cancel(&alert));
    let answer = RefCell::new(Some(answer));
    let held = alert.clone();
    let dismissal = close_requested.map(|requested| {
        super::sheet_dismissal_timer(mtm, window.clone(), alert.window(), requested)
    });
    let stop = dismissal.clone();
    let handler = RcBlock::new(move |response: isize| {
        // AppKit retains the block until it ends the sheet. Keep the alert
        // and its accessory controls alive through the response.
        let _held = &held;
        let _keep = &keep;
        if let Some(monitor) = cancel_keys.take() {
            // SAFETY: The token from the matching registration, removed
            // once: take() leaves None for any later call.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        if let Some(timer) = &stop {
            timer.invalidate();
        }
        if let Some(answer) = answer.borrow_mut().take() {
            answer(alert_answer(&buttons, response));
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&handler));
    if let Some(timer) = dismissal {
        // SAFETY: Scheduled only on the AppKit main thread in the common modes.
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
    }
}

/// Called once with the chosen action, or None.
type Answer = Box<dyn FnOnce(Option<usize>)>;

struct ModalAlert {
    alert: Retained<NSAlert>,
    buttons: Vec<AlertButton>,
    close_requested: Option<Arc<AtomicBool>>,
    /// Taken once, when the alert runs or is dismissed before it runs.
    answer: Cell<Option<Answer>>,
    /// The target of the alert's Details disclosure, if it has one, kept
    /// as long as the alert since its buttons do not retain it.
    _details: Option<Retained<NSObject>>,
}

define_class!(
    // SAFETY: NSObject has no subclass invariants. State stays on the main thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ModalAlert]
    struct ModalAlertTarget;

    impl ModalAlertTarget {
        // SAFETY: NSTimer sends this selector with itself as the sole argument.
        #[unsafe(method(runModalAlert:))]
        fn run_modal_alert(&self, _timer: &NSTimer) {
            self.run();
        }

        // SAFETY: NSTimer sends this selector with itself as the sole argument.
        #[unsafe(method(pollModalDismissal:))]
        fn poll_modal_dismissal(&self, timer: &NSTimer) {
            let state = self.ivars();
            if !state
                .close_requested
                .as_ref()
                .is_some_and(|requested| requested.load(Ordering::Acquire))
            {
                return;
            }
            // End this alert's modal loop only: another alert in front of
            // it runs a loop of its own, and this one waits for it.
            let application = NSApplication::sharedApplication(self.mtm());
            let window = state.alert.window();
            if application
                .modalWindow()
                .is_some_and(|modal| std::ptr::eq(&*modal, &*window))
            {
                timer.invalidate();
                // abortModal, not stopModal: this timer is no event of the
                // modal loop. runModal then returns NSModalResponseAbort.
                application.abortModal();
            }
        }
    }
);

impl ModalAlertTarget {
    /// Run the alert's modal loop and answer once it ends.
    fn run(&self) {
        let state = self.ivars();
        let Some(answer) = state.answer.take() else {
            return;
        };
        if state
            .close_requested
            .as_ref()
            .is_some_and(|requested| requested.load(Ordering::Acquire))
        {
            answer(None);
            return;
        }
        let cancel_keys = default_cancel(&state.alert);
        let poll = state.close_requested.is_some().then(|| {
            // SAFETY: The timer retains this target and calls its
            // one-argument NSTimer selector above. It is created and
            // scheduled on the main thread only.
            let timer = unsafe {
                NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                    0.05,
                    self,
                    sel!(pollModalDismissal:),
                    None,
                    true,
                )
            };
            // SAFETY: Scheduled on the main thread in the mode that
            // runModal's loop runs in.
            unsafe {
                NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSModalPanelRunLoopMode)
            };
            timer
        });
        let response = state.alert.runModal();
        if let Some(timer) = poll {
            timer.invalidate();
        }
        if let Some(monitor) = cancel_keys {
            // SAFETY: The token from the matching registration, removed
            // once, after the modal loop has ended.
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        answer(alert_answer(&state.buttons, response));
    }
}

/// Run `modal` as an alert modal to the application. Without a window the
/// alert follows View > Appearance itself, since there is no window to take
/// it from. The modal loop starts from the run loop once the current event
/// has been handled: never inside winit's event handler, which must not be
/// entered again, nor inside menu tracking or another modal loop.
fn run_app_modal(mtm: MainThreadMarker, modal: ModalAlert, appearance: Appearance) {
    // SAFETY: AppKit's appearance names are immutable NSString constants.
    let name = unsafe {
        match appearance {
            Appearance::System => None,
            Appearance::Light => Some(NSAppearanceNameAqua),
            Appearance::Dark => Some(NSAppearanceNameDarkAqua),
        }
    };
    if let Some(name) = name {
        modal
            .alert
            .window()
            .setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    }
    let allocated = ModalAlertTarget::alloc(mtm).set_ivars(modal);
    // SAFETY: NSObject's initializer takes no arguments and preserves the subclass.
    let target: Retained<ModalAlertTarget> = unsafe { msg_send![super(allocated), init] };
    // SAFETY: The timer retains the target until it has fired once, and
    // calls its one-argument NSTimer selector above. It is created and
    // scheduled on the main thread only.
    let timer = unsafe {
        NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
            0.0,
            &target,
            sel!(runModalAlert:),
            None,
            false,
        )
    };
    // SAFETY: Scheduled on the main thread in the default mode only.
    unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSDefaultRunLoopMode) };
}

#[cfg(test)]
mod tests {
    use super::{ReviewKey, review_key};
    use objc2_app_kit::NSEventModifierFlags as Flags;

    #[test]
    fn only_list_navigation_and_plain_return_leave_the_read_only_text() {
        use ReviewKey::{DefaultButton, Next, Previous};

        assert_eq!(review_key("\r", Flags::empty()), Some(DefaultButton));
        assert_eq!(review_key("\u{3}", Flags::NumericPad), Some(DefaultButton));
        assert_eq!(review_key("\t", Flags::CapsLock), Some(Next));
        for key in ["\t", "\u{19}"] {
            assert_eq!(review_key(key, Flags::Shift), Some(Previous));
        }
        for key in ["\r", "\u{3}", "\t", "\u{19}"] {
            for held in [Flags::Control, Flags::Option, Flags::Command] {
                assert_eq!(review_key(key, held), None);
                assert_eq!(review_key(key, held | Flags::Shift), None);
            }
        }
        assert_eq!(review_key("\r", Flags::Shift), None);
        assert_eq!(review_key("c", Flags::Command), None);
        assert_eq!(review_key("\u{1b}", Flags::empty()), None);
        assert_eq!(review_key("\u{f701}", Flags::Shift), None);
    }
}
