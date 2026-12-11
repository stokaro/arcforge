//! File > Set Password… of an open ZIP (#77): a new password for every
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
    Choice(Option<(NativeAlertFuture, Waker)>),
    /// The new password, twice.
    Prompt {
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

const CHANGE: &str = "Change Password…";
const REMOVE: &str = "Remove Password";

impl ArchiveWorkspace {
    /// The open archive's provider can change the password of its files.
    pub(super) fn can_change_password(&self, ready: bool) -> bool {
        ready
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
                Some(PasswordChange::Set(_)) => true,
                Some(PasswordChange::Remove) => false,
                None => document
                    .snapshot
                    .entries
                    .iter()
                    .any(|entry| entry.encrypted && !entry.is_directory),
            })
    }

    pub(super) fn request_archive_password(&mut self) {
        if !self.toolbar_state().can_change_password {
            return;
        }
        self.archive_password = Some(if self.files_have_password() {
            Dialog::Choice(None)
        } else {
            Dialog::Prompt {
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
            question: format!("Change the password of “{name}”, or remove it?"),
            detail: "A new password encrypts every file again with AES-256 when you save. Without one, every file is saved decrypted. Names, sizes and dates stay readable either way, because a ZIP archive cannot hide them.".into(),
            details: None,
            actions: vec![
                AlertAction {
                    label: super::new_archive::platform_case(CHANGE).into(),
                    access_key: 'C',
                },
                AlertAction {
                    label: super::new_archive::platform_case(REMOVE).into(),
                    access_key: 'R',
                },
            ],
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Question,
            dismiss: Dismiss::Cancel,
            appearance: self.appearance,
            close_requested: None,
        }
    }

    fn password_request(&self, retry: Option<Retry>) -> PasswordRequest {
        let name = self
            .document
            .as_ref()
            .map(|document| super::nested::level_label(&document.snapshot))
            .unwrap_or_default();
        PasswordRequest {
            heading: format!("Enter a new password for “{name}”."),
            detail: retry.map_or(
                "When you save, every file is encrypted with it using AES-256. Names, sizes and dates stay readable. A forgotten password cannot be recovered.",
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
                self.archive_password = Some(Dialog::Choice(Some((future, waker()))));
            }
            Some(Dialog::Prompt {
                retry,
                asking: None,
            }) => {
                let retry = *retry;
                let request = self.password_request(retry);
                let Some(present) = &mut self.native_passwords else {
                    self.archive_password = None;
                    self.error = Some(
                        "ArcForge cannot show a password prompt on this desktop. Use arcforge-cli password with --ask-new-password."
                            .into(),
                    );
                    return;
                };
                let future = present(request, AlertParent::of(parent));
                self.archive_password = Some(Dialog::Prompt {
                    retry,
                    asking: Some((future, waker())),
                });
            }
            Some(_) => {}
        }
        match &mut self.archive_password {
            Some(Dialog::Choice(Some((future, waker)))) => {
                let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker))
                else {
                    return;
                };
                self.archive_password = None;
                match answer {
                    NativeAlertAnswer::Action(0) => {
                        self.archive_password = Some(Dialog::Prompt {
                            retry: None,
                            asking: None,
                        });
                    }
                    NativeAlertAnswer::Action(1) => {
                        self.edit(EditAction::Password(PasswordChange::Remove), context);
                    }
                    NativeAlertAnswer::Unavailable(reason) => {
                        eprintln!("arcforge: the password question could not be shown: {reason}");
                        self.error = Some("ArcForge could not show the password question.".into());
                    }
                    _ => {}
                }
                context.request_repaint();
            }
            Some(Dialog::Prompt {
                asking: Some((future, waker)),
                ..
            }) => {
                let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker))
                else {
                    return;
                };
                self.archive_password = None;
                self.new_password_answered(answer, context);
                context.request_repaint();
            }
            _ => {}
        }
    }

    fn new_password_answered(&mut self, answer: PasswordAnswer, context: &egui::Context) {
        if let PasswordAnswer::Unavailable(reason) = &answer {
            eprintln!("arcforge: the password prompt could not be shown: {reason}");
            self.error = Some(
                "ArcForge could not show a password prompt. Use arcforge-cli password with --ask-new-password."
                    .into(),
            );
            return;
        }
        let retry = match answer.entered(true) {
            Some(Entered::Password(password)) => {
                self.edit(EditAction::Password(PasswordChange::Set(password)), context);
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
            retry: Some(retry),
            asking: None,
        });
    }
}
