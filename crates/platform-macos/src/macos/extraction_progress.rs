//! Document-modal extraction progress, driven by the current workspace job.

use std::cell::Cell;

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::{msg_send, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSButton, NSColor, NSFont, NSLineBreakMode, NSPanel, NSProgressIndicator,
    NSTextField, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::NSString;

use super::ShellTarget;
use super::filename_review::{button, label, rect, set_label};
use crate::{Command, ExtractionProgressForm};

const WIDTH: f64 = 516.0;
const HEIGHT: f64 = 241.0;
const INSET: f64 = 20.0;
const BODY: f64 = WIDTH - 2.0 * INSET;

pub(super) struct ProgressSheet {
    panel: Retained<NSPanel>,
    serial: Cell<Option<u64>>,
    heading: Retained<NSTextField>,
    destination: Retained<NSTextField>,
    phase: Retained<NSTextField>,
    bar: Retained<NSProgressIndicator>,
    counts: Retained<NSTextField>,
    item: Retained<NSTextField>,
    notice: Retained<NSTextField>,
    cancel: Retained<NSButton>,
    background: Retained<NSButton>,
}

impl ProgressSheet {
    pub(super) fn new(target: &ShellTarget) -> Self {
        let mtm = target.mtm();
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect(0.0, 0.0, WIDTH, HEIGHT),
            NSWindowStyleMask::Titled | NSWindowStyleMask::DocModalWindow,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: The shell retains its panel until document teardown.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setTitle(&NSString::from_str("Extract"));
        let content = panel.contentView().expect("a sheet has a content view");
        let heading = label(&content, mtm, "", rect(INSET, 201.0, BODY, 24.0));
        heading.setFont(Some(&NSFont::boldSystemFontOfSize(17.0)));
        let destination = label(&content, mtm, "", rect(INSET, 177.0, BODY, 17.0));
        if let Some(cell) = destination.cell() {
            cell.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        }
        let phase = label(&content, mtm, "", rect(INSET, 150.0, BODY, 17.0));
        let bar = NSProgressIndicator::initWithFrame(
            NSProgressIndicator::alloc(mtm),
            rect(INSET, 125.0, BODY, 16.0),
        );
        bar.setIndeterminate(true);
        bar.setMaxValue(1000.0);
        let accessibility_label = NSString::from_str("Extraction progress");
        // SAFETY: NSProgressIndicator implements AppKit's label setter.
        unsafe {
            let _: () = msg_send![&*bar, setAccessibilityLabel: &*accessibility_label];
        }
        content.addSubview(&bar);
        let counts = label(&content, mtm, "", rect(INSET, 101.0, BODY, 17.0));
        counts.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let item = label(&content, mtm, "", rect(INSET, 81.0, BODY, 17.0));
        if let Some(cell) = item.cell() {
            cell.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        }
        let notice = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
        notice.setFrame(rect(INSET, 43.0, BODY, 30.0));
        notice.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        notice.setTextColor(Some(&NSColor::secondaryLabelColor()));
        content.addSubview(&notice);
        let background = button(
            &content,
            target,
            "Continue in Background",
            rect(WIDTH - 348.0, 12.0, 181.0, 28.0),
            sel!(extractionProgressButton:),
        );
        let cancel = button(
            &content,
            target,
            "Cancel Extraction",
            rect(WIDTH - 159.0, 12.0, 139.0, 28.0),
            sel!(extractionProgressButton:),
        );
        cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
        panel.setInitialFirstResponder(Some(&cancel));
        panel.recalculateKeyViewLoop();

        Self {
            panel,
            serial: Cell::new(None),
            heading,
            destination,
            phase,
            bar,
            counts,
            item,
            notice,
            cancel,
            background,
        }
    }

    pub(super) fn update(&self, parent: &NSWindow, form: ExtractionProgressForm<'_>) {
        let opening = self.panel.sheetParent().is_none();
        if opening && parent.attachedSheet().is_some() {
            return;
        }
        self.serial.set(Some(form.serial));
        set_label(&self.heading, form.heading);
        set_label(&self.destination, form.destination);
        set_label(&self.phase, form.phase);
        set_label(&self.counts, form.counts.unwrap_or_default());
        set_label(&self.item, form.item.unwrap_or_default());
        set_label(&self.notice, form.notice);
        self.cancel.setEnabled(form.can_cancel);
        self.background.setHidden(!form.can_background);
        self.background.setEnabled(form.can_background);
        let changed_mode = self.bar.isIndeterminate() != form.fraction.is_none();
        if let Some(value) = form.fraction {
            if changed_mode {
                // SAFETY: A nil sender is valid for this AppKit control action.
                unsafe { self.bar.stopAnimation(None) };
                self.bar.setIndeterminate(false);
            }
            self.bar.setDoubleValue(f64::from(value));
        } else if changed_mode {
            self.bar.setIndeterminate(true);
        }
        if opening {
            parent.beginSheet_completionHandler(&self.panel, None);
        }
        if form.fraction.is_none() && (opening || changed_mode) {
            // SAFETY: A nil sender is valid for this AppKit control action.
            unsafe { self.bar.startAnimation(None) };
        }
    }

    pub(super) fn dismiss(&self) {
        self.serial.set(None);
        if let Some(parent) = self.panel.sheetParent() {
            // SAFETY: A nil sender is valid for this AppKit control action.
            unsafe { self.bar.stopAnimation(None) };
            parent.endSheet(&self.panel);
            self.panel.orderOut(None);
        }
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn window_numbers(&self) -> Option<(isize, isize)> {
        self.is_visible().then_some(())?;
        Some((
            self.panel.windowNumber(),
            self.panel.sheetParent()?.windowNumber(),
        ))
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_cancel(&self, window: isize) -> bool {
        self.capture_button(window, &self.cancel)
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_background(&self, window: isize) -> bool {
        self.capture_button(window, &self.background)
    }

    #[cfg(feature = "native-capture")]
    fn capture_button(&self, window: isize, button: &NSButton) -> bool {
        if self.window_numbers().is_none_or(|(id, _)| id != window)
            || button.isHidden()
            || !button.isEnabled()
        {
            return false;
        }
        // SAFETY: A nil sender is valid for this AppKit control action.
        unsafe { button.performClick(None) };
        true
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn owns_window(&self, window: &NSWindow) -> bool {
        std::ptr::eq(&**self.panel, window)
    }

    pub(super) fn is_visible(&self) -> bool {
        self.panel.sheetParent().is_some()
    }

    pub(super) fn is_key(&self) -> bool {
        self.panel.isKeyWindow()
    }

    pub(super) fn cancel_command(&self) -> Option<Command> {
        self.pressed(&self.cancel)
    }

    pub(super) fn pressed(&self, sender: &NSButton) -> Option<Command> {
        let serial = self.serial.get()?;
        if !self.is_visible() || !sender.isEnabled() {
            return None;
        }
        let action = if std::ptr::eq(sender, &*self.cancel) {
            Command::CancelExtractionProgress(serial)
        } else if std::ptr::eq(sender, &*self.background) {
            Command::BackgroundExtractionProgress(serial)
        } else {
            return None;
        };
        self.cancel.setEnabled(false);
        self.background.setEnabled(false);
        Some(action)
    }
}
