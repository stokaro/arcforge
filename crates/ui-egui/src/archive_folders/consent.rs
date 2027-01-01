//! Opening a protected archive in ArcForge does not authorize another app
//! to read it. Ask once per mount, before starting the folder worker. No
//! file-system operation can create a prompt or fetch a saved password.

use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use zeroize::Zeroizing;

use crate::lifecycle::{
    AlertAction, AlertKind, AlertParent, Dismiss, NativeAlert, NativeAlertAnswer,
    NativeAlertFuture, present_alert,
};
use crate::password_prompt::{CANCEL, FIELD, PasswordAnswer, PasswordFuture, PasswordRequest};
use crate::{ArchiveWorkspace, PickerRepaint, WorkspaceCommand};

pub(super) struct Consent {
    generation: u64,
    step: Step,
}

enum Step {
    ExtractInstead {
        reason: String,
        asking: Option<NativeAlertFuture>,
    },
    Choice {
        hidden: bool,
        asking: Option<NativeAlertFuture>,
    },
    Password {
        retry: bool,
        asking: Option<PasswordFuture>,
    },
}

impl Consent {
    pub(super) fn extract_instead(generation: u64, reason: String) -> Self {
        Self {
            generation,
            step: Step::ExtractInstead {
                reason,
                asking: None,
            },
        }
    }

    pub(super) fn choose(generation: u64, hidden: bool) -> Self {
        Self {
            generation,
            step: Step::Choice {
                hidden,
                asking: None,
            },
        }
    }

    pub(super) fn password(generation: u64, retry: bool) -> Self {
        Self {
            generation,
            step: Step::Password {
                retry,
                asking: None,
            },
        }
    }
}

enum Answer {
    ExtractAll,
    Cancel,
    Locked,
    AskPassword,
    Unlock(Zeroizing<String>),
    Unavailable,
}

impl ArchiveWorkspace {
    fn folder_consent_question(&self, name: &str, hidden: bool) -> NativeAlert {
        let mut actions = Vec::new();
        if !hidden {
            actions.push(AlertAction {
                label: "Keep Files Locked".into(),
                access_key: 'K',
            });
        }
        actions.push(AlertAction {
            label: "Unlock for This Folder…".into(),
            access_key: 'U',
        });
        let choice = if hidden {
            "The file names are protected. Opening the folder reveals them and the files inside."
        } else {
            "Keep files locked to show their names without sharing their protected contents."
        };
        NativeAlert {
            question: format!("Unlock “{name}” for other apps?"),
            detail: format!(
                "{choice}\n\nOther apps on this account can read unlocked files until you unmount the folder. They may keep thumbnails, search results and recent items afterward."
            ),
            details: None,
            actions,
            // Return may open a locked view or cancel. It never grants access.
            loses_data: hidden,
            destructive: None,
            document_close: false,
            kind: AlertKind::Question,
            dismiss: Dismiss::Cancel,
            appearance: self.appearance,
            close_requested: None,
        }
    }

    fn folder_password_request(&self, name: &str, retry: bool) -> PasswordRequest {
        PasswordRequest {
            heading: format!("Unlock “{name}” for this folder."),
            detail: if retry {
                "That password did not unlock the archive. Try again."
            } else {
                "The folder is read-only. ArcForge uses this password only for this mount."
            }
            .into(),
            retry,
            field: FIELD,
            confirm: None,
            accept: "Unlock",
            cancel: CANCEL,
            appearance: self.appearance,
            close_requested: None,
            remember: None,
            aids: None,
        }
    }

    fn poll_folder_question<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        step: &mut Step,
        parent: &W,
        task: &mut TaskContext<'_>,
    ) -> Poll<Answer> {
        let Some(document) = &self.document else {
            return Poll::Ready(Answer::Cancel);
        };
        let name = crate::nested::level_label(&document.snapshot);
        let answer = match step {
            Step::ExtractInstead { reason, asking } => {
                if asking.is_none() {
                    let alert = NativeAlert {
                        question: "Cannot open this archive as a folder".into(),
                        detail: format!(
                            "{name}\n{reason}\n\nArchive folders require Windows Cloud Files and local NTFS storage. You can still review where to extract the files."
                        ),
                        details: None,
                        actions: vec![AlertAction {
                            label: "Extract all…".into(),
                            access_key: 'E',
                        }],
                        loses_data: false,
                        destructive: None,
                        document_close: false,
                        kind: AlertKind::Warning,
                        dismiss: Dismiss::Cancel,
                        appearance: self.appearance,
                        close_requested: None,
                    };
                    *asking = present_alert(&mut self.native_alerts, alert, parent);
                }
                let Some(future) = asking else {
                    return Poll::Ready(Answer::Unavailable);
                };
                match std::task::ready!(future.as_mut().poll(task)) {
                    NativeAlertAnswer::Action(0) => Answer::ExtractAll,
                    NativeAlertAnswer::Unavailable(_) => Answer::Unavailable,
                    _ => Answer::Cancel,
                }
            }
            Step::Choice { hidden, asking } => {
                if asking.is_none() {
                    let alert = self.folder_consent_question(&name, *hidden);
                    *asking = present_alert(&mut self.native_alerts, alert, parent);
                }
                let Some(future) = asking else {
                    return Poll::Ready(Answer::Unavailable);
                };
                match std::task::ready!(future.as_mut().poll(task)) {
                    NativeAlertAnswer::Action(0) if !*hidden => Answer::Locked,
                    NativeAlertAnswer::Action(index) if index == usize::from(!*hidden) => {
                        Answer::AskPassword
                    }
                    NativeAlertAnswer::Unavailable(_) => Answer::Unavailable,
                    _ => Answer::Cancel,
                }
            }
            Step::Password { retry, asking } => {
                if asking.is_none() {
                    let request = self.folder_password_request(&name, *retry);
                    let Some(present) = &mut self.native_passwords else {
                        return Poll::Ready(Answer::Unavailable);
                    };
                    *asking = Some(present(request, AlertParent::of(parent)));
                }
                let Some(future) = asking else {
                    return Poll::Ready(Answer::Unavailable);
                };
                match std::task::ready!(future.as_mut().poll(task)) {
                    PasswordAnswer::Typed { password, .. } if !password.is_empty() => {
                        Answer::Unlock(password)
                    }
                    PasswordAnswer::Unavailable(_) => Answer::Unavailable,
                    _ => Answer::Cancel,
                }
            }
        };
        Poll::Ready(answer)
    }

    pub(crate) fn service_folder_consent<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(mut consent) = self.archive_folders.consent.take() else {
            return;
        };
        if consent.generation != self.generation {
            return;
        }
        let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
        match self.poll_folder_question(
            &mut consent.step,
            parent,
            &mut TaskContext::from_waker(&waker),
        ) {
            Poll::Pending => {
                self.archive_folders.consent = Some(consent);
                return;
            }
            Poll::Ready(Answer::ExtractAll) => {
                self.open_extraction(crate::ExtractionScope::All);
            }
            Poll::Ready(Answer::AskPassword) => {
                self.archive_folders.consent = Some(Consent::password(self.generation, false));
            }
            Poll::Ready(Answer::Locked) => {
                self.start_folder_command(WorkspaceCommand::OpenAsFolder, None, context);
            }
            Poll::Ready(Answer::Unlock(password)) => {
                self.start_folder_command(WorkspaceCommand::OpenAsFolder, Some(password), context);
            }
            Poll::Ready(Answer::Cancel) => self.status = "Opening the folder was canceled.".into(),
            Poll::Ready(Answer::Unavailable) => {
                self.error = Some(match consent.step {
                    Step::ExtractInstead { reason, .. } => reason,
                    _ => {
                        "ArcForge could not ask about protected files. Use Extract… instead.".into()
                    }
                });
            }
        }
        context.request_repaint();
    }
}
