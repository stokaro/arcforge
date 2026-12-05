//! Asking for an archive password (#49), described without a toolkit so
//! each desktop shell shows its own dialog: an AppKit sheet with a secure
//! text field on macOS, a Win32 dialog with a password edit control on
//! Windows, and the GTK helper's password alert, or kdialog or zenity, on
//! Linux. The workspace never draws a password field itself.
//!
//! A shell answers with the text typed. The workspace turns it into an
//! [`ArchivePassword`] at once, moving the buffer, and gives it to the
//! document's session on the worker; nothing else keeps it.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{
    ArchiveError, ArchivePassword, EntryId, PasswordEvidence, PasswordStatus,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use zeroize::Zeroizing;

use super::jobs::{PreparedDocument, Task};
use super::lifecycle::AlertParent;
use super::{ArchiveWorkspace, PickerRepaint, archive_label};

/// A password question for the shell to show.
#[derive(Clone, Debug)]
pub struct PasswordRequest {
    /// The question in the alert's large text, such as "Enter the password
    /// for “locked.rar”.".
    pub heading: String,
    /// What the password is for, or why it is asked again: "The password
    /// is not correct. Try again."
    pub detail: String,
    /// Asked again after a wrong password; a shell may mark the field.
    pub retry: bool,
    /// The label of the password field, for screen readers and as the
    /// field's placeholder.
    pub field: &'static str,
    /// For a new password: the label of a second field that must match.
    pub confirm: Option<&'static str>,
    /// The default button.
    pub accept: &'static str,
    /// The button that closes the prompt without a password.
    pub cancel: &'static str,
    /// The View > Appearance choice, for a helper process.
    pub appearance: arcforge_core::settings::Appearance,
    /// Requests that the presenter dismiss this exact prompt as Cancel.
    pub close_requested: Option<Arc<AtomicBool>>,
}

/// What the user did with a [`PasswordRequest`].
pub enum PasswordAnswer {
    /// The text typed, and the second field's when the request confirms.
    /// The buffers are zeroed when dropped.
    Typed {
        password: Zeroizing<String>,
        confirmation: Option<Zeroizing<String>>,
    },
    Cancel,
    /// The dialog could not be shown; the reason goes to the log.
    Unavailable(String),
}

impl std::fmt::Debug for PasswordAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Typed { confirmation, .. } => f
                .debug_struct("Typed")
                .field("password", &"<redacted>")
                .field("confirmation", &confirmation.as_ref().map(|_| "<redacted>"))
                .finish(),
            Self::Cancel => f.write_str("Cancel"),
            Self::Unavailable(reason) => f.debug_tuple("Unavailable").field(reason).finish(),
        }
    }
}

pub type PasswordFuture = Pin<Box<dyn Future<Output = PasswordAnswer> + Send>>;

/// Shows a [`PasswordRequest`] attached to the window, where the handle is
/// given.
pub type PasswordPresenter = Box<dyn FnMut(PasswordRequest, AlertParent) -> PasswordFuture>;

/// What the typed text gives.
pub(super) enum Entered {
    Password(ArchivePassword),
    /// Nothing was typed.
    Empty,
    /// The confirmation differs.
    Mismatch,
}

impl PasswordAnswer {
    /// Check the typed text and make it a password, moving the buffer.
    /// `confirmed` requires the second field, for a new password; an
    /// answer without it counts as a mismatch.
    pub(super) fn entered(self, confirmed: bool) -> Option<Entered> {
        let Self::Typed {
            mut password,
            confirmation,
        } = self
        else {
            return None;
        };
        let differs = match &confirmation {
            Some(confirmation) => confirmation.as_str() != password.as_str(),
            None => confirmed,
        };
        if differs {
            return Some(Entered::Mismatch);
        }
        let text = std::mem::take(&mut *password);
        Some(match ArchivePassword::new(text) {
            Some(password) => Entered::Password(password),
            None => Entered::Empty,
        })
    }
}

/// Why the prompt is shown again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Retry {
    /// The archive refused the password.
    Wrong(PasswordEvidence),
    /// OK was chosen with an empty field.
    Empty,
    /// The two fields of a new password differ.
    Mismatch,
}

impl Retry {
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::Wrong(PasswordEvidence::CheckValue) => "The password is not correct. Try again.",
            Self::Wrong(PasswordEvidence::Checksum) => {
                "The archive could not be decrypted with that password. The password may be wrong, or the archive damaged. Try again."
            }
            Self::Empty => "Enter the password, or choose Cancel.",
            Self::Mismatch => "The passwords do not match. Try again.",
        }
    }
}

/// The platform's label for the field, and for the default button.
pub(super) const FIELD: &str = "Password";
pub(super) const ACCEPT: &str = "OK";
pub(super) const CANCEL: &str = "Cancel";
/// The second field of a new password, in each platform's wording.
pub(super) const CONFIRM: &str = if cfg!(target_os = "macos") {
    "Verify"
} else if cfg!(target_os = "windows") {
    "Confirm password"
} else {
    "Confirm Password"
};

/// What a password is asked for.
pub(super) enum Purpose {
    /// Open a file whose list of entries is encrypted. `generation` is the
    /// failed open's; opening anything since makes the answer stale.
    Open {
        path: PathBuf,
        generation: u64,
        /// The interpretation the user chose, kept for the retry.
        open_as: Option<String>,
    },
    /// Give the open document's session a password, then repeat `resume`.
    Unlock {
        document: Arc<PreparedDocument>,
        entry: Option<EntryId>,
        resume: Resume,
    },
}

/// The action that found it needed a password, repeated once the session
/// has it.
pub(super) enum Resume {
    Preview(EntryId),
    OpenFile {
        entry: EntryId,
        handoff: super::open_file::Handoff,
        status: String,
    },
    Extract,
    Test,
    HashEntry(EntryId),
}

/// The password prompt, from the request to the worker taking the answer.
pub(super) enum Pending {
    Ask {
        purpose: Purpose,
        retry: Option<Retry>,
    },
    Asking {
        purpose: Purpose,
        future: PasswordFuture,
        waker: Waker,
        /// Set to withdraw the prompt; the presenter then answers Cancel.
        close: Arc<AtomicBool>,
        /// Withdrawn: its answer is dropped unused.
        withdrawn: bool,
        /// A newer request, shown once the withdrawn prompt has closed.
        next: Option<Box<(Purpose, Option<Retry>)>>,
    },
    /// Answered; waits for the worker to finish what it is doing, so the
    /// prompt never cancels an unrelated job.
    Ready {
        purpose: Purpose,
        password: ArchivePassword,
    },
}

/// Whether reading `entries` of `document` needs a password first.
pub(super) fn needed<'a>(
    document: &PreparedDocument,
    mut entries: impl Iterator<Item = &'a arcforge_core::archive::ArchiveEntry>,
) -> bool {
    document.snapshot.password_status() == PasswordStatus::Missing
        && entries.any(|entry| entry.encrypted && !entry.is_directory)
}

/// Whether reading the entry `id` needs a password first.
pub(super) fn needed_for(document: &PreparedDocument, id: EntryId) -> bool {
    needed(document, document.entry(id).into_iter())
}

impl Purpose {
    fn request(
        &self,
        retry: Option<Retry>,
        appearance: arcforge_core::settings::Appearance,
    ) -> PasswordRequest {
        let (name, detail) = match self {
            Self::Open { path, .. } => (
                archive_label(path),
                "Its list of files is encrypted. ArcForge keeps the password only while the archive is open.",
            ),
            Self::Unlock { document, .. } => (
                archive_label(document.snapshot.path()),
                "Its files are encrypted. ArcForge uses the password for every file in this archive until you close it.",
            ),
        };
        PasswordRequest {
            heading: format!("Enter the password for “{name}”."),
            detail: retry.map_or(detail, Retry::text).into(),
            retry: retry.is_some(),
            field: FIELD,
            confirm: None,
            accept: ACCEPT,
            cancel: CANCEL,
            appearance,
            close_requested: None,
        }
    }

    fn name(&self) -> String {
        match self {
            Self::Open { path, .. } => archive_label(path),
            Self::Unlock { document, .. } => archive_label(document.snapshot.path()),
        }
    }
}

/// An unlock the worker is running, kept to ask again or resume.
pub(super) struct Unlocking {
    pub ticket: super::jobs::Ticket,
    pub document: Arc<PreparedDocument>,
    pub entry: Option<EntryId>,
    pub resume: Resume,
}

impl ArchiveWorkspace {
    /// Ask for a password, unless a prompt is already on screen. Without a
    /// native prompt the window says what is missing.
    pub(super) fn ask_password(&mut self, purpose: Purpose, retry: Option<Retry>) {
        let name = purpose.name();
        if self.native_passwords.is_none() {
            self.status = format!("“{name}” needs its password.");
            self.error = Some(
                "ArcForge cannot show a password prompt on this desktop. Use arcforge-cli with --ask-password."
                    .into(),
            );
            return;
        }
        self.status = format!("Enter the password for “{name}”.");
        self.error = None;
        // A prompt on screen is withdrawn, and this one follows once it
        // has closed.
        if let Some(Pending::Asking {
            close,
            withdrawn,
            next,
            ..
        }) = &mut self.password_prompt
        {
            close.store(true, Ordering::Relaxed);
            *withdrawn = true;
            *next = Some(Box::new((purpose, retry)));
            return;
        }
        self.password_prompt = Some(Pending::Ask { purpose, retry });
    }

    /// The document is closing or another one is opening: a prompt not yet
    /// shown, a typed password not yet used and an action waiting to be
    /// repeated belong to the old one. A prompt on screen is withdrawn;
    /// its answer, if one comes first, is dropped.
    pub(super) fn forget_password_prompt(&mut self) {
        match &mut self.password_prompt {
            Some(Pending::Asking {
                close,
                withdrawn,
                next,
                ..
            }) => {
                close.store(true, Ordering::Relaxed);
                *withdrawn = true;
                *next = None;
            }
            _ => self.password_prompt = None,
        }
        self.resume_after_unlock = None;
    }

    /// The worker's task was canceled: an unlock it was running is lost,
    /// and the action that asked is not repeated.
    pub(super) fn unlock_canceled(&mut self) {
        if let Some(unlocking) = self.unlocking.take() {
            self.status = format!(
                "The password for “{}” was not checked.",
                archive_label(unlocking.document.snapshot.path())
            );
        }
    }

    /// A password prompt is waiting, on screen, or waiting for the worker.
    pub(super) fn password_pending(&self) -> bool {
        self.password_prompt.is_some() || self.unlocking.is_some()
    }

    /// Present the prompt, take its answer, and hand the password to the
    /// worker when it is free.
    pub(super) fn service_password_prompt<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if let Some((document, resume)) = self.resume_after_unlock.take() {
            self.resume(&document, resume, context);
        }
        if !self.show_open_path
            && matches!(self.password_prompt, Some(Pending::Ask { .. }))
            && let Some(Pending::Ask { purpose, retry }) = self.password_prompt.take()
        {
            let Some(present) = &mut self.native_passwords else {
                return;
            };
            let mut request = purpose.request(retry, self.appearance);
            let close = Arc::new(AtomicBool::new(false));
            request.close_requested = Some(close.clone());
            // Scenes 74 and 81 report the request the shell was given.
            #[cfg(feature = "native-capture")]
            {
                self.capture_unlock_prompt_request = Some(request.clone());
            }
            let future = present(request, AlertParent::of(parent));
            let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
            self.password_prompt = Some(Pending::Asking {
                purpose,
                future,
                waker,
                close,
                withdrawn: false,
                next: None,
            });
        }
        let answer = match &mut self.password_prompt {
            Some(Pending::Asking { future, waker, .. }) => {
                match future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
                    Poll::Ready(answer) => Some(answer),
                    Poll::Pending => None,
                }
            }
            _ => None,
        };
        if let Some(answer) = answer
            && let Some(Pending::Asking {
                purpose,
                withdrawn,
                next,
                ..
            }) = self.password_prompt.take()
        {
            if withdrawn {
                // Dropping the answer clears whatever was typed.
                drop(answer);
                if let Some(next) = next {
                    let (purpose, retry) = *next;
                    self.password_prompt = Some(Pending::Ask { purpose, retry });
                    context.request_repaint();
                }
            } else {
                self.password_answered(purpose, answer);
            }
        }
        // The worker cancels its current task when another is submitted,
        // and refuses one while a file job or a modal review runs, so the
        // password waits for both.
        if matches!(self.password_prompt, Some(Pending::Ready { .. }))
            && self.current.is_none()
            && self.workspace_idle()
        {
            let Some(Pending::Ready { purpose, password }) = self.password_prompt.take() else {
                return;
            };
            self.use_password(purpose, password, context);
        }
    }

    fn password_answered(&mut self, purpose: Purpose, answer: PasswordAnswer) {
        let name = purpose.name();
        if let PasswordAnswer::Unavailable(reason) = &answer {
            eprintln!("arcforge: the password prompt could not be shown: {reason}");
            self.status = format!("“{name}” needs its password.");
            self.error = Some(
                "ArcForge could not show a password prompt. Use arcforge-cli with --ask-password."
                    .into(),
            );
            return;
        }
        match answer.entered(false) {
            Some(Entered::Password(password)) => {
                self.status = format!("Checking the password for “{name}”…");
                self.password_prompt = Some(Pending::Ready { purpose, password });
            }
            Some(Entered::Empty) => {
                self.password_prompt = Some(Pending::Ask {
                    purpose,
                    retry: Some(Retry::Empty),
                });
            }
            Some(Entered::Mismatch) | None => {
                self.status = match purpose {
                    Purpose::Open { .. } => {
                        format!("“{name}” was not opened without its password.")
                    }
                    Purpose::Unlock { .. } => {
                        format!("Nothing was read from “{name}” without its password.")
                    }
                };
            }
        }
    }

    /// Open the file with the password, or give it to the open document.
    fn use_password(
        &mut self,
        purpose: Purpose,
        password: ArchivePassword,
        context: &egui::Context,
    ) {
        let name = purpose.name();
        match purpose {
            Purpose::Open {
                path,
                generation,
                open_as,
            } => {
                if generation != self.generation || self.document.is_some() {
                    self.status = format!("“{name}” was not opened: another archive was opened.");
                    return;
                }
                if !self.workspace_idle() {
                    self.status =
                        format!("“{name}” was not opened: wait for the current task to finish.");
                    return;
                }
                self.open_document_with(path, Some(password), open_as, context);
            }
            Purpose::Unlock {
                document,
                entry,
                resume,
            } => {
                if !self
                    .document
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &document))
                {
                    self.status =
                        format!("The password for “{name}” was not used: the archive changed.");
                    return;
                }
                let before = self.request;
                // Blocking selection keeps a row click from canceling the
                // check while the key is derived.
                self.submit(
                    Task::Unlock {
                        document: document.clone(),
                        password,
                        entry,
                    },
                    true,
                    &format!("Checking the password for “{name}”…"),
                    context,
                );
                if let Some(ticket) = self.current.filter(|ticket| ticket.request != before) {
                    self.unlocking = Some(Unlocking {
                        ticket,
                        document,
                        entry,
                        resume,
                    });
                } else {
                    self.status = format!("The password for “{name}” was not checked.");
                }
            }
        }
    }

    /// The worker checked the password: repeat the action, or ask again.
    pub(super) fn finish_unlock(&mut self, unlocking: Unlocking, result: Result<(), ArchiveError>) {
        let Unlocking {
            document,
            entry,
            resume,
            ..
        } = unlocking;
        let name = archive_label(document.snapshot.path());
        match result {
            Ok(()) => {
                self.status = format!("Password accepted for “{name}”.");
                self.resume_after_unlock = Some((document, resume));
            }
            Err(ArchiveError::WrongPassword { evidence, .. }) => {
                self.ask_password(
                    Purpose::Unlock {
                        document,
                        entry,
                        resume,
                    },
                    Some(Retry::Wrong(evidence)),
                );
            }
            Err(ArchiveError::Cancelled) => {
                self.status = format!("The password for “{name}” was not checked.");
            }
            Err(error) => {
                self.status = format!("The password for “{name}” could not be checked.");
                self.error = Some(super::native_path::archive_error(&error));
            }
        }
    }

    /// Repeat the action that asked for the password, if `document` is
    /// still the open one.
    fn resume(
        &mut self,
        unlocked: &Arc<PreparedDocument>,
        resume: Resume,
        context: &egui::Context,
    ) {
        let Some(document) = self
            .document
            .clone()
            .filter(|document| Arc::ptr_eq(document, unlocked))
        else {
            return;
        };
        match resume {
            Resume::Preview(entry) => {
                if self.selected == Some(entry)
                    && document
                        .entry(entry)
                        .is_some_and(|entry| super::jobs::PreviewLoad::Automatic.permits(entry))
                {
                    self.load_preview(super::jobs::PreviewLoad::Automatic, context);
                }
            }
            Resume::OpenFile {
                entry,
                handoff,
                status,
            } => self.submit_open_file(document, entry, handoff, &status, context),
            Resume::Extract => self.start_extraction(context),
            Resume::Test => self.start_test(context),
            Resume::HashEntry(entry) => self.start_entry_hash(entry, context),
        }
    }

    /// Handle a reply that a password decides: the unlock's own, or a read
    /// that found the session's password wrong. A wrong password is
    /// forgotten, so the next read asks again instead of trying it; a
    /// preview, which writes nothing, asks again at once. Returns whether
    /// the reply was handled.
    pub(super) fn apply_password_reply(
        &mut self,
        ticket: super::jobs::Ticket,
        result: &mut Option<Result<super::jobs::Completed, ArchiveError>>,
    ) -> bool {
        use super::jobs::Completed;
        // An unlock that a later request replaced is dropped here: its
        // answer is lost and the action is not repeated.
        if let Some(unlocking) = self.unlocking.take()
            && unlocking.ticket == ticket
        {
            let outcome = match result.take() {
                Some(Err(error)) => Err(error),
                _ => Ok(()),
            };
            self.finish_unlock(unlocking, outcome);
            return true;
        }
        let refused = match result.as_ref() {
            Some(Err(ArchiveError::WrongPassword {
                entry_id: Some(_), ..
            })) => true,
            // An encrypted entry that passed shows the password decrypts
            // this archive; the refused ones are then damaged or use
            // another password, and the session keeps it.
            Some(Ok(Completed::Tested(report))) => {
                let encrypted = |id| {
                    self.document
                        .as_ref()
                        .and_then(|document| document.entry(id))
                        .is_some_and(|entry| entry.encrypted)
                };
                report.entries.iter().any(|entry| {
                    matches!(
                        entry.verdict,
                        arcforge_core::archive::EntryVerdict::WrongPassword { .. }
                    )
                }) && !report
                    .entries
                    .iter()
                    .any(|entry| entry.verdict.verified() && encrypted(entry.entry_id))
            }
            Some(Ok(Completed::Extraction(report))) => {
                matches!(report.error, Some(ArchiveError::WrongPassword { .. }))
            }
            _ => false,
        };
        let Some(document) = self.document.clone().filter(|_| refused) else {
            return false;
        };
        document.snapshot.forget_password();
        // Decrypted copies go with the password that made them.
        self.release_sensitive_copies(
            self.document_token,
            super::temporary_copies::Why::PasswordForgotten,
        );
        if let Some(Err(ArchiveError::WrongPassword {
            entry_id: Some(entry),
            evidence,
        })) = result.as_ref()
            && self
                .preview_request
                .is_some_and(|(previewed, _)| previewed == ticket)
        {
            let (entry, evidence) = (*entry, *evidence);
            self.preview_request = None;
            self.ask_password(
                Purpose::Unlock {
                    document,
                    entry: Some(entry),
                    resume: Resume::Preview(entry),
                },
                Some(Retry::Wrong(evidence)),
            );
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(password: &str, confirmation: Option<&str>) -> PasswordAnswer {
        PasswordAnswer::Typed {
            password: Zeroizing::new(password.into()),
            confirmation: confirmation.map(|text| Zeroizing::new(text.into())),
        }
    }

    #[test]
    fn typed_text_becomes_a_password_only_when_it_is_whole_and_confirmed() {
        assert!(matches!(
            typed("secret", None).entered(false),
            Some(Entered::Password(_))
        ));
        assert!(matches!(
            typed("secret", Some("secret")).entered(true),
            Some(Entered::Password(_))
        ));
        assert!(matches!(
            typed("secret", Some("secreT")).entered(true),
            Some(Entered::Mismatch)
        ));
        // A presenter that drops the second field does not skip it.
        assert!(matches!(
            typed("secret", None).entered(true),
            Some(Entered::Mismatch)
        ));
        assert!(matches!(
            typed("", None).entered(false),
            Some(Entered::Empty)
        ));
        assert!(PasswordAnswer::Cancel.entered(false).is_none());
        let debug = format!("{:?}", typed("sentinel-debug", Some("sentinel-debug")));
        assert!(!debug.contains("sentinel"), "{debug}");
    }
}
