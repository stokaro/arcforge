//! File > Open as Folder and the current session's read-only archives.
//! On Linux, fetch the mount table when File opens. On Windows and macOS,
//! read the helper's in-memory snapshot for the native menu.

mod consent;
#[cfg(target_os = "macos")]
mod eject;
#[cfg(target_os = "macos")]
mod notices;

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use arcforge_core::archive::{ArchiveCapability, ArchiveLimits, CancellationToken, FilenamePolicy};
#[cfg(any(target_os = "macos", windows))]
use arcforge_platform_fs::archive_folders::MountKey;
#[cfg(target_os = "linux")]
use arcforge_platform_fs::archive_folders::mounted_archives;
use arcforge_platform_fs::archive_folders::{MountRestriction, MountedArchive};

use self::consent::Consent;
#[cfg(target_os = "macos")]
use self::eject::{Eject, Quit, Refused};
use super::{ArchiveWorkspace, WorkspaceCommand};
use arcforge_platform_fs::archive_folders::MountOutcome;
use zeroize::Zeroizing;

/// The file manager accepts the folder only after the installed helper opens
/// the same interpretation and metadata revision as the workspace. A helper
/// that prepares many entries first reports how many of them are done.
pub type MountArchive = fn(
    &Path,
    Option<(&str, Option<&str>)>,
    &dyn Fn() -> Result<(), String>,
    &dyn Fn(u64, u64),
) -> Result<u64, String>;

/// Mount one authorized view. The helper must check the supplied revision
/// and interpretation before it makes any decrypted content available.
pub type MountProtectedArchive = fn(
    &Path,
    (&str, Option<&str>),
    &str,
    &dyn Fn() -> Result<(), String>,
) -> Result<MountOutcome, String>;

/// Open an existing mount while observing cancellation.
#[cfg(target_os = "linux")]
pub type ShowFolder = fn(&Path, &dyn Fn() -> Result<(), String>) -> Result<(), String>;

/// The helper's ID is checked again at the instant the file manager opens.
#[cfg(any(target_os = "macos", windows))]
pub type ShowFolder = fn(&MountKey, &dyn Fn() -> Result<(), String>) -> Result<(), String>;

/// How an attempt to close a folder ended.
#[cfg(any(target_os = "macos", windows))]
pub enum FolderClose {
    Closed,
    /// Programs still use it. This says which one, if that is known.
    Busy(String),
}

/// The folders of this process. `check`, `close` and `users` ask the helper
/// and do not run on the UI thread. A folder is named by both the helper's
/// ID and the exact path.
#[cfg(any(target_os = "macos", windows))]
#[derive(Clone, Copy)]
pub struct FolderSession {
    pub snapshot: fn() -> Vec<MountedArchive>,
    pub check: ShowFolder,
    /// With `true`, take the folder away from the programs that use it.
    pub close: fn(&MountKey, bool) -> Result<FolderClose, String>,
    /// Give the programs that wait for this entry an error.
    #[cfg(target_os = "macos")]
    pub stop_read: fn(&MountKey, u64),
    /// The folders that quitting would take away from a program. A folder
    /// that still opens is given up for the answer.
    #[cfg(target_os = "macos")]
    pub users: fn() -> Vec<FolderUser>,
    /// Archives that changed while they were open as a folder.
    #[cfg(target_os = "macos")]
    pub changed: fn() -> Vec<ChangedFolder>,
    /// The user has seen that this archive changed.
    #[cfg(target_os = "macos")]
    pub dismiss: fn(&Path),
}

/// A folder that a program uses.
#[cfg(target_os = "macos")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderUser {
    /// The archive's name.
    pub label: String,
    /// None if ArcForge could not find out whether there is one.
    pub program: Option<String>,
}

/// An archive that is not the file any more that its folder showed.
#[cfg(target_os = "macos")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFolder {
    pub label: String,
    pub path: std::path::PathBuf,
    /// Another version is there.
    pub replaced: bool,
}

#[derive(Clone, Copy)]
struct Actions {
    #[cfg(any(target_os = "macos", windows))]
    session: Option<FolderSession>,
    mount: MountArchive,
    protected: Option<MountProtectedArchive>,
    show: ShowFolder,
}

#[derive(Default)]
enum Integration {
    #[default]
    Unregistered,
    Unavailable(MountRestriction),
    Available(Actions),
}

enum Outcome {
    Message(String),
    /// What the folder itself does not show.
    Notice(String),
    RetryPassword,
    #[cfg(target_os = "macos")]
    Busy(MountKey, String),
}

struct Pending {
    opening_archive: bool,
    generation: u64,
    reply: Receiver<Result<Outcome, String>>,
    progress: Arc<Mutex<Option<(u64, u64)>>>,
    cancel: Option<CancellationToken>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
    }
}

#[derive(Default)]
pub(super) struct Folders {
    integration: Integration,
    in_file_menu: bool,
    listing: Option<Receiver<Vec<MountedArchive>>>,
    pub(super) mounts: Vec<MountedArchive>,
    pending: Option<Pending>,
    consent: Option<Consent>,
    #[cfg(target_os = "macos")]
    notice: Option<String>,
    #[cfg(target_os = "macos")]
    eject: Option<Eject>,
    #[cfg(target_os = "macos")]
    quit: Quit,
}

impl Folders {
    pub(super) fn installed(&self) -> bool {
        matches!(self.integration, Integration::Available(_))
    }

    pub(super) fn restriction(&self) -> Option<MountRestriction> {
        match self.integration {
            Integration::Unavailable(reason) => Some(reason),
            _ => None,
        }
    }

    pub(super) fn asking(&self) -> bool {
        #[cfg(target_os = "macos")]
        if self.eject.is_some() || matches!(self.quit, Quit::Asking { .. }) {
            return true;
        }
        self.consent.is_some()
    }

    pub(super) fn busy(&self) -> bool {
        self.pending.is_some() || self.asking()
    }

    pub(super) fn can_cancel(&self) -> bool {
        self.pending
            .as_ref()
            .and_then(|job| job.cancel.as_ref())
            .is_some_and(|token| !token.is_cancelled())
    }

    pub(super) fn cancel(&self) -> bool {
        if let Some(token) = self.pending.as_ref().and_then(|job| job.cancel.as_ref()) {
            token.cancel();
            return true;
        }
        false
    }

    #[cfg(target_os = "linux")]
    pub(super) fn menu(&mut self, open: bool, context: &egui::Context) {
        if std::mem::replace(&mut self.in_file_menu, open)
            || !open
            || !self.installed()
            || self.listing.is_some()
            || self.busy()
        {
            return;
        }
        // Hide old choices before scheduling the refresh. A mount may have
        // been removed or replaced while the menu was closed.
        self.mounts.clear();
        let (sender, receiver) = mpsc::channel();
        let context = context.clone();
        if std::thread::Builder::new()
            .name("list-archive-folders".into())
            .spawn(move || {
                let _ = sender.send(mounted_archives().unwrap_or_default());
                context.request_repaint();
            })
            .is_ok()
        {
            self.listing = Some(receiver);
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
fn closed(
    result: FolderClose,
    #[cfg(target_os = "macos")] folder: MountKey,
) -> Result<Outcome, String> {
    Ok(match result {
        FolderClose::Closed if cfg!(windows) => Outcome::Message("Archive folder closed.".into()),
        FolderClose::Closed => Outcome::Message("Archive folder ejected.".into()),
        #[cfg(target_os = "macos")]
        FolderClose::Busy(reason) => Outcome::Busy(folder, reason),
        #[cfg(windows)]
        FolderClose::Busy(reason) => return Err(reason),
    })
}

impl ArchiveWorkspace {
    /// Provide the file manager and its installed archive helper.
    pub fn set_archive_folders(&mut self, mount: MountArchive, show: ShowFolder) {
        self.archive_folders.integration = Integration::Available(Actions {
            mount,
            show,
            #[cfg(any(target_os = "macos", windows))]
            session: None,
            protected: None,
        });
    }

    #[cfg(any(target_os = "macos", windows))]
    pub fn set_folder_session(&mut self, session: FolderSession) {
        if let Integration::Available(actions) = &mut self.archive_folders.integration {
            actions.session = Some(session);
        }
    }

    /// The ordinary folder action remains available on systems without a
    /// private password channel. It can only open a public listing.
    pub fn set_protected_folder_action(&mut self, open: MountProtectedArchive) {
        if let Integration::Available(actions) = &mut self.archive_folders.integration {
            actions.protected = Some(open);
        }
    }

    /// Keep a package-specific explanation without enabling local mount actions.
    pub fn set_archive_folder_restriction(&mut self, reason: MountRestriction) {
        self.archive_folders.integration = Integration::Unavailable(reason);
    }

    pub(super) fn can_open_as_folder(&self) -> bool {
        self.archive_folders.installed()
            && self.workspace_idle()
            && !self.blocks_selection
            && !self.source_changed
            && !self.levels.is_nested()
            && !self.has_unsaved_changes()
            && self.damage_warning().is_none()
            && self.document.as_ref().is_some_and(|doc| {
                let snapshot = &doc.source;
                !snapshot.is_lent()
                    && !snapshot.inside_encrypted_layer()
                    && (doc.properties.header_encrypted != Some(true)
                        || (matches!(
                            self.archive_folders.integration,
                            Integration::Available(Actions {
                                protected: Some(_),
                                ..
                            })
                        ) && self.native_passwords.is_some()))
                    && snapshot.supports_positioned_reads()
                    && doc.snapshot.policy == FilenamePolicy::default()
                    && snapshot.capabilities().supports(ArchiveCapability::Extract)
            })
    }

    pub(super) fn archive_folder_command(
        &mut self,
        command: WorkspaceCommand,
        context: &egui::Context,
    ) {
        if matches!(command, WorkspaceCommand::OpenAsFolder)
            && matches!(
                self.archive_folders.integration,
                Integration::Available(Actions {
                    protected: Some(_),
                    ..
                })
            )
            && self.can_open_as_folder()
            && let Some(document) = &self.document
        {
            let hidden = document.properties.header_encrypted == Some(true);
            if hidden || document.properties.archive.encrypted_entries != 0 {
                self.error = None;
                self.archive_folders.consent = Some(Consent::choose(self.generation, hidden));
                context.request_repaint();
                return;
            }
        }
        self.start_folder_command(command, None, context);
    }

    fn start_folder_command(
        &mut self,
        command: WorkspaceCommand,
        password: Option<Zeroizing<String>>,
        context: &egui::Context,
    ) {
        let Integration::Available(actions) = self.archive_folders.integration else {
            return;
        };
        if !self.workspace_idle() || self.blocks_selection {
            return;
        }
        let (opening, status) = match &command {
            WorkspaceCommand::OpenAsFolder if self.can_open_as_folder() => {
                let snapshot = self.document.as_ref().map(|doc| doc.source.clone());
                (snapshot, "Opening archive as a folder…")
            }
            #[cfg(target_os = "macos")]
            WorkspaceCommand::EjectArchiveByForce(key)
                if !self.archive_folders.mounts.iter().any(|m| m.key == *key) =>
            {
                return;
            }
            #[cfg(target_os = "macos")]
            WorkspaceCommand::EjectArchiveByForce(_) => (None, "Ejecting archive folder…"),
            WorkspaceCommand::OpenMountedFolder(key) | WorkspaceCommand::UnmountArchive(key)
                if !self
                    .archive_folders
                    .mounts
                    .iter()
                    .any(|mount| mount.key == *key) =>
            {
                return;
            }
            WorkspaceCommand::OpenMountedFolder(_) => (
                None,
                if cfg!(target_os = "linux") {
                    "Opening mounted folder…"
                } else {
                    "Opening archive folder…"
                },
            ),
            WorkspaceCommand::UnmountArchive(_) => (
                None,
                if cfg!(windows) {
                    "Closing archive folder…"
                } else if cfg!(target_os = "macos") {
                    "Ejecting archive folder…"
                } else {
                    "Unmounting archive…"
                },
            ),
            _ => return,
        };
        let (sender, reply) = mpsc::channel();
        let opens = matches!(
            command,
            WorkspaceCommand::OpenAsFolder | WorkspaceCommand::OpenMountedFolder(_)
        );
        let opening_archive = opening.is_some();
        let cancel = opens.then(CancellationToken::new);
        let token = cancel.clone();
        let progress = Arc::new(Mutex::new(None));
        let reported = progress.clone();
        let context = context.clone();
        let spawn = std::thread::Builder::new()
            .name("archive-folder-command".into())
            .spawn(move || {
                let run = || -> Result<Outcome, String> {
                    let check = || {
                        if token.as_ref().is_some_and(CancellationToken::is_cancelled) {
                            Err("Opening the folder was canceled.".to_owned())
                        } else {
                            Ok(())
                        }
                    };
                    check()?;
                    match command {
                        WorkspaceCommand::OpenMountedFolder(folder) => {
                            #[cfg(target_os = "linux")]
                            folder.check().map_err(|e| e.to_string())?;
                            #[cfg(any(target_os = "macos", windows))]
                            (actions.session.ok_or("No archive folder session.")?.check)(
                                &folder, &check,
                            )?;
                            #[cfg(target_os = "linux")]
                            (actions.show)(&folder.path, &check)?;
                            #[cfg(any(target_os = "macos", windows))]
                            (actions.show)(&folder, &check)?;
                            Ok(Outcome::Message("Opened the read-only folder.".into()))
                        }
                        WorkspaceCommand::UnmountArchive(folder) => {
                            #[cfg(target_os = "linux")]
                            {
                                folder.unmount().map_err(|e| e.to_string())?;
                                Ok(Outcome::Message("Archive unmounted.".into()))
                            }
                            #[cfg(any(target_os = "macos", windows))]
                            {
                                let session =
                                    actions.session.ok_or("No archive folder session.")?;
                                (session.check)(&folder, &check)?;
                                closed(
                                    (session.close)(&folder, false)?,
                                    #[cfg(target_os = "macos")]
                                    folder,
                                )
                            }
                        }
                        #[cfg(target_os = "macos")]
                        WorkspaceCommand::EjectArchiveByForce(folder) => {
                            let session = actions.session.ok_or("No archive folder session.")?;
                            closed((session.close)(&folder, true)?, folder)
                        }
                        _ => {
                            let snapshot = opening.ok_or("No archive is open.")?;
                            let token = token.as_ref().ok_or("No mount request.")?;
                            let unchanged = snapshot
                                .folder_source_check(&ArchiveLimits::user_started(), token)
                                .map_err(|e| e.to_string())?;
                            let interpretation = snapshot
                                .location
                                .as_ref()
                                .and_then(|loc| loc.current())
                                .map(|layer| layer.interpretation.id.as_str());
                            let expected = (snapshot.metadata_revision.as_str(), interpretation);
                            let current = || {
                                check()?;
                                unchanged().map_err(|e| e.to_string())
                            };
                            let omitted = if let Some(password) = password.as_ref() {
                                let open = actions
                                    .protected
                                    .ok_or("This installation cannot open protected folders.")?;
                                match open(snapshot.path(), expected, password, &current)? {
                                    MountOutcome::Opened { omitted } => omitted,
                                    MountOutcome::WrongPassword => {
                                        return Ok(Outcome::RetryPassword);
                                    }
                                }
                            } else {
                                let report = |done, total| {
                                    if let Ok(mut latest) = reported.lock() {
                                        *latest = Some((done, total));
                                    }
                                    context.request_repaint_after(Duration::from_millis(100));
                                };
                                (actions.mount)(snapshot.path(), Some(expected), &current, &report)?
                            };
                            let mut message = match omitted {
                                0 if cfg!(target_os = "macos") => {
                                    "Opened the archive as a read-only folder in Finder.".into()
                                }
                                0 => "Opened the archive as a read-only folder.".into(),
                                1 => "Opened a read-only folder. 1 entry omitted.".into(),
                                n => format!("Opened a read-only folder. {n} entries omitted."),
                            };
                            if cfg!(windows) && omitted > 0 {
                                message.push_str(" Use Extract for protected or large files.");
                            } else if cfg!(target_os = "macos") && omitted > 0 {
                                message.push_str(" Use Extract for protected files.");
                            }
                            if password.is_some() {
                                message.push_str(" Unmount to end access to protected files.");
                            }
                            Ok(if omitted > 0 {
                                Outcome::Notice(message)
                            } else {
                                Outcome::Message(message)
                            })
                        }
                    }
                };
                let _ = sender.send(run());
                context.request_repaint();
            });
        if let Err(error) = spawn {
            self.error = Some(error.to_string());
            return;
        }
        self.archive_folders.listing = None;
        self.archive_folders.pending = Some(Pending {
            opening_archive,
            generation: self.generation,
            reply,
            progress,
            cancel,
        });
        self.error = None;
        self.status = status.into();
    }

    pub(super) fn poll_archive_folders(&mut self) {
        let state = &mut self.archive_folders;
        #[cfg(any(target_os = "macos", windows))]
        if let Integration::Available(Actions {
            session: Some(session),
            ..
        }) = state.integration
        {
            state.mounts = (session.snapshot)();
            if !state.mounts.is_empty()
                && let Some(context) = &self.repaint
            {
                context.request_repaint_after(Duration::from_secs(1));
            }
        }
        if let Some(listing) = &state.listing {
            match listing.try_recv() {
                Ok(mounts) => {
                    state.mounts = mounts;
                    state.listing = None;
                }
                Err(TryRecvError::Disconnected) => state.listing = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let Some(job) = &state.pending else { return };
        if job.generation != self.generation {
            state.pending = None;
            state.mounts.clear();
            state.in_file_menu = false;
            return;
        }
        let result = match job.reply.try_recv() {
            Err(TryRecvError::Empty) => {
                let latest = job
                    .progress
                    .lock()
                    .ok()
                    .and_then(|mut latest| latest.take());
                if let Some((done, total)) = latest {
                    self.status = format!("Opening archive as a folder… {done} of {total} entries");
                }
                return;
            }
            Err(TryRecvError::Disconnected) => Err("The archive folder worker stopped.".into()),
            Ok(result) => result,
        };
        let opening_archive = job.opening_archive;
        let canceled = job
            .cancel
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled);
        state.pending = None;
        #[cfg(target_os = "linux")]
        state.mounts.clear();
        state.in_file_menu = false;
        match result {
            Ok(Outcome::Message(message)) => self.status = message,
            Ok(Outcome::Notice(message)) => {
                #[cfg(target_os = "macos")]
                {
                    self.archive_folders.notice = Some(message.clone());
                }
                self.status = message;
            }
            #[cfg(target_os = "macos")]
            Ok(Outcome::Busy(key, reason)) => {
                let label = self.archive_folders.mounts.iter().find(|m| m.key == key);
                if let Some(label) = label.map(|mount| mount.label.clone()) {
                    self.archive_folders.eject = Some(Eject::ask(Refused { key, label, reason }));
                }
                if let Some(context) = &self.repaint {
                    context.request_repaint();
                }
            }
            Ok(Outcome::RetryPassword) if !canceled => {
                self.archive_folders.consent = Some(Consent::password(self.generation, true));
                if let Some(context) = &self.repaint {
                    context.request_repaint();
                }
            }
            Ok(Outcome::RetryPassword) => self.status = "Opening the folder was canceled.".into(),
            Err(_) if canceled => self.status = "Opening the folder was canceled.".into(),
            Err(message) => {
                self.status = "The archive folder operation could not be completed.".into();
                // Reopening an existing mount can refer to a different
                // archive. Only offer the document that requested a new view.
                if opening_archive
                    && self.windows_workspace
                    && self.native_alerts.is_some()
                    && self.can_open_extraction(crate::ExtractionScope::All)
                {
                    self.archive_folders.consent =
                        Some(Consent::extract_instead(self.generation, message));
                    if let Some(context) = &self.repaint {
                        context.request_repaint();
                    }
                } else {
                    self.error = Some(message);
                }
            }
        }
    }
}
