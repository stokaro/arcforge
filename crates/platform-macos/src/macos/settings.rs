use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSBackingStoreType, NSButton, NSControlStateValueOff, NSControlStateValueOn, NSFont,
    NSModalResponseCancel, NSPanel, NSPopUpButton, NSTextField, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::extraction_form::accessibility_label;
use super::{InputReview, ShellTarget, present_input_review};

pub(super) struct SettingsPanel {
    panel: Retained<NSPanel>,
    options: Retained<NSPopUpButton>,
    recovery: Retained<NSButton>,
    review: Retained<NSButton>,
    reset: Retained<NSButton>,
    saved: Cell<Option<(u64, usize, bool)>>,
}

impl SettingsPanel {
    pub(super) fn new(target: &ShellTarget, owner: &NSWindow, codecs: &[&str]) -> Self {
        let mtm = target.mtm();
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect(0.0, 0.0, 540.0, 226.0),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: SettingsPanel retains this window through every close/reopen.
        unsafe { panel.setReleasedWhenClosed(false) };
        // SAFETY: The workspace NSWindow implements NSAppearanceCustomization.
        unsafe { panel.setAppearanceSource(Some(owner)) };
        panel.setTitle(&NSString::from_str("ArcForge Settings"));
        panel.setHidesOnDeactivate(false);
        panel.center();
        let content = panel
            .contentView()
            .expect("a titled panel has a content view");

        let label =
            NSTextField::labelWithString(&NSString::from_str("Archive filename fallback"), mtm);
        label.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
        place(&content, &label, 24.0, 182.0, 492.0, 20.0);
        let detail = NSTextField::wrappingLabelWithString(
            &NSString::from_str(
                "Choose a fallback for legacy ZIP filenames. Review the resulting names before applying. This does not rewrite the archive.",
            ),
            mtm,
        );
        place(&content, &detail, 24.0, 137.0, 492.0, 39.0);

        let options = NSPopUpButton::initWithFrame_pullsDown(
            NSPopUpButton::alloc(mtm),
            rect(24.0, 105.0, 306.0, 25.0),
            false,
        );
        accessibility_label(&options, "Archive filename fallback");
        options.addItemWithTitle(&NSString::from_str("Automatic (use filename evidence)"));
        for label in codecs {
            options.addItemWithTitle(&NSString::from_str(label));
        }
        // SAFETY: The shell retains the target. Each selector takes one NSControl sender.
        let (recovery, review, commands, reset) = unsafe {
            options.setTarget(Some(target));
            options.setAction(Some(sel!(settingsDraftChanged:)));
            (
                NSButton::checkboxWithTitle_target_action(
                    &NSString::from_str("Recovery: ignore filename metadata"),
                    None,
                    None,
                    mtm,
                ),
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str("Review…"),
                    Some(target),
                    Some(sel!(reviewSettingsFallback:)),
                    mtm,
                ),
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str("Command Availability…"),
                    Some(target),
                    Some(sel!(showSettingsCommands:)),
                    mtm,
                ),
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str("Reset Workspace Settings…"),
                    Some(target),
                    Some(sel!(resetWorkspaceSettings:)),
                    mtm,
                ),
            )
        };
        content.addSubview(&options);
        place(&content, &review, 340.0, 105.0, 88.0, 25.0);
        place(&content, &recovery, 24.0, 74.0, 492.0, 22.0);
        place(&content, &commands, 24.0, 24.0, 174.0, 24.0);
        place(&content, &reset, 216.0, 24.0, 208.0, 24.0);
        panel.setInitialFirstResponder(Some(&options));
        panel.recalculateKeyViewLoop();

        Self {
            panel,
            options,
            recovery,
            review,
            reset,
            saved: Cell::new(None),
        }
    }

    pub(super) fn show(&self, generation: u64, option: usize, recovery: bool, enabled: bool) {
        if !self.panel.isVisible() {
            self.saved.set(None);
        }
        self.update(generation, option, recovery, enabled, true);
        self.panel.makeKeyAndOrderFront(None);
    }

    pub(super) fn update(
        &self,
        generation: u64,
        option: usize,
        recovery: bool,
        enabled: bool,
        can_reset: bool,
    ) {
        let saved = Some((generation, option, recovery));
        if self.saved.replace(saved) != saved {
            self.options.selectItemAtIndex(option as isize);
            self.recovery.setState(if recovery {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }
        self.options.setEnabled(enabled);
        self.review.setEnabled(enabled);
        self.reset.setEnabled(can_reset);
        self.update_recovery();
    }

    pub(super) fn update_recovery(&self) {
        self.recovery
            .setEnabled(self.options.isEnabled() && self.options.indexOfSelectedItem() > 0);
        if self.options.indexOfSelectedItem() == 0 {
            self.recovery.setState(NSControlStateValueOff);
        }
    }

    pub(super) fn draft(&self) -> Option<(u64, usize, bool)> {
        if !self.review.isEnabled() {
            return None;
        }
        let option = usize::try_from(self.options.indexOfSelectedItem()).ok()?;
        Some((
            self.saved.get()?.0,
            option,
            option > 0 && self.recovery.state() == NSControlStateValueOn,
        ))
    }

    pub(super) fn close_if_key(&self) -> bool {
        if let Some(sheet) = self.panel.attachedSheet()
            && sheet.isKeyWindow()
        {
            self.panel
                .endSheet_returnCode(&sheet, NSModalResponseCancel);
            return true;
        }
        let is_key = self.panel.isKeyWindow();
        if is_key {
            self.hide();
        }
        is_key
    }

    pub(super) fn is_visible(&self) -> bool {
        self.panel.isVisible()
    }

    pub(super) fn hide(&self) {
        self.panel.orderOut(None);
    }

    pub(super) fn show_commands(&self, entries: &str) {
        self.show_review(
            InputReview {
                    heading: "Command Availability",
                    summary: "ArcForge shares these commands between the application and the command line.",
                    entries,
                    actions: &[],
                    dismiss: "Done",
                    cancel_is_default: true,
                    warning: false,
                    close_requested: None,
            },
            |_| {},
        );
    }

    pub(super) fn show_review(
        &self,
        review: InputReview<'_>,
        answer: impl FnOnce(Option<usize>) + 'static,
    ) {
        if self.panel.isVisible() && self.panel.attachedSheet().is_none() {
            present_input_review(self.panel.clone().into_super(), review, answer);
        }
    }
}

impl Drop for SettingsPanel {
    fn drop(&mut self) {
        self.panel.close();
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

fn place(parent: &NSView, view: &NSView, x: f64, y: f64, width: f64, height: f64) {
    view.setFrame(rect(x, y, width, height));
    parent.addSubview(view);
}
