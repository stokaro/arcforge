//! File > Open as Folder and the current session's read-only archives.
//! On Linux, fetch the mount table when File opens. On Windows, read
//! the helper's in-memory snapshot for the native menu.

mod consent;

use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use arcforge_core::archive::{ArchiveCapability, ArchiveLimits, CancellationToken, FilenamePolicy};
#[cfg(windows)]
use arcforge_platform_fs::archive_folders::MountKey;
#[cfg(target_os = "linux")]
use arcforge_platform_fs::archive_folders::mounted_archives;
use arcforge_platform_fs::archive_folders::{MountRestriction, MountedArchive};

use self::consent::Consent;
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

/// Windows also rechecks the helper's ID at the instant Explorer opens.
#[cfg(windows)]
pub type ShowFolder = fn(&MountKey, &dyn Fn() -> Result<(), String>) -> Result<(), String>;

#[cfg(windows)]
#[derive(Clone, Copy)]
struct WindowsSession {
    snapshot: fn() -> Vec<MountedArchive>,
    check: ShowFolder,
    close: fn(&MountKey) -> Result<(), String>,
}

#[derive(Clone, Copy)]
struct Actions {
    #[cfg(windows)]
    session: Option<WindowsSession>,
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
    RetryPassword,
}

struct Pending {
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

impl ArchiveWorkspace {
    /// Provide the file manager and its installed archive helper.
    pub fn set_archive_folders(&mut self, mount: MountArchive, show: ShowFolder) {
        self.archive_folders.integration = Integration::Available(Actions {
            mount,
            show,
            #[cfg(windows)]
            session: None,
            protected: None,
        });
    }

    /// Only snapshot runs on the UI thread. Check and close run in
    /// the background, using both the helper-issued ID and exact path.
    #[cfg(windows)]
    pub fn set_windows_folder_session(
        &mut self,
        snapshot: fn() -> Vec<MountedArchive>,
        check: ShowFolder,
        close: fn(&MountKey) -> Result<(), String>,
    ) {
        if let Integration::Available(actions) = &mut self.archive_folders.integration {
            actions.session = Some(WindowsSession {
                snapshot,
                check,
                close,
            });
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
                if cfg!(windows) {
                    "Opening archive folder…"
                } else {
                    "Opening mounted folder…"
                },
            ),
            WorkspaceCommand::UnmountArchive(_) => (
                None,
                if cfg!(windows) {
                    "Closing archive folder…"
                } else {
                    "Unmounting archive…"
                },
            ),
            _ => return,
        };
        let (sender, reply) = mpsc::channel();
        let cancel =
            (!matches!(command, WorkspaceCommand::UnmountArchive(_))).then(CancellationToken::new);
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
                            #[cfg(windows)]
                            (actions.session.ok_or("No archive folder session.")?.check)(
                                &folder, &check,
                            )?;
                            #[cfg(target_os = "linux")]
                            (actions.show)(&folder.path, &check)?;
                            #[cfg(windows)]
                            (actions.show)(&folder, &check)?;
                            Ok(Outcome::Message("Opened the read-only folder.".into()))
                        }
                        WorkspaceCommand::UnmountArchive(folder) => {
                            #[cfg(target_os = "linux")]
                            {
                                folder.unmount().map_err(|e| e.to_string())?;
                                Ok(Outcome::Message("Archive unmounted.".into()))
                            }
                            #[cfg(windows)]
                            {
                                let session =
                                    actions.session.ok_or("No archive folder session.")?;
                                (session.check)(&folder, &check)?;
                                (session.close)(&folder)?;
                                Ok(Outcome::Message("Archive folder closed.".into()))
                            }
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
                                0 => "Opened the archive as a read-only folder.".into(),
                                1 => "Opened a read-only folder. 1 entry omitted.".into(),
                                n => format!("Opened a read-only folder. {n} entries omitted."),
                            };
                            if cfg!(windows) && omitted > 0 {
                                message.push_str(" Use Extract for protected or large files.");
                            }
                            if password.is_some() {
                                message.push_str(" Unmount to end access to protected files.");
                            }
                            Ok(Outcome::Message(message))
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
        #[cfg(windows)]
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
            Ok(Outcome::RetryPassword) if !canceled => {
                self.archive_folders.consent = Some(Consent::password(self.generation, true));
                if let Some(context) = &self.repaint {
                    context.request_repaint();
                }
            }
            Ok(Outcome::RetryPassword) => self.status = "Opening the folder was canceled.".into(),
            Err(_) if canceled => self.status = "Opening the folder was canceled.".into(),
            Err(message) => {
                self.error = Some(message);
                self.status = "The archive folder operation could not be completed.".into();
            }
        }
    }
}
