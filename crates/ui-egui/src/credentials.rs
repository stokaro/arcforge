//! Passwords remembered in the system's credential store (#49): the login
//! keychain on macOS, Credential Manager on Windows, a Secret Service on
//! Linux. The desktop shell installs the store; without one the workspace
//! keeps passwords for the session only and offers no choice to remember.
//!
//! Every store call runs on a thread of its own. A store may block on a
//! disk, a bus or its own unlock prompt, as the keychain does while macOS
//! asks for the login password or Touch ID, and the window must not wait
//! for it. The answer comes back through a [`Reply`], which the workspace
//! polls on each frame.
//!
//! Items are keyed by [`CredentialKey`]: a hash of the archive's canonical
//! path, so the store's list names no file and two spellings of one path
//! find one item. Moving or renaming the archive leaves its item behind,
//! which Forget All Remembered Passwords removes.

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context as TaskContext, Poll};

use arcforge_core::archive::credentials::{
    CredentialKey, RememberedPasswords, StoreError, StoreKind,
};

use super::lifecycle::{AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer};
use super::{ArchiveWorkspace, PickerRepaint, archive_label};
use arcforge_core::archive::{ArchivePassword, escape_display};

/// The answer of one store call, filled by its thread.
pub(super) struct Reply<T>(Arc<Slot<T>>);

struct Slot<T> {
    value: Mutex<Option<Result<T, StoreError>>>,
    ready: Condvar,
}

/// Run `work` on a thread of its own and return where its answer will be.
/// `repaint` is asked for a frame when the answer is there.
pub(super) fn spawn<T: Send + 'static>(
    store: &RememberedPasswords,
    repaint: Option<&egui::Context>,
    work: impl FnOnce(&RememberedPasswords) -> Result<T, StoreError> + Send + 'static,
) -> Reply<T> {
    let slot = Arc::new(Slot {
        value: Mutex::new(None),
        ready: Condvar::new(),
    });
    let filled = slot.clone();
    let store = store.clone();
    let repaint = repaint.cloned();
    let spawned = std::thread::Builder::new()
        .name("arcforge-credentials".into())
        .spawn(move || {
            let result = work(&store);
            if let Ok(mut value) = filled.value.lock() {
                *value = Some(result);
            }
            filled.ready.notify_all();
            if let Some(context) = repaint {
                context.request_repaint();
            }
        });
    if let Err(error) = spawned
        && let Ok(mut value) = slot.value.lock()
    {
        *value = Some(Err(StoreError::Unavailable(format!(
            "could not start a thread for the credential store: {error}"
        ))));
    }
    Reply(slot)
}

/// The answer, once. `None` while the thread is still working.
pub(super) fn poll<T>(reply: &Reply<T>) -> Option<Result<T, StoreError>> {
    reply.0.value.lock().ok()?.take()
}

impl<T> Reply<T> {
    /// Wait until the answer is there, for tests that step the workspace.
    #[cfg(test)]
    pub(super) fn wait(&self, timeout: std::time::Duration) -> bool {
        let Ok(value) = self.0.value.lock() else {
            return false;
        };
        self.0
            .ready
            .wait_timeout_while(value, timeout, |value| value.is_none())
            .is_ok_and(|(value, _)| value.is_some())
    }
}

/// The key of the archive at `archive`. The path is resolved first, so a
/// symbolic link or a relative spelling finds the item of the file itself.
pub(super) fn key(archive: &Path) -> Result<CredentialKey, StoreError> {
    CredentialKey::for_archive(archive).map_err(|error| {
        // The error of `canonicalize` names no path.
        StoreError::Failed(format!("could not resolve the archive's path: {error}"))
    })
}

/// Derive a Keychain account for the original, still unchanged disk file.
/// Both lookup and replacement run this on their own worker. Validate the
/// resolved path against the identity from open and use that exact path
/// without resolving the user's spelling again.
#[cfg(target_os = "macos")]
pub(super) fn activity_key(
    document: &super::jobs::PreparedDocument,
) -> Result<CredentialKey, StoreError> {
    let changed = || StoreError::Failed("the archive is no longer the file that was opened".into());
    let file = document.share_file.as_ref().ok_or_else(changed)?;
    file.bind(|path| {
        let canonical = std::fs::canonicalize(path).ok()?;
        Some((CredentialKey::of_canonical(&canonical), canonical))
    })
    .map_err(|_| changed())?
    .ok_or_else(changed)
}

/// A store call whose answer the workspace reports when it comes.
pub(super) struct StoreJob {
    pub reply: Reply<Done>,
    pub operation: Operation,
    /// The archive's name, for the status line; empty for Forget All.
    pub name: String,
}

/// What a store call was asked to do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Operation {
    Remember,
    Forget,
    ForgetAll,
    /// Remove a remembered password the archive refused, without a word
    /// unless the store fails.
    Discard,
}

/// What a finished store call did.
pub(super) enum Done {
    /// The password typed for the archive is remembered.
    Remembered,
    /// The archive's remembered password is removed; whether there was one.
    Forgot(bool),
    /// Every remembered password is removed; how many there were.
    ForgotAll(usize),
}

/// The Forget All Remembered Passwords confirmation on screen.
#[derive(Default)]
pub(super) struct ForgetAllDialog {
    alert: Option<(super::lifecycle::NativeAlertFuture, std::task::Waker)>,
}

/// The confirmation before every remembered password is removed.
pub(super) fn forget_all_alert(
    kind: StoreKind,
    appearance: arcforge_core::settings::Appearance,
) -> NativeAlert {
    let (question, action, access_key) = if cfg!(target_os = "macos") {
        (
            "Forget all archive passwords remembered in the keychain?",
            "Forget All",
            'F',
        )
    } else {
        (
            match kind {
                StoreKind::CredentialManager => {
                    "Forget all archive passwords remembered in Credential Manager?"
                }
                _ => "Forget all archive passwords remembered in the keyring?",
            },
            "Forget all",
            'F',
        )
    };
    NativeAlert {
        question: question.into(),
        detail: "ArcForge will ask for the password the next time you open an encrypted archive. Archives and other items in the store are not changed.".into(),
        details: None,
        actions: vec![AlertAction {
            label: action.into(),
            access_key,
        }],
        close_requested: None,
        loses_data: true,
        destructive: Some(0),
        document_close: false,
        kind: AlertKind::Warning,
        dismiss: Dismiss::Cancel,
        appearance,
    }
}

impl ArchiveWorkspace {
    /// Use the system's credential store for remembered archive passwords.
    /// The shell installs it once at startup; capture builds and tests
    /// install a store in memory.
    pub fn set_credential_store(&mut self, store: RememberedPasswords) {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return;
        }
        self.credentials = Some(store);
    }

    /// The kind of the installed store, for the shell's menu titles.
    pub fn credential_store(&self) -> Option<StoreKind> {
        self.credentials.as_ref().map(RememberedPasswords::kind)
    }

    /// Remember the password the session holds for `document`, after the
    /// user checked the choice to remember it and the archive accepted it.
    pub(super) fn remember_password(&mut self, path: &Path, password: Option<ArchivePassword>) {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return;
        }
        let (Some(store), Some(password)) = (&self.credentials, password) else {
            return;
        };
        let archive = path.to_path_buf();
        let reply = spawn(store, self.repaint.as_ref(), move |store| {
            store.remember(&key(&archive)?, &password)?;
            Ok(Done::Remembered)
        });
        self.store_jobs.push(StoreJob {
            reply,
            operation: Operation::Remember,
            name: archive_label(path),
        });
    }

    #[cfg(target_os = "macos")]
    pub(super) fn remember_activity_password(
        &mut self,
        document: Arc<super::jobs::PreparedDocument>,
        password: ArchivePassword,
    ) {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return;
        }
        let Some(store) = &self.credentials else {
            return;
        };
        let name = archive_label(document.snapshot.path());
        let reply = spawn(store, self.repaint.as_ref(), move |store| {
            store.remember(&activity_key(&document)?, &password)?;
            Ok(Done::Remembered)
        });
        self.store_jobs.push(StoreJob {
            reply,
            operation: Operation::Remember,
            name,
        });
    }

    /// Remove the remembered password of the archive at `path`, which the
    /// archive refused.
    pub(super) fn discard_remembered_password(&mut self, path: &Path) {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return;
        }
        let Some(store) = &self.credentials else {
            return;
        };
        let archive = path.to_path_buf();
        let reply = spawn(store, self.repaint.as_ref(), move |store| {
            Ok(Done::Forgot(store.forget(&key(&archive)?)?))
        });
        self.store_jobs.push(StoreJob {
            reply,
            operation: Operation::Discard,
            name: archive_label(path),
        });
    }

    /// Archive > Forget Remembered Password: remove the open archive's item.
    /// The session keeps the password while the archive stays open.
    pub(super) fn forget_remembered_password(&mut self) {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return;
        }
        let (Some(store), Some(document)) = (&self.credentials, &self.document) else {
            return;
        };
        let archive = document.snapshot.path().to_path_buf();
        let name = archive_label(&archive);
        let reply = spawn(store, self.repaint.as_ref(), move |store| {
            Ok(Done::Forgot(store.forget(&key(&archive)?)?))
        });
        self.status = format!(
            "Forgetting the password remembered in {} for “{name}”…",
            store.kind().name()
        );
        self.error = None;
        self.store_jobs.push(StoreJob {
            reply,
            operation: Operation::Forget,
            name,
        });
    }

    /// Archive > Forget All Remembered Passwords: confirm first.
    pub(super) fn request_forget_all_passwords(&mut self) {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return;
        }
        if self.credentials.is_some() && self.forget_all_dialog.is_none() {
            self.forget_all_dialog = Some(ForgetAllDialog::default());
        }
    }

    /// Whether the store can take a command now.
    /// The store names files: an archive inside another has no password
    /// of its own there (#54).
    pub(super) fn can_forget_remembered_password(&self) -> bool {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return false;
        }
        self.credentials.is_some() && self.document.is_some() && !self.levels.is_nested()
    }

    pub(super) fn can_forget_all_passwords(&self) -> bool {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return false;
        }
        self.credentials.is_some() && self.forget_all_dialog.is_none()
    }

    pub(super) fn service_forget_all<W>(&mut self, parent: &W, context: &egui::Context)
    where
        W: raw_window_handle::HasWindowHandle + raw_window_handle::HasDisplayHandle + ?Sized,
    {
        let kind = self.credential_store();
        let (Some(dialog), Some(kind)) = (&mut self.forget_all_dialog, kind) else {
            self.forget_all_dialog = None;
            return;
        };
        if dialog.alert.is_none() {
            dialog.alert = super::lifecycle::present_alert(
                &mut self.native_alerts,
                forget_all_alert(kind, self.appearance),
                parent,
            )
            .map(|future| {
                (
                    future,
                    std::task::Waker::from(Arc::new(PickerRepaint(context.clone()))),
                )
            });
            if dialog.alert.is_none() {
                self.forget_all_dialog = None;
                self.error =
                    Some("Could not show the confirmation to forget the passwords.".into());
                return;
            }
        }
        let (future, waker) = dialog.alert.as_mut().expect("alert was presented");
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        self.forget_all_dialog = None;
        match answer {
            NativeAlertAnswer::Action(0) => {
                if let Some(store) = &self.credentials {
                    let reply = spawn(store, Some(context), |store| {
                        Ok(Done::ForgotAll(store.forget_all()?))
                    });
                    self.status =
                        format!("Forgetting the passwords remembered in {}…", kind.name());
                    self.error = None;
                    self.store_jobs.push(StoreJob {
                        reply,
                        operation: Operation::ForgetAll,
                        name: String::new(),
                    });
                }
            }
            NativeAlertAnswer::Unavailable(reason) => {
                self.error = Some(escape_display(&format!(
                    "Could not forget the passwords: {reason}"
                )));
            }
            _ => {}
        }
        context.request_repaint();
    }

    /// Report the store calls that finished.
    pub(super) fn service_store_jobs(&mut self) {
        let Some(kind) = self.credential_store() else {
            self.store_jobs.clear();
            return;
        };
        let mut index = 0;
        while index < self.store_jobs.len() {
            let Some(result) = poll(&self.store_jobs[index].reply) else {
                index += 1;
                continue;
            };
            let StoreJob {
                operation, name, ..
            } = self.store_jobs.remove(index);
            match result {
                // Added to what the status line says about the archive.
                Ok(Done::Remembered) => {
                    let note = format!("Password remembered in {}", kind.name());
                    if self.status.is_empty() {
                        self.status = note;
                    } else {
                        self.status = format!("{} · {note}", self.status.trim_end_matches('.'));
                    }
                }
                Ok(Done::Forgot(_)) if operation == Operation::Discard => {}
                Ok(Done::Forgot(true)) => {
                    self.status = format!(
                        "Forgot the password remembered in {} for “{name}”.",
                        kind.name()
                    );
                }
                Ok(Done::Forgot(false)) => {
                    self.status = format!(
                        "No password for “{name}” was remembered in {}.",
                        kind.name()
                    );
                }
                Ok(Done::ForgotAll(count)) => {
                    self.status = match count {
                        0 => format!("No archive passwords were remembered in {}.", kind.name()),
                        1 => format!("Forgot 1 archive password remembered in {}.", kind.name()),
                        count => format!(
                            "Forgot {count} archive passwords remembered in {}.",
                            kind.name()
                        ),
                    };
                }
                Err(error) => {
                    eprintln!("arcforge: credential store: {error}");
                    self.error = Some(escape_display(&store_failure(
                        kind, &error, operation, &name,
                    )));
                }
            }
        }
    }

    /// Whether a store call is still running, for tests.
    #[cfg(test)]
    pub(super) fn wait_for_store(&self) {
        let timeout = std::time::Duration::from_secs(10);
        for job in &self.store_jobs {
            assert!(
                job.reply.wait(timeout),
                "the credential store did not answer"
            );
        }
        if let Some(super::password_prompt::Pending::Lookup { reply, .. }) = &self.password_prompt {
            assert!(reply.wait(timeout), "the credential store did not answer");
        }
    }
}

/// What the window says when the store refused a call. The store's own
/// message goes to the log only.
fn store_failure(kind: StoreKind, error: &StoreError, operation: Operation, name: &str) -> String {
    let why = match error {
        StoreError::Locked => format!("{} is locked", kind.title()),
        StoreError::Unavailable(_) | StoreError::Failed(_) => {
            format!("{} cannot be used now", kind.title())
        }
    };
    match operation {
        Operation::Remember => format!(
            "The password for “{name}” was not remembered: {why}. ArcForge keeps it only while the archive is open."
        ),
        Operation::Forget | Operation::Discard => {
            format!("The password remembered for “{name}” was not forgotten: {why}.")
        }
        Operation::ForgetAll => format!("The remembered passwords were not forgotten: {why}."),
    }
}
