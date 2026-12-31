//! Asking for an archive password (#49), described without a toolkit so
//! each desktop shell shows its own dialog: an AppKit sheet with a secure
//! text field on macOS, a Win32 dialog with a password edit control on
//! Windows, and the GTK helper's password alert, or kdialog or zenity, on
//! Linux. The workspace never draws a password field itself.
//!
//! A shell answers with the text typed. The workspace turns it into an
//! [`ArchivePassword`] at once, moving the buffer, and gives it to the
//! document's session on the worker; nothing else keeps it, unless the user
//! checks the prompt's choice to remember it in the system's credential
//! store. Before asking, the workspace tries a password remembered there
//! once, on the store's own thread, and says so in the status line; a wrong
//! one asks with the remember choice checked, so the right one replaces it.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::credentials::{StoreError, StoreKind};
use arcforge_core::archive::{
    ArchiveError, ArchivePassword, EntryId, PasswordEvidence, PasswordStatus,
};
use arcforge_core::jobs::JobId;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use zeroize::Zeroizing;

use super::credentials::{self, Reply};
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
    /// The choice to remember the password in the system's credential
    /// store, a native check box; `None` without a store.
    pub remember: Option<RememberChoice>,
    /// For a new password: a Suggest button, a reveal toggle and a live
    /// indicator of whether the two fields match.
    pub aids: Option<NewPasswordAids>,
}

/// A check box that keeps the password in the system's store.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RememberChoice {
    /// The label, naming the store as the platform does.
    pub label: &'static str,
    /// Checked when the prompt opens. Remembering is opt-in, so only a
    /// prompt that replaces a wrong remembered password starts checked.
    pub checked: bool,
}

/// What a new-password dialog offers besides its two fields.
#[derive(Clone, Debug)]
pub struct NewPasswordAids {
    /// The button that fills both fields with a suggestion.
    pub suggest_label: &'static str,
    /// The check box that shows the fields' text, where the platform's
    /// password field has no reveal control of its own.
    pub reveal_label: &'static str,
    /// The indicator's text while the fields agree, and while they differ.
    pub matching: &'static str,
    pub differing: &'static str,
    /// Makes a suggestion; see [`Suggest`].
    pub suggest: Suggest,
}

/// Makes a passphrase suggestion for the Suggest button, from the system's
/// random source: six words of a built-in list (see
/// `arcforge_core::archive::passphrase`). `None` when the random source
/// failed. The text is zeroed when dropped and never logged.
#[derive(Clone)]
pub struct Suggest(Arc<dyn Fn() -> Option<Zeroizing<String>> + Send + Sync>);

impl Suggest {
    pub fn new(make: impl Fn() -> Option<Zeroizing<String>> + Send + Sync + 'static) -> Self {
        Self(Arc::new(make))
    }

    /// A suggestion from `arcforge_core::archive::passphrase`.
    pub fn passphrase() -> Self {
        Self::new(|| {
            arcforge_core::archive::passphrase::suggest()
                .map(arcforge_core::archive::passphrase::Passphrase::into_text)
                .ok()
        })
    }

    pub fn make(&self) -> Option<Zeroizing<String>> {
        (self.0)()
    }
}

impl std::fmt::Debug for Suggest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Suggest")
    }
}

/// What the user did with a [`PasswordRequest`].
pub enum PasswordAnswer {
    /// The text typed, and the second field's when the request confirms.
    /// The buffers are zeroed when dropped.
    Typed {
        password: Zeroizing<String>,
        confirmation: Option<Zeroizing<String>>,
        /// The remember check box was checked.
        remember: bool,
    },
    Cancel,
    /// The dialog could not be shown; the reason goes to the log.
    Unavailable(String),
}

impl std::fmt::Debug for PasswordAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Typed {
                confirmation,
                remember,
                ..
            } => f
                .debug_struct("Typed")
                .field("password", &"<redacted>")
                .field("confirmation", &confirmation.as_ref().map(|_| "<redacted>"))
                .field("remember", remember)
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
    /// Whether the user checked the choice to remember the password.
    pub(super) fn remember(&self) -> bool {
        matches!(self, Self::Typed { remember: true, .. })
    }

    /// Check the typed text and make it a password, moving the buffer.
    /// `confirmed` requires the second field, for a new password; an
    /// answer without it counts as a mismatch.
    pub(super) fn entered(self, confirmed: bool) -> Option<Entered> {
        let Self::Typed {
            mut password,
            confirmation,
            ..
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
    /// The archive refused the password remembered in the store.
    Remembered(StoreKind, PasswordEvidence),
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
            Self::Remembered(StoreKind::Keychain, _) => {
                "The password remembered in the keychain does not open the archive. Enter the password."
            }
            Self::Remembered(StoreKind::CredentialManager, _) => {
                "The password remembered in Credential Manager does not open the archive. Enter the password."
            }
            Self::Remembered(StoreKind::SecretService, _) => {
                "The password remembered in the keyring does not open the archive. Enter the password."
            }
            Self::Empty => "Enter the password, or choose Cancel.",
            Self::Mismatch => "The passwords do not match. Try again.",
        }
    }
}

/// An extraction checks a password that nothing has proved before its first
/// output, and a wrong one is asked for again. The Windows workspace does not
/// do it yet; its own work (#1200) turns this on.
pub(super) const CHECKED_BEFORE_EXTRACTION: bool = !cfg!(windows);

/// Where a password came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Source {
    /// Typed into the prompt; `remember` when the user checked the choice
    /// to keep it in the store.
    Typed { remember: bool },
    /// Found in the store, tried once without asking.
    Remembered(StoreKind),
    /// The one of the preset of an extraction, also in the store and tried
    /// once (#48). It belongs to the preset, so a refusal leaves it there.
    Preset(StoreKind),
}

impl Source {
    /// The store the password came from.
    fn store(self) -> Option<StoreKind> {
        match self {
            Self::Remembered(kind) | Self::Preset(kind) => Some(kind),
            Self::Typed { .. } => None,
        }
    }
}

/// A password the store had, and whether it is the one of the preset.
pub(super) struct Found {
    password: ArchivePassword,
    of_preset: bool,
}

/// What the store said when the workspace looked for a remembered
/// password, added to the prompt's detail.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StoreNote {
    /// Locked, and not unlocked: the password can still be remembered.
    Locked(StoreKind),
    /// Unusable: the password is kept for the session only.
    Unavailable(StoreKind),
}

impl StoreNote {
    fn of(kind: StoreKind, error: &StoreError) -> Self {
        match error {
            StoreError::Locked => Self::Locked(kind),
            StoreError::Unavailable(_) | StoreError::Failed(_) => Self::Unavailable(kind),
        }
    }

    fn text(self) -> String {
        match self {
            Self::Locked(kind) => format!(
                "{} is locked, so ArcForge could not look for a remembered password.",
                kind.title()
            ),
            Self::Unavailable(kind) => format!(
                "{} cannot be used now, so the password cannot be remembered.",
                kind.title()
            ),
        }
    }
}

/// The check box's label on each platform, from the store's kind.
fn remember_choice(kind: StoreKind, checked: bool) -> RememberChoice {
    RememberChoice {
        label: kind.remember_label(),
        checked,
    }
}

/// The Suggest button, reveal toggle and match indicator of a new-password
/// dialog, in each platform's wording.
pub(super) fn new_password_aids() -> NewPasswordAids {
    NewPasswordAids {
        suggest_label: if cfg!(target_os = "macos") {
            "Suggest Password"
        } else {
            "Suggest"
        },
        reveal_label: if cfg!(target_os = "macos") {
            "Show Password"
        } else {
            "Show password"
        },
        matching: "The passwords match.",
        differing: "The passwords do not match.",
        suggest: Suggest::passphrase(),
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
    /// Unlock the pinned source of an extraction that waits in Activity.
    BackgroundExtraction {
        job: JobId,
        document: Arc<PreparedDocument>,
    },
    /// Open an entry of `parent` whose list of entries is encrypted as an
    /// archive (#54). `generation` is the parent's when the open failed.
    OpenNested {
        parent: Arc<PreparedDocument>,
        entry: arcforge_core::archive::nesting::NestedEntry,
        generation: u64,
    },
}

/// The action that found it needed a password, repeated once the session
/// has it, or that found it needed more memory than is available, repeated
/// once the user allows it.
pub(super) enum Resume {
    Preview(EntryId),
    /// A preview the user asked for with Load Preview.
    LoadPreview(EntryId, super::PreviewOrigin),
    /// The explicit preparation of a private, seekable Hex preview.
    PrepareHexPreview(EntryId),
    #[cfg(target_os = "macos")]
    PrepareSystemPdf(EntryId),
    OpenFile {
        entry: EntryId,
        handoff: Arc<super::open_file::Handoff>,
        status: String,
    },
    Extract,
    Test,
    ConvertArchive(Box<super::conversion::Request>),
    HashEntry(EntryId),
    /// The inspector reads an encrypted AppleDouble file's metadata (#554).
    AppleDouble(EntryId),
    /// A save writes encrypted files again with the session's password
    /// (#507).
    Save {
        destination: super::jobs::SaveDestination,
        review_timeout: Option<std::time::Duration>,
    },
    /// Open an encrypted entry as an archive in the window (#54).
    OpenNested(arcforge_core::archive::nesting::NestedEntry),
    /// Run a queued operation again (#46); it keeps its own document.
    Job(arcforge_core::jobs::JobId),
    /// Cut or copied rows can be extracted for other apps (#55).
    Transfer,
    /// The item of this name was dragged out (#1065). Only the user can
    /// drag it again.
    Drag(String),
}

/// The password prompt, from the request to the worker taking the answer.
pub(super) enum Pending {
    /// Looking for a password remembered in the store, on its thread,
    /// before asking.
    Lookup {
        purpose: Purpose,
        kind: StoreKind,
        reply: Reply<Option<Found>>,
        /// The archive's own password was found before and refused, so this
        /// looks for the one of the preset only.
        refused: Option<Retry>,
    },
    Ask {
        purpose: Purpose,
        retry: Option<Retry>,
        note: Option<StoreNote>,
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
        /// The prompt showed the choice to remember; an answer from one
        /// that did not is never remembered.
        offered_remember: bool,
    },
    /// Answered; waits for the worker to finish what it is doing, so the
    /// prompt never cancels an unrelated job.
    Ready {
        purpose: Purpose,
        password: ArchivePassword,
        source: Source,
    },
}

impl Pending {
    pub(super) fn purpose(&self) -> &Purpose {
        match self {
            Self::Lookup { purpose, .. }
            | Self::Ask { purpose, .. }
            | Self::Asking { purpose, .. }
            | Self::Ready { purpose, .. } => purpose,
        }
    }
}

/// A file opening with a password, kept until the open finishes to say
/// where the password came from, to remember it, or to ask again.
pub(super) struct OpenAttempt {
    pub path: PathBuf,
    pub generation: u64,
    pub source: Source,
}

/// Whether to ask for a password before reading `entries` of `document`: one
/// is encrypted, or one did not decode in a format that does not mark
/// encrypted files.
pub(super) fn needed<'a>(
    document: &PreparedDocument,
    mut entries: impl Iterator<Item = &'a arcforge_core::archive::ArchiveEntry>,
) -> bool {
    let missing = document.snapshot.password_status() == PasswordStatus::Missing;
    entries.any(|entry| {
        !entry.is_directory
            && (missing && entry.encrypted || document.snapshot.may_need_password(entry.id))
    })
}

/// Whether to ask for a password before reading the entry `id`.
pub(super) fn needed_for(document: &PreparedDocument, id: EntryId) -> bool {
    needed(document, document.entry(id).into_iter())
}

/// Whether the entry `id` is encrypted and cannot be read yet.
pub(super) fn locked(document: &PreparedDocument, id: EntryId) -> bool {
    document.snapshot.password_status() == PasswordStatus::Missing
        && document
            .entry(id)
            .is_some_and(|entry| entry.encrypted && !entry.is_directory)
}

/// Whether the file `id` can be copied out of the archive. A password that
/// is still missing is asked for when the copy starts.
pub(super) fn check_file(document: &PreparedDocument, id: EntryId) -> Result<(), ArchiveError> {
    match document
        .snapshot
        .check_entry(super::EntryAccess::Extract, id)
    {
        Err(ArchiveError::PasswordRequired { .. }) if needed_for(document, id) => Ok(()),
        checked => checked,
    }
}

impl Purpose {
    fn request(
        &self,
        retry: Option<Retry>,
        note: Option<StoreNote>,
        store: Option<StoreKind>,
        checked: bool,
        appearance: arcforge_core::settings::Appearance,
    ) -> PasswordRequest {
        let (name, detail) = match self {
            Self::Open { path, .. } => (
                archive_label(path),
                "Its list of files is encrypted. ArcForge keeps the password only while the archive is open.",
            ),
            Self::OpenNested { .. } => (
                self.name(),
                "Its list of files is encrypted. ArcForge keeps the password only while the archive is open in this window.",
            ),
            Self::Unlock { document, .. }
                if document.snapshot.password_status() == PasswordStatus::Unmarked =>
            {
                (
                    self.name(),
                    "A file in it does not match its checksum. It is damaged, or it has a password: the archive does not say which. ArcForge keeps the password until you close the archive.",
                )
            }
            // Only the comment is encrypted: a save writes it again.
            Self::Unlock { document, .. }
                if !document
                    .snapshot
                    .entries
                    .iter()
                    .any(|entry| entry.encrypted && !entry.is_directory) =>
            {
                (
                    self.name(),
                    "Its comment is encrypted, and saving writes it again with the password. ArcForge keeps the password until you close the archive.",
                )
            }
            Self::Unlock { .. } => (
                self.name(),
                "Its files are encrypted. ArcForge uses the password for every file in this archive until you close it.",
            ),
            Self::BackgroundExtraction { .. } => (
                self.name(),
                "Its background extraction is waiting for its password. ArcForge keeps the password in the archive session.",
            ),
        };
        let mut detail = retry.map_or(detail, Retry::text).to_owned();
        if let Some(note) = note {
            detail.push(' ');
            detail.push_str(&note.text());
        }
        // A job can belong to another document. Never inherit consent
        // from the foreground prompt, even on a Keychain retry.
        if cfg!(target_os = "macos") && self.background_extraction() {
            detail.push_str(" Cancel leaves the extraction waiting in Activity.");
        }
        let checked = !self.background_extraction()
            && (matches!(retry, Some(Retry::Remembered(..))) || (retry.is_some() && checked));
        // A password for an archive inside another is never remembered:
        // the store names a file, and it belongs to that layer (#54).
        let remember = store
            .filter(|_| self.can_use_store())
            .map(|kind| remember_choice(kind, checked));
        PasswordRequest {
            heading: format!("Enter the password for “{name}”."),
            detail,
            retry: retry.is_some(),
            field: FIELD,
            confirm: None,
            accept: ACCEPT,
            cancel: CANCEL,
            appearance,
            close_requested: None,
            remember,
            aids: None,
        }
    }

    /// The archive the password is for.
    fn path(&self) -> &std::path::Path {
        match self {
            Self::Open { path, .. } => path,
            Self::Unlock { document, .. } | Self::BackgroundExtraction { document, .. } => {
                document.snapshot.path()
            }
            Self::OpenNested { parent, .. } => parent.snapshot.path(),
        }
    }

    /// The password is for an archive inside another one, which the
    /// store of remembered passwords does not name.
    fn nested(&self) -> bool {
        match self {
            Self::Open { .. } => false,
            Self::Unlock { document, .. } | Self::BackgroundExtraction { document, .. } => document
                .snapshot
                .location
                .as_ref()
                .is_some_and(arcforge_core::archive::SourceLocation::is_nested),
            Self::OpenNested { .. } => true,
        }
    }

    fn background_extraction(&self) -> bool {
        matches!(self, Self::BackgroundExtraction { .. })
    }

    fn can_use_store(&self) -> bool {
        if self.nested() {
            return false;
        }
        #[cfg(target_os = "macos")]
        if let Self::BackgroundExtraction { document, .. } = self {
            return document.share_file.is_some()
                && document.snapshot.verifies_extraction_password();
        }
        !self.background_extraction()
    }

    fn name(&self) -> String {
        match self {
            Self::Open { path, .. } => archive_label(path),
            Self::Unlock { document, .. } | Self::BackgroundExtraction { document, .. } => {
                super::nested::level_label(&document.snapshot)
            }
            // “inner.rar” in “outer.zip”: the heading quotes the name once.
            Self::OpenNested { parent, entry, .. } => format!(
                "{}” in “{}",
                super::bounded_display(entry.file_name()),
                super::nested::level_label(&parent.snapshot)
            ),
        }
    }
}

/// An unlock the worker is running, kept to ask again or resume.
pub(super) struct Unlocking {
    pub ticket: super::jobs::Ticket,
    pub document: Arc<PreparedDocument>,
    pub entry: Option<EntryId>,
    pub resume: Resume,
    pub source: Source,
}

impl ArchiveWorkspace {
    /// Ask for a password, unless a prompt is already on screen. Without a
    /// native prompt the window says what is missing.
    pub(super) fn ask_password(&mut self, purpose: Purpose, retry: Option<Retry>) {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return;
        }
        let name = purpose.name();
        if let Purpose::Unlock { document, .. } = &purpose {
            document.snapshot.password_was_asked();
        }
        if self.native_passwords.is_none() {
            self.status = format!("“{name}” needs its password.");
            self.error = Some(
                "ArcForge cannot show a password prompt on this desktop. Use afc with --ask-password."
                    .into(),
            );
            return;
        }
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
            self.status = format!("Enter the password for “{name}”.");
            close.store(true, Ordering::Relaxed);
            *withdrawn = true;
            *next = Some(Box::new((purpose, retry)));
            return;
        }
        if retry.is_none() && !purpose.background_extraction() {
            self.remember_checked = false;
            self.password_store_unusable = false;
        }
        // The first time an action needs the password, a remembered one is
        // tried once before asking. A retry never looks again, so a wrong
        // remembered password costs one attempt.
        if retry.is_none() && purpose.can_use_store() && self.credentials.is_some() {
            self.look_up_password(purpose, None);
            return;
        }
        self.status = format!("Enter the password for “{name}”.");
        self.password_prompt = Some(Pending::Ask {
            purpose,
            retry,
            note: None,
        });
    }

    /// Look in the store for a password to try before asking: the archive's
    /// own, which was accepted before, or else the one of the preset of this
    /// extraction (#48). When the archive `refused` its own, only the
    /// preset's is left.
    fn look_up_password(&mut self, purpose: Purpose, refused: Option<Retry>) {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return;
        }
        let Some(store) = &self.credentials else {
            return;
        };
        let kind = store.kind();
        self.status = format!(
            "Looking for the password for “{}” in {}…",
            purpose.name(),
            kind.name()
        );
        let path = refused.is_none().then(|| purpose.path().to_path_buf());
        #[cfg(target_os = "macos")]
        let pinned = match &purpose {
            Purpose::BackgroundExtraction { document, .. } => Some(Arc::clone(document)),
            _ => None,
        };
        // A background job owns a pinned archive, never the active
        // document's extraction sheet or its preset.
        let preset = if purpose.background_extraction() {
            None
        } else {
            self.extraction_preset_password()
        };
        let reply = credentials::spawn(store, self.repaint.as_ref(), move |store| {
            #[cfg(target_os = "macos")]
            if let Some(document) = pinned {
                return Ok(store
                    .find(&credentials::activity_key(&document)?)?
                    .map(|password| Found {
                        password,
                        of_preset: false,
                    }));
            }
            if let Some(path) = path
                && let Some(password) = store.find(&credentials::key(&path)?)?
            {
                return Ok(Some(Found {
                    password,
                    of_preset: false,
                }));
            }
            let Some(id) = preset else {
                return Ok(None);
            };
            let key = arcforge_core::archive::credentials::CredentialKey::for_preset(&id);
            Ok(store.find(&key)?.map(|password| Found {
                password,
                of_preset: true,
            }))
        });
        self.password_prompt = Some(Pending::Lookup {
            purpose,
            kind,
            reply,
            refused,
        });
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
        self.password_open = None;
    }

    /// Close only the prompt for the stopped extraction. Its pending reply
    /// must never unlock the archive or interfere with a foreground prompt.
    pub(super) fn withdraw_background_password(&mut self, job: JobId) {
        if !self.password_prompt.as_ref().is_some_and(|pending| {
            matches!(pending.purpose(), Purpose::BackgroundExtraction { job: asked, .. } if *asked == job)
        }) {
            return;
        }
        if let Some(Pending::Asking {
            close, withdrawn, ..
        }) = &mut self.password_prompt
        {
            close.store(true, Ordering::Relaxed);
            *withdrawn = true;
        } else {
            self.password_prompt = None;
        }
    }

    /// The worker's task was canceled: an unlock it was running is lost,
    /// and the action that asked is not repeated.
    pub(super) fn unlock_canceled(&mut self) {
        if let Some(unlocking) = self.unlocking.take() {
            self.status = format!(
                "The password for “{}” was not checked.",
                super::nested::level_label(&unlocking.document.snapshot)
            );
        }
    }

    /// A password prompt is waiting, on screen, or waiting for the worker.
    pub(super) fn password_pending(&self) -> bool {
        self.password_prompt.is_some() || self.unlocking.is_some()
    }

    /// The prompt is on the screen, over the window.
    pub(super) fn password_on_screen(&self) -> bool {
        matches!(self.password_prompt, Some(Pending::Asking { .. }))
            || self
                .new_archive
                .as_ref()
                .is_some_and(super::new_archive::NewArchive::password_prompt_open)
            || self
                .archive_password
                .as_ref()
                .is_some_and(super::archive_password::Dialog::on_screen)
            || self.preset_work.asking()
    }

    /// Present the prompt, take its answer, and hand the password to the
    /// worker when it is free.
    pub(super) fn service_password_prompt<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if !self.has(arcforge_core::EditionFeature::Passwords) {
            return;
        }
        if let Some((document, resume)) = self.resume_after_unlock.take() {
            self.resume(&document, resume, context);
            // The action's own status follows the word that a remembered
            // password was used, so the attempt stays visible.
            if let Some(note) = self.resume_note.take()
                && !self.status.starts_with(&note)
            {
                self.status = format!("{note} {}", self.status);
            }
        }
        self.service_password_lookup(context);
        if !self.show_open_path
            && matches!(self.password_prompt, Some(Pending::Ask { .. }))
            && let Some(Pending::Ask {
                purpose,
                retry,
                note,
            }) = self.password_prompt.take()
        {
            // An unusable store offers no choice to remember, also when a
            // wrong password asks again.
            #[cfg(target_os = "macos")]
            let note = if let Purpose::BackgroundExtraction { job, .. } = &purpose {
                note.or_else(|| self.operations.activity_store_note(*job))
            } else {
                note
            };
            let store = self
                .credentials
                .as_ref()
                .filter(|_| {
                    if purpose.background_extraction() {
                        !matches!(note, Some(StoreNote::Unavailable(_)))
                    } else {
                        !self.password_store_unusable
                    }
                })
                .map(|store| store.kind());
            let Some(present) = &mut self.native_passwords else {
                return;
            };
            let mut request =
                purpose.request(retry, note, store, self.remember_checked, self.appearance);
            let close = Arc::new(AtomicBool::new(false));
            request.close_requested = Some(close.clone());
            // Scenes 74 and 81 report the request the shell was given.
            #[cfg(feature = "native-capture")]
            {
                self.capture_unlock_prompt_request = Some(request.clone());
            }
            let offered_remember = request.remember.is_some();
            let future = present(request, AlertParent::of(parent));
            let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
            self.password_prompt = Some(Pending::Asking {
                purpose,
                future,
                waker,
                close,
                withdrawn: false,
                next: None,
                offered_remember,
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
                offered_remember,
                ..
            }) = self.password_prompt.take()
        {
            if withdrawn {
                // Dropping the answer clears whatever was typed.
                drop(answer);
                if let Some(next) = next {
                    let (purpose, retry) = *next;
                    self.password_prompt = Some(Pending::Ask {
                        purpose,
                        retry,
                        note: None,
                    });
                    context.request_repaint();
                }
            } else {
                self.password_answered(purpose, answer, offered_remember);
            }
        }
        // The worker cancels its current task when another is submitted,
        // and refuses one while a file job or a modal review runs, so the
        // password waits for both.
        let ready = matches!(self.password_prompt, Some(Pending::Ready { ref purpose, .. })
            if purpose.background_extraction() || self.current.is_none() && self.workspace_idle());
        if ready {
            let Some(Pending::Ready {
                purpose,
                password,
                source,
            }) = self.password_prompt.take()
            else {
                return;
            };
            self.use_password(purpose, password, source, context);
        }
    }

    /// After a file opened with a password: say where the password came
    /// from, and remember a typed one the user chose to remember.
    pub(super) fn opened_with_password(&mut self) {
        let Some(attempt) = self
            .password_open
            .take()
            .filter(|attempt| attempt.generation == self.generation)
        else {
            return;
        };
        self.password_source = Some((self.document_token, attempt.source));
        match attempt.source {
            Source::Remembered(kind) | Source::Preset(kind) => {
                let note = format!("Used the password remembered in {}.", kind.name());
                self.status = if self.status.is_empty() {
                    note
                } else {
                    format!("{note} {}", self.status)
                };
            }
            Source::Typed { remember: true } => {
                let password = self
                    .document
                    .as_ref()
                    .and_then(|document| document.snapshot.password_for_reopen());
                self.remember_password(&attempt.path, password);
            }
            Source::Typed { remember: false } => {}
        }
    }

    /// Take the store's answer about a remembered password: try it, or
    /// ask with what the store said.
    fn service_password_lookup(&mut self, context: &egui::Context) {
        let Some(Pending::Lookup { reply, .. }) = &self.password_prompt else {
            return;
        };
        let Some(found) = credentials::poll(reply) else {
            return;
        };
        let Some(Pending::Lookup {
            purpose,
            kind,
            refused,
            ..
        }) = self.password_prompt.take()
        else {
            return;
        };
        let name = purpose.name();
        #[cfg(target_os = "macos")]
        if let Purpose::BackgroundExtraction { job, .. } = &purpose {
            self.operations.set_activity_store_note(
                *job,
                found.as_ref().err().map(|error| StoreNote::of(kind, error)),
            );
        }
        match found {
            Ok(Some(found)) => {
                self.status = format!(
                    "Trying the password remembered in {} for “{name}”…",
                    kind.name()
                );
                self.password_prompt = Some(Pending::Ready {
                    purpose,
                    password: found.password,
                    source: if found.of_preset {
                        Source::Preset(kind)
                    } else {
                        Source::Remembered(kind)
                    },
                });
            }
            Ok(None) => {
                self.status = format!("Enter the password for “{name}”.");
                self.password_prompt = Some(Pending::Ask {
                    purpose,
                    retry: refused,
                    note: None,
                });
            }
            Err(error) => {
                eprintln!("arcforge: looking for a remembered password: {error}");
                self.status = format!("Enter the password for “{name}”.");
                let note = StoreNote::of(kind, &error);
                if !purpose.background_extraction() {
                    self.password_store_unusable = matches!(note, StoreNote::Unavailable(_));
                }
                self.password_prompt = Some(Pending::Ask {
                    purpose,
                    retry: refused,
                    note: Some(note),
                });
            }
        }
        context.request_repaint();
    }

    fn password_answered(
        &mut self,
        purpose: Purpose,
        answer: PasswordAnswer,
        offered_remember: bool,
    ) {
        let name = purpose.name();
        if let PasswordAnswer::Unavailable(reason) = &answer {
            eprintln!("arcforge: the password prompt could not be shown: {reason}");
            self.status = format!("“{name}” needs its password.");
            self.error = Some(
                "ArcForge could not show a password prompt. Use afc with --ask-password.".into(),
            );
            return;
        }
        let remember = answer.remember() && offered_remember && self.credentials.is_some();
        if !purpose.background_extraction() {
            self.remember_checked = remember;
        }
        match answer.entered(false) {
            Some(Entered::Password(password)) => {
                self.status = format!("Checking the password for “{name}”…");
                self.password_prompt = Some(Pending::Ready {
                    purpose,
                    password,
                    source: Source::Typed { remember },
                });
            }
            Some(Entered::Empty) => {
                self.password_prompt = Some(Pending::Ask {
                    purpose,
                    retry: Some(Retry::Empty),
                    note: None,
                });
            }
            Some(Entered::Mismatch) | None => {
                self.status = match purpose {
                    Purpose::Open { .. } | Purpose::OpenNested { .. } => {
                        format!("“{name}” was not opened without its password.")
                    }
                    Purpose::Unlock { .. } => {
                        format!("Nothing was read from “{name}” without its password.")
                    }
                    Purpose::BackgroundExtraction { .. } => {
                        format!(
                            "The extraction of “{name}” is waiting for its password in Activity."
                        )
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
        source: Source,
        context: &egui::Context,
    ) {
        let name = purpose.name();
        match purpose {
            Purpose::Open {
                path,
                generation,
                open_as,
            } => {
                if !self.can_resume_open(generation, &path) {
                    self.status = format!("“{name}” was not opened: another archive was opened.");
                    return;
                }
                if !self.workspace_idle() {
                    self.status =
                        format!("“{name}” was not opened: wait for the current task to finish.");
                    return;
                }
                self.open_document_with(path.clone(), Some(password), open_as, context);
                if self.current.is_some() {
                    self.password_open = Some(OpenAttempt {
                        path,
                        generation: self.generation,
                        source,
                    });
                    if let Source::Remembered(kind) = source {
                        self.status = format!(
                            "Opening “{name}” with the password remembered in {}…",
                            kind.name()
                        );
                    }
                }
            }
            Purpose::OpenNested {
                parent,
                entry,
                generation,
            } => {
                if generation != self.generation
                    || !self
                        .document
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(current, &parent))
                {
                    self.status =
                        format!("“{name}” was not opened: the window shows another archive.");
                    return;
                }
                if !self.workspace_idle() {
                    self.status =
                        format!("“{name}” was not opened: wait for the current task to finish.");
                    return;
                }
                self.submit_nested_open(parent, entry, Some(password), None, context);
            }
            Purpose::BackgroundExtraction { job, document } => {
                self.check_background_extraction_password(
                    job,
                    document,
                    password,
                    #[cfg(target_os = "macos")]
                    source,
                );
                context.request_repaint();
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
                        before_extraction: false,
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
                        source,
                    });
                    if let Some(kind) = source.store() {
                        self.status = format!(
                            "Trying the password remembered in {} for “{name}”…",
                            kind.name()
                        );
                    }
                } else {
                    self.status = format!("The password for “{name}” was not checked.");
                }
            }
        }
    }

    /// Remember the typed password the user chose to keep, once the
    /// archive has checked it: at once where the format has a check value,
    /// otherwise after a file decrypted with it and matched its checksum.
    /// A password that only seemed to work is never stored.
    fn remember_if_checked(&mut self) {
        let Some(token) = self.remember_when_checked else {
            return;
        };
        let Some(document) = self
            .document
            .clone()
            .filter(|_| token == self.document_token)
        else {
            self.remember_when_checked = None;
            return;
        };
        if document.snapshot.password_status() != PasswordStatus::Checked {
            return;
        }
        self.remember_when_checked = None;
        self.remember_password(
            document.snapshot.path(),
            document.snapshot.password_for_reopen(),
        );
    }

    /// The worker checked the password: repeat the action, or ask again.
    pub(super) fn finish_unlock(&mut self, unlocking: Unlocking, result: Result<(), ArchiveError>) {
        let Unlocking {
            document,
            entry,
            resume,
            source,
            ..
        } = unlocking;
        // Inside another archive, the child the password was for.
        let name = super::nested::level_label(&document.snapshot);
        match result {
            Ok(()) => {
                self.status = match source.store() {
                    Some(kind) => format!(
                        "Used the password remembered in {} for “{name}”.",
                        kind.name()
                    ),
                    None => format!("Password accepted for “{name}”."),
                };
                self.remember_when_checked =
                    (source == Source::Typed { remember: true }).then_some(self.document_token);
                self.password_source = Some((self.document_token, source));
                self.remember_if_checked();
                self.resume_note = source.store().map(|_| self.status.clone());
                self.resume_after_unlock = Some((document, resume));
            }
            Err(ArchiveError::WrongPassword { evidence, .. }) => {
                let retry = match source.store() {
                    Some(kind) => Retry::Remembered(kind, evidence),
                    None => Retry::Wrong(evidence),
                };
                let purpose = Purpose::Unlock {
                    document,
                    entry,
                    resume,
                };
                match source {
                    Source::Preset(_) => self.extraction_preset_password_refused(),
                    // The preset's has its turn before anyone is asked.
                    Source::Remembered(_) if self.extraction_preset_password().is_some() => {
                        self.look_up_password(purpose, Some(retry));
                        return;
                    }
                    _ => {}
                }
                self.ask_password(purpose, Some(retry));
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
    pub(super) fn resume(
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
                    self.preview_selected(context);
                }
            }
            Resume::LoadPreview(entry, origin) => {
                if self.selected == Some(entry) {
                    self.load_preview(origin, context);
                }
            }
            Resume::PrepareHexPreview(entry) => {
                self.load_range_page(document, entry, None, 0, context);
            }
            #[cfg(target_os = "macos")]
            Resume::PrepareSystemPdf(entry) => {
                self.load_quick_look_pdf(&document, entry, context);
            }
            Resume::OpenFile {
                entry,
                handoff,
                status,
            } => self.submit_open_file(document, entry, handoff, &status, context),
            Resume::Extract => self.start_extraction(context),
            Resume::Test => self.start_test(context),
            Resume::ConvertArchive(request) => self.start_conversion(*request, context),
            Resume::HashEntry(entry) => self.start_entry_hash(entry, context),
            Resume::AppleDouble(entry) => self.resume_apple_double(entry, context),
            Resume::Save {
                destination,
                review_timeout,
            } => self.start_save_with_review_timeout(destination, context, review_timeout),
            Resume::OpenNested(entry) => {
                self.submit_nested_open(document, entry, None, None, context);
            }
            Resume::Job(id) => self.resume_operation(id),
            Resume::Transfer => self.transfer_unlocked(context),
            Resume::Drag(_) => {
                self.status = "The memory is allowed. Drag again what was not copied.".into();
            }
        }
    }

    /// As [`Self::apply_password_reply`], for the reply of a queued
    /// operation (#46). It replaces no request of the worker, so an unlock
    /// the worker still runs stays.
    pub(super) fn apply_job_password_reply(
        &mut self,
        ticket: super::jobs::Ticket,
        result: &mut Option<Result<super::jobs::Completed, ArchiveError>>,
    ) -> bool {
        let unlocking = self
            .unlocking
            .take_if(|unlocking| unlocking.ticket != ticket);
        let applied = self.apply_password_reply(ticket, result);
        if self.unlocking.is_none() {
            self.unlocking = unlocking;
        }
        applied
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
            // A save refuses a password that does not open the encrypted
            // comment without naming an entry.
            Some(Err(ArchiveError::WrongPassword { .. })) => self
                .save_request
                .as_ref()
                .is_some_and(|(saved, ..)| *saved == ticket),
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
            self.remember_if_checked();
            return false;
        };
        self.remember_when_checked = None;
        document.snapshot.forget_password();
        // A password from the store, or put there, that an entry refused
        // leaves the store too; the next prompt starts with the choice to
        // remember checked, so the right password replaces it.
        let source = self
            .password_source
            .take()
            .filter(|(token, _)| *token == self.document_token)
            .map(|(_, source)| source);
        let remembered = match source {
            Some(Source::Remembered(kind) | Source::Preset(kind)) => Some(kind),
            Some(Source::Typed { remember: true }) => self.credential_store(),
            _ => None,
        };
        if matches!(source, Some(Source::Preset(_))) {
            // The preset keeps it for other archives.
            self.extraction_preset_password_refused();
        } else if remembered.is_some() {
            self.discard_remembered_password(document.snapshot.path());
        }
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
                .is_some_and(|preview| preview.ticket == ticket)
        {
            let (entry, evidence) = (*entry, *evidence);
            self.preview_request = None;
            self.ask_password(
                Purpose::Unlock {
                    document,
                    entry: Some(entry),
                    resume: Resume::Preview(entry),
                },
                Some(match remembered {
                    Some(kind) => Retry::Remembered(kind, evidence),
                    None => Retry::Wrong(evidence),
                }),
            );
            return true;
        }
        // An extraction that ends this way has written nothing either, so it
        // asks again at once. The options of its sheet stay as they are.
        if CHECKED_BEFORE_EXTRACTION
            && let Some(Err(ArchiveError::WrongPassword {
                entry_id: Some(entry),
                evidence,
            })) = result.as_ref()
            && self.extraction.job.is_some_and(|(_, job)| job == ticket)
        {
            let (entry, evidence) = (*entry, *evidence);
            self.extraction.checking = false;
            self.extraction.state = super::ExtractionState::Editing;
            let purpose = Purpose::Unlock {
                document,
                entry: Some(entry),
                resume: Resume::Extract,
            };
            let retry = match remembered {
                Some(kind) => Retry::Remembered(kind, evidence),
                None => Retry::Wrong(evidence),
            };
            // The preset's has its turn before anyone is asked.
            if matches!(source, Some(Source::Remembered(_)))
                && self.extraction_preset_password().is_some()
            {
                self.look_up_password(purpose, Some(retry));
            } else {
                self.ask_password(purpose, Some(retry));
            }
            return true;
        }
        // A save refuses a wrong password before it writes anything, so it
        // asks again and repeats the save with the new one.
        if let Some(Err(ArchiveError::WrongPassword { evidence, .. })) = result.as_ref()
            && let Some((_, destination, review_timeout)) = self
                .save_request
                .take()
                .filter(|(saved, ..)| *saved == ticket)
        {
            let evidence = *evidence;
            self.status = format!(
                "The password for “{}” is wrong; nothing was saved.",
                archive_label(document.snapshot.path())
            );
            self.ask_password(
                Purpose::Unlock {
                    document,
                    entry: None,
                    resume: Resume::Save {
                        destination,
                        review_timeout,
                    },
                },
                Some(match remembered {
                    Some(kind) => Retry::Remembered(kind, evidence),
                    None => Retry::Wrong(evidence),
                }),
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
            remember: false,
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
