//! The two fields for a new password on a page.
//!
//! The text stays in the system's password fields. The window reports it
//! only once both fields have the same, in a type that is wiped when it is
//! dropped. Another page destroys the controls of this one, so the window
//! keeps the text meanwhile in the same type.

use std::cell::{Cell, RefCell};

use arcforge_form::{NewPassword, PasswordEntry, Secret};
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, EM_GETPASSWORDCHAR, EM_SETPASSWORDCHAR,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, ES_AUTOHSCROLL, ES_PASSWORD, WS_EX_CLIENTEDGE,
    WS_GROUP, WS_TABSTOP, WS_VISIBLE,
};

use super::super::password::{scrub, take_text};
use super::controls::{BUTTON, Builder, Control, EDIT, STATIC};
use super::rows::enable;
use super::{SS_EDITCONTROL, SS_NOPREFIX};

/// What the user typed, while the fields are not on screen.
#[derive(Default)]
pub(super) struct Kept(Option<([Secret; 2], bool)>);

pub(super) struct PasswordControls {
    pub(super) names: [Control; 2],
    pub(super) fields: [Control; 2],
    /// Whether both are the same.
    pub(super) line: Control,
    pub(super) reveal: Control,
    pub(super) suggest: Control,
    /// The character that hides the text, which the system chooses.
    mask: Cell<usize>,
    /// A suggestion fills one field after the other. Only the end counts.
    filling: Cell<bool>,
    form: RefCell<NewPassword>,
}

impl PasswordControls {
    /// `texts` are the names of the fields, of the check box and of the
    /// button, with their access keys.
    pub(super) fn build(pane: &mut Builder, form: &NewPassword, texts: &[String]) -> Self {
        let text = |at: usize| texts.get(at).map_or("", String::as_str);
        let label = WS_VISIBLE | WS_GROUP | SS_EDITCONTROL;
        let style = WS_VISIBLE | WS_TABSTOP | WS_GROUP;
        let edit = style | (ES_AUTOHSCROLL | ES_PASSWORD) as u32;
        let mut field = |at| {
            let name = pane.add(STATIC, text(at), label, 0);
            (name, pane.add(EDIT, "", edit, WS_EX_CLIENTEDGE))
        };
        let (first, second) = (field(0), field(1));
        let line = pane.add(STATIC, "", WS_VISIBLE | WS_GROUP | SS_NOPREFIX, 0);
        let reveal = pane.add(BUTTON, text(2), style | BS_AUTOCHECKBOX as u32, 0);
        let suggest = pane.add(BUTTON, text(3), style, 0);
        let mask = first.1.send(EM_GETPASSWORDCHAR, 0, 0);
        Self {
            names: [first.0, second.0],
            fields: [first.1, second.1],
            line,
            reveal,
            suggest,
            mask: Cell::new(usize::try_from(mask).unwrap_or(usize::from(b'*'))),
            filling: Cell::new(false),
            form: RefCell::new(form.clone()),
        }
    }

    pub(super) fn sync(&self, form: &NewPassword, enabled: bool) {
        self.form.replace(form.clone());
        for control in self.fields.into_iter().chain([self.reveal, self.suggest]) {
            enable(control, enabled, Control::NONE);
        }
    }

    /// What both fields have now, which the line under them says too. `None`
    /// while a suggestion fills them.
    pub(super) fn entry(&self) -> Option<PasswordEntry> {
        if self.filling.get() {
            return None;
        }
        let [password, repetition] = self.fields.map(|field| take_text(field.0));
        let entry = PasswordEntry::of(password, repetition);
        self.line.set_text(entry.line(&self.form.borrow()));
        Some(entry)
    }

    /// Whether the two fields differ, for the color of the line.
    pub(super) fn differs(&self) -> bool {
        self.line.text() == self.form.borrow().differing
    }

    fn is_revealed(&self) -> bool {
        self.reveal.send(BM_GETCHECK, 0, 0) == BST_CHECKED as isize
    }

    /// Show what is typed, or hide it, as the check box says.
    pub(super) fn reveal(&self) {
        let mask = if self.is_revealed() {
            0
        } else {
            self.mask.get()
        };
        for field in self.fields {
            field.send(EM_SETPASSWORDCHAR, mask, 0);
            field.repaint();
        }
    }

    /// Fill both fields with a suggestion and show it: it is there to be
    /// written down. False when the system has no random numbers.
    pub(super) fn suggest(&self) -> bool {
        let suggestion = self.form.borrow().suggestion.clone();
        let Some(secret) = suggestion.make() else {
            return false;
        };
        self.reveal.send(BM_SETCHECK, BST_CHECKED as usize, 0);
        self.reveal();
        self.fill([&secret, &secret]);
        true
    }

    fn fill(&self, texts: [&Secret; 2]) {
        self.filling.set(true);
        for (field, secret) in self.fields.iter().zip(texts) {
            field.set_secret(secret.text());
        }
        self.filling.set(false);
        self.entry();
    }

    /// Take the text out of the controls before they go away.
    pub(super) fn keep(&self) -> Kept {
        let texts = self.fields.map(|field| Secret::new(take_text(field.0)));
        let revealed = self.is_revealed();
        self.clear();
        Kept(Some((texts, revealed)))
    }

    /// Put back what the controls had before, or what the workspace has from
    /// an earlier window.
    pub(super) fn restore(&self, kept: &Kept) {
        let entered = self.form.borrow().entered.clone();
        if kept.0.is_none()
            && let Some(secret) = entered.make()
        {
            self.fill([&secret, &secret]);
        }
        if let Some((texts, revealed)) = &kept.0 {
            let check = if *revealed {
                BST_CHECKED
            } else {
                BST_UNCHECKED
            };
            self.reveal.send(BM_SETCHECK, check as usize, 0);
            self.reveal();
            self.fill([&texts[0], &texts[1]]);
        }
    }

    /// Empty the fields, as far as the system lets a program do it.
    pub(super) fn clear(&self) {
        self.filling.set(true);
        for field in self.fields {
            scrub(field.0);
        }
        self.filling.set(false);
    }
}
