//! The two fields for a new password on a page.
//!
//! The text stays in the system's secure fields. The window reports it only
//! once both fields have the same, in a type that is wiped when it is
//! dropped. The fields outlive their page, so nothing has to keep a copy
//! while the user looks at another one.

use std::cell::RefCell;

use arcforge_form::{NewPassword, PasswordEntry};
use objc2::rc::Retained;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSColor, NSControl, NSControlStateValueOff, NSControlStateValueOn,
    NSFont, NSResponder, NSSecureTextField, NSTextField, NSView,
};

use super::super::password::{current_text, plain_field, secure_field, take_text};
use super::host::FormHost;
use super::page::place;
use super::{rect, tag_of, text, view};

const FIELD_HEIGHT: f64 = 22.0;
const FIELD_GAP: f64 = 8.0;
const LINE_GAP: f64 = 4.0;

pub(super) struct PasswordPane {
    pub(super) key: u16,
    /// The password and its repetition, hidden and readable.
    secure: [Retained<NSSecureTextField>; 2],
    plain: [Retained<NSTextField>; 2],
    line: Retained<NSTextField>,
    reveal: Retained<NSButton>,
    suggest: Retained<NSButton>,
    fields: RefCell<NewPassword>,
}

impl PasswordPane {
    pub(super) fn new(host: &FormHost, key: u16, fields: &NewPassword) -> Self {
        let mtm = host.mtm();
        let names = [&fields.field, &fields.repeat];
        let secure = names.map(|name| secure_field(mtm, name));
        let plain = names.map(|name| plain_field(mtm, name));
        for (index, (secure, plain)) in secure.iter().zip(&plain).enumerate() {
            let secure: &NSTextField = secure;
            for (field, kind) in [(secure, "secure"), (plain, "plain")] {
                field.setTag(tag_of(key));
                let name = format!("row.{key}.{kind}.{index}");
                field.setAccessibilityIdentifier(Some(&text(&name)));
                host.follow_text(field);
            }
        }
        let line = NSTextField::labelWithString(&text(""), mtm);
        line.setFont(Some(&NSFont::systemFontOfSize(
            NSFont::smallSystemFontSize(),
        )));
        // SAFETY: The host outlives the window's use of both buttons, which
        // hold it weakly, and each action takes one NSButton sender.
        let (reveal, suggest) = unsafe {
            (
                NSButton::checkboxWithTitle_target_action(
                    &text(&fields.reveal),
                    Some(host),
                    Some(sel!(formReveal:)),
                    mtm,
                ),
                NSButton::buttonWithTitle_target_action(
                    &text(&fields.suggest),
                    Some(host),
                    Some(sel!(formSuggest:)),
                    mtm,
                ),
            )
        };
        for (button, name) in [(&reveal, "reveal"), (&suggest, "suggest")] {
            button.setTag(tag_of(key));
            button.setAccessibilityIdentifier(Some(&text(&format!("row.{key}.{name}"))));
        }
        let pane = Self {
            key,
            secure,
            plain,
            line,
            reveal,
            suggest,
            fields: RefCell::new(fields.clone()),
        };
        if let Some(secret) = fields.entered.make() {
            let value = text(secret.text());
            for field in &pane.secure {
                field.setStringValue(&value);
            }
            pane.entry();
        }
        pane
    }

    fn is_revealed(&self) -> bool {
        self.reveal.state() == NSControlStateValueOn
    }

    fn shown(&self) -> [&NSTextField; 2] {
        if self.is_revealed() {
            [&self.plain[0], &self.plain[1]]
        } else {
            [&self.secure[0], &self.secure[1]]
        }
    }

    /// Whether the user types in one of these fields.
    pub(super) fn owns(&self, field: &NSTextField) -> bool {
        self.shown()
            .into_iter()
            .any(|own| std::ptr::eq::<NSTextField>(own, field))
    }

    /// What both fields have now, which the line under them says too.
    pub(super) fn entry(&self) -> PasswordEntry {
        let [password, repetition] = self.shown().map(|field| current_text(field).to_string());
        let entry = PasswordEntry::of(password, repetition);
        let fields = self.fields.borrow();
        self.line.setStringValue(&text(entry.line(&fields)));
        let color = match entry {
            PasswordEntry::Differs => NSColor::systemRedColor(),
            _ => NSColor::secondaryLabelColor(),
        };
        self.line.setTextColor(Some(&color));
        entry
    }

    pub(super) fn apply(&self, fields: &NewPassword, enabled: bool) {
        self.fields.replace(fields.clone());
        let secure = self.secure.iter().map(|field| -> &NSControl { field });
        let plain = self.plain.iter().map(|field| -> &NSControl { field });
        let buttons = [&self.reveal, &self.suggest].map(|button| -> &NSControl { button });
        for control in secure.chain(plain).chain(buttons) {
            if control.isEnabled() != enabled {
                control.setEnabled(enabled);
            }
        }
    }

    /// Show what is typed, or hide it, and keep the keyboard where it is.
    pub(super) fn reveal(&self) {
        let plain = self.is_revealed();
        for (secure, readable) in self.secure.iter().zip(&self.plain) {
            let secure: &NSTextField = secure;
            let (from, to) = if plain {
                (secure, &**readable)
            } else {
                (&**readable, secure)
            };
            if from.isHidden() {
                continue;
            }
            let focused = from.currentEditor().is_some();
            to.setStringValue(&current_text(from));
            take_text(from);
            from.setHidden(true);
            to.setHidden(false);
            if focused && let Some(window) = to.window() {
                let responder: &NSResponder = to.as_ref();
                window.makeFirstResponder(Some(responder));
            }
        }
    }

    /// Fill both fields with a suggestion and show it: it is there to be
    /// written down. False when the system has no random numbers.
    pub(super) fn suggest(&self) -> bool {
        let suggestion = self.fields.borrow().suggestion.clone();
        let Some(secret) = suggestion.make() else {
            return false;
        };
        if !self.is_revealed() {
            self.reveal.setState(NSControlStateValueOn);
            self.reveal();
        }
        let value = text(secret.text());
        for field in &self.plain {
            field.abortEditing();
            field.setStringValue(&value);
        }
        true
    }

    /// Empty the fields, so the controls keep no copy.
    pub(super) fn clear(&self) {
        for field in &self.secure {
            take_text(field);
        }
        for field in &self.plain {
            take_text(field);
        }
        if self.is_revealed() {
            self.reveal.setState(NSControlStateValueOff);
            for (secure, plain) in self.secure.iter().zip(&self.plain) {
                secure.setHidden(false);
                plain.setHidden(true);
            }
        }
        self.entry();
    }

    pub(super) fn views(&self) -> Vec<Retained<NSView>> {
        vec![
            view(&self.secure[0]),
            view(&self.plain[0]),
            view(&self.secure[1]),
            view(&self.plain[1]),
            view(&self.line),
            view(&self.reveal),
            view(&self.suggest),
        ]
    }

    pub(super) fn stops(&self) -> Vec<Retained<NSView>> {
        let [first, second] = self.shown();
        vec![
            view(first),
            view(second),
            view(&self.reveal),
            view(&self.suggest),
        ]
    }

    /// Lay the fields out from `top` down. Returns their height.
    pub(super) fn lay_out(&self, left: f64, top: f64, width: f64) -> f64 {
        let mut at = top;
        for (secure, plain) in self.secure.iter().zip(&self.plain) {
            place(secure, rect(left, at, width, FIELD_HEIGHT));
            place(plain, rect(left, at, width, FIELD_HEIGHT));
            at += FIELD_HEIGHT + FIELD_GAP;
        }
        at += LINE_GAP - FIELD_GAP;
        // The line keeps its place while it is empty, so nothing jumps when
        // the user types.
        let line = NSFont::smallSystemFontSize() + 4.0;
        place(&self.line, rect(left, at, width, line));
        at += line + LINE_GAP;
        let reveal = self.reveal.intrinsicContentSize();
        let suggest = self.suggest.intrinsicContentSize();
        if reveal.width + suggest.width + FIELD_GAP <= width {
            let height = reveal.height.max(suggest.height);
            let middle = |inner: f64| at + ((height - inner) / 2.0).round();
            place(
                &self.reveal,
                rect(left, middle(reveal.height), reveal.width, reveal.height),
            );
            place(
                &self.suggest,
                rect(
                    left + width - suggest.width,
                    middle(suggest.height),
                    suggest.width,
                    suggest.height,
                ),
            );
            at += height;
        } else {
            // A narrow window puts the button under the check box.
            place(&self.reveal, rect(left, at, width, reveal.height));
            at += reveal.height + FIELD_GAP;
            let wide = suggest.width.min(width);
            place(&self.suggest, rect(left, at, wide, suggest.height));
            at += suggest.height;
        }
        at - top
    }
}
