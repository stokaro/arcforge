//! Archive > Set Password… of an open ZIP or 7z: a new password for every
//! file, or none, staged like the other changes, so Undo takes it back and
//! the next save writes it. The new password is typed twice in the
//! platform's prompt; whether to change or remove one the archive has is a
//! native alert.

use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{ArchiveCapability, PasswordChange};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::edits::EditAction;
use super::lifecycle::{
    AlertAction, AlertKind, AlertParent, Dismiss, NativeAlert, NativeAlertAnswer,
    NativeAlertFuture, present_alert,
};
use super::password_prompt::{
    ACCEPT, CANCEL, CONFIRM, Entered, FIELD, PasswordAnswer, PasswordFuture, PasswordRequest,
    Retry, new_password_aids,
};
use super::{ArchiveWorkspace, PickerRepaint};

/// What Set Password… shows.
pub(super) enum Dialog {
    /// Change or remove the password the files have, or will have once
    /// saved.
    Choice(Option<(NativeAlertFuture, Waker, Vec<PasswordChoice>)>),
    /// The new password, twice.
    Prompt {
        encrypt_names: Option<bool>,
        retry: Option<Retry>,
        asking: Option<(PasswordFuture, Waker)>,
    },
}

impl Dialog {
    pub(super) fn on_screen(&self) -> bool {
        match self {
            Self::Choice(alert) => alert.is_some(),
            Self::Prompt { asking, .. } => asking.is_some(),
        }
    }
}

pub(super) enum PasswordChoice {
    Set(Option<bool>),
    Remove,
}

impl PasswordChoice {
    fn action(&self) -> AlertAction {
        let (label, access_key) = match self {
            Self::Set(None) => ("Change Password…", 'C'),
            Self::Set(Some(false)) => ("Encrypt Files Only…", 'F'),
            Self::Set(Some(true)) => ("Encrypt Files and Names…", 'N'),
            Self::Remove => ("Remove Password", 'R'),
        };
        AlertAction {
            label: super::new_archive::platform_case(label).into(),
            access_key,
        }
    }
}

impl ArchiveWorkspace {
    /// The open archive's provider can change the password of its files.
    pub(super) fn can_change_password(&self, ready: bool) -> bool {
        self.has(arcforge_core::EditionFeature::ProtectedArchives)
            && ready
            && self.archive_password.is_none()
            && self.document.as_ref().is_some_and(|document| {
                document
                    .snapshot
                    .capabilities()
                    .supports(ArchiveCapability::ChangePassword)
            })
    }

    /// Whether the files have a password after the staged changes.
    fn files_have_password(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|document| match &document.edits.files().password {
                Some(PasswordChange::Set(_) | PasswordChange::SetWithNames { .. }) => true,
                Some(PasswordChange::Remove) => false,
                None => {
                    document.snapshot.names_encrypted()
                        || document
                            .snapshot
                            .entries
                            .iter()
                            .any(|entry| entry.encrypted && !entry.is_directory)
                }
            })
    }

    fn can_encrypt_names(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|document| document.snapshot.capabilities().format.encrypted_headers)
    }

    fn password_choices(&self) -> Vec<PasswordChoice> {
        let mut choices =
            if let Some(document) = self.document.as_ref().filter(|_| self.can_encrypt_names()) {
                let names_encrypted = match document.edits.files().password.as_ref() {
                    Some(PasswordChange::Remove) => false,
                    Some(PasswordChange::SetWithNames { encrypt_names, .. }) => *encrypt_names,
                    Some(PasswordChange::Set(_)) | None => document.snapshot.names_encrypted(),
                };
                vec![
                    PasswordChoice::Set(Some(names_encrypted)),
                    PasswordChoice::Set(Some(!names_encrypted)),
                ]
            } else {
                vec![PasswordChoice::Set(None)]
            };
        if self.files_have_password() {
            choices.push(PasswordChoice::Remove);
        }
        choices
    }

    pub(super) fn request_archive_password(&mut self) {
        if !self.toolbar_state().can_change_password {
            return;
        }
        self.archive_password = Some(if self.files_have_password() || self.can_encrypt_names() {
            Dialog::Choice(None)
        } else {
            Dialog::Prompt {
                encrypt_names: None,
                retry: None,
                asking: None,
            }
        });
    }

    fn choice_alert(&self) -> NativeAlert {
        let name = self
            .document
            .as_ref()
            .map(|document| super::nested::level_label(&document.snapshot))
            .unwrap_or_default();
        NativeAlert {
            question: if self.can_encrypt_names() {
                format!("How should “{name}” be protected?")
            } else {
                format!("Change the password of “{name}”, or remove it?")
            },
            detail: if self.can_encrypt_names() {
                "These settings take effect when you save. Encrypting names also hides the list of files until you enter the password."
            } else {
                "A new password encrypts every file again with AES-256 when you save. Without one, every file is saved decrypted. Names, sizes and dates stay readable either way, because a ZIP archive cannot hide them."
            }.into(),
            details: None,
            actions: self.password_choices().iter().map(PasswordChoice::action).collect(),
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Question,
            dismiss: Dismiss::Cancel,
            appearance: self.appearance,
            close_requested: None,
        }
    }

    fn password_request(
        &self,
        encrypt_names: Option<bool>,
        retry: Option<Retry>,
    ) -> PasswordRequest {
        let name = self
            .document
            .as_ref()
            .map(|document| super::nested::level_label(&document.snapshot))
            .unwrap_or_default();
        PasswordRequest {
            heading: format!("Enter a new password for “{name}”."),
            detail: retry.map_or(
                if encrypt_names == Some(true) {
                    "When you save, the files and their names are encrypted with AES-256. A forgotten password cannot be recovered."
                } else {
                    "When you save, every file is encrypted with it using AES-256. Names, sizes and dates stay readable. A forgotten password cannot be recovered."
                },
                Retry::text,
            )
            .into(),
            retry: retry.is_some(),
            field: FIELD,
            confirm: Some(CONFIRM),
            accept: ACCEPT,
            cancel: CANCEL,
            appearance: self.appearance,
            close_requested: None,
            // The archive's password is remembered once it opens with it.
            remember: None,
            aids: Some(new_password_aids()),
        }
    }

    pub(super) fn service_archive_password<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let waker = || Waker::from(Arc::new(PickerRepaint(context.clone())));
        match &self.archive_password {
            None => {}
            Some(Dialog::Choice(None)) => {
                let alert = self.choice_alert();
                let Some(future) = present_alert(&mut self.native_alerts, alert, parent) else {
                    self.archive_password = None;
                    self.error = Some("ArcForge could not show the password question.".into());
                    return;
                };
                let choices = self.password_choices();
                self.archive_password = Some(Dialog::Choice(Some((future, waker(), choices))));
            }
            Some(Dialog::Prompt {
                encrypt_names,
                retry,
                asking: None,
            }) => {
                let encrypt_names = *encrypt_names;
                let retry = *retry;
                let request = self.password_request(encrypt_names, retry);
                let Some(present) = &mut self.native_passwords else {
                    self.archive_password = None;
                    self.error = Some(
                        "ArcForge cannot show a password prompt on this desktop. Use afc password with --ask-new-password."
                            .into(),
                    );
                    return;
                };
                let future = present(request, AlertParent::of(parent));
                self.archive_password = Some(Dialog::Prompt {
                    encrypt_names,
                    retry,
                    asking: Some((future, waker())),
                });
            }
            Some(_) => {}
        }
        match &mut self.archive_password {
            Some(Dialog::Choice(Some((future, waker, choices)))) => {
                let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker))
                else {
                    return;
                };
                // The answer is one of the choices that were on screen.
                let choices = std::mem::take(choices);
                self.archive_password = None;
                match answer {
                    NativeAlertAnswer::Action(index) => match choices.get(index) {
                        Some(PasswordChoice::Set(encrypt_names)) => {
                            self.archive_password = Some(Dialog::Prompt {
                                encrypt_names: *encrypt_names,
                                retry: None,
                                asking: None,
                            });
                        }
                        Some(PasswordChoice::Remove) => {
                            self.edit(EditAction::Password(PasswordChange::Remove), context);
                        }
                        None => {}
                    },
                    NativeAlertAnswer::Unavailable(reason) => {
                        eprintln!("arcforge: the password question could not be shown: {reason}");
                        self.error = Some("ArcForge could not show the password question.".into());
                    }
                    _ => {}
                }
                context.request_repaint();
            }
            Some(Dialog::Prompt {
                encrypt_names,
                asking: Some((future, waker)),
                ..
            }) => {
                let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker))
                else {
                    return;
                };
                let encrypt_names = *encrypt_names;
                self.archive_password = None;
                self.new_password_answered(answer, encrypt_names, context);
                context.request_repaint();
            }
            _ => {}
        }
    }

    fn new_password_answered(
        &mut self,
        answer: PasswordAnswer,
        encrypt_names: Option<bool>,
        context: &egui::Context,
    ) {
        if let PasswordAnswer::Unavailable(reason) = &answer {
            eprintln!("arcforge: the password prompt could not be shown: {reason}");
            self.error = Some(
                "ArcForge could not show a password prompt. Use afc password with --ask-new-password."
                    .into(),
            );
            return;
        }
        let retry = match answer.entered(true) {
            Some(Entered::Password(password)) => {
                let change = match encrypt_names {
                    Some(encrypt_names) => PasswordChange::SetWithNames {
                        password,
                        encrypt_names,
                    },
                    None => PasswordChange::Set(password),
                };
                self.edit(EditAction::Password(change), context);
                return;
            }
            Some(Entered::Empty) => Retry::Empty,
            Some(Entered::Mismatch) => Retry::Mismatch,
            None => {
                self.status = "The password was not changed.".into();
                return;
            }
        };
        self.archive_password = Some(Dialog::Prompt {
            encrypt_names,
            retry: Some(retry),
            asking: None,
        });
    }
}
