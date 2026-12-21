//! Private folders other core components keep in the session, such as the
//! spool copies of archives opened inside other archives.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use cap_std::fs::Dir;
use serde::{Deserialize, Serialize};

use super::copy::Sensitivity;
use super::session::{Reserved, Session, SessionError, write_atomic};
use super::{RECORD_FORMAT, now_ms};

pub(super) const FOLDER_PREFIX: &str = "work-";
pub(super) const FOLDER_RECORD: &str = "work.json";
pub(super) const HANDED_OFF: &str = "handed-off";

/// `work.json`: what a private folder is for. It never names a file.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct FolderRecord {
    pub format: u32,
    /// A short ASCII word, such as `spool`.
    pub purpose: String,
    pub sensitive: bool,
    /// Milliseconds since the Unix epoch.
    pub created: u64,
}

static PROCESS: Mutex<Weak<Session>> = Mutex::new(Weak::new());

/// The root [`process_session`] starts in, when not the user's recovery
/// root.
static PROCESS_ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Start this process's session in `root` instead of the user's recovery
/// root, for a process that cannot write there: Explorer's preview host
/// runs at low integrity and writes only below `LocalAppData\Low`. Call it
/// before the first private folder. It changes nothing for a session that
/// is already running. `root`'s parent must exist.
pub fn use_process_root(root: PathBuf) {
    *PROCESS_ROOT.lock().unwrap_or_else(PoisonError::into_inner) = Some(root);
}

fn configured_root() -> Option<PathBuf> {
    PROCESS_ROOT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Where the next private folder could be allocated, without creating it.
/// The live session may end before the first write, or its root may differ
/// from the location configured for its successor.
pub(in crate::archive) fn process_storage() -> io::Result<impl Iterator<Item = PathBuf>> {
    let current = PROCESS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .upgrade();
    let live = current
        .filter(|s| !s.has_ended())
        .map(|s| s.path().to_path_buf());
    let root = match configured_root() {
        Some(root) => root,
        None => super::session::recovery_root()?,
    };
    Ok(std::iter::once(root).chain(live))
}

/// The session of this process in the user's recovery root, started on
/// first use and shared by every component that needs a private folder:
/// the desktop's copies for other apps and core's spool copies alike. It
/// ends, and its folder is removed, when the last holder drops it.
pub fn process_session() -> Result<Arc<Session>, SessionError> {
    let mut slot = PROCESS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(session) = slot.upgrade().filter(|session| !session.has_ended()) {
        return Ok(session);
    }
    let session = match configured_root() {
        Some(root) => Session::start(&root)?,
        None => Session::start_default()?,
    };
    *slot = Arc::downgrade(&session);
    Ok(session)
}

/// End the session of this process now, if one is running, for a process
/// that is about to exit while something may still hold the session, such
/// as on Ctrl+C: see [`Session::end`]. Remove the private folders first,
/// as `source::remove_private_copies` does for spools; a session that
/// still holds one keeps its folder for the next startup scan. Returns
/// `true` when no folder of this process's session remains. It never
/// starts a session and never touches another one.
pub fn end_process_session() -> bool {
    let session = PROCESS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .upgrade();
    session.is_none_or(|session| session.end())
}

/// A private folder of a session, removed with everything in it when the
/// value drops. Nothing in it is the user's work: after a crash the startup
/// scan offers to delete its internal work. A folder passed to another
/// application can instead be retained with [`PrivateFolder::keep_after_handoff`].
pub struct PrivateFolder {
    session: Arc<Session>,
    name: String,
    path: PathBuf,
    dir: Option<Dir>,
    sensitivity: Sensitivity,
    #[cfg(windows)]
    transfer_staging: bool,
}

impl fmt::Debug for PrivateFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrivateFolder")
            .field("path", &self.path)
            .field("sensitivity", &self.sensitivity)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Create a private folder in this session for `purpose`, a short
    /// lowercase ASCII word such as `spool`. `sensitivity` says whether it
    /// may hold decrypted data; a scan never shows a sensitive folder's
    /// file names. Create files in it through [`PrivateFolder::dir`], or by
    /// path under [`PrivateFolder::path`].
    pub fn private_folder(
        self: &Arc<Self>,
        purpose: &str,
        sensitivity: Sensitivity,
    ) -> io::Result<PrivateFolder> {
        self.private_folder_in(self.reserve(), purpose, sensitivity)
    }

    /// Where [`Session::private_folder_in`] creates the folder of `reserved`.
    pub fn planned_folder(&self, reserved: &Reserved) -> PathBuf {
        self.path().join(format!("{FOLDER_PREFIX}{}", reserved.0))
    }

    /// [`Session::private_folder`] at the path a reservation named.
    pub fn private_folder_in(
        self: &Arc<Self>,
        reserved: Reserved,
        purpose: &str,
        sensitivity: Sensitivity,
    ) -> io::Result<PrivateFolder> {
        if purpose.is_empty()
            || purpose.len() > 32
            || !purpose
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a private folder's purpose is a short lowercase word",
            ));
        }
        let name = format!("{FOLDER_PREFIX}{}", reserved.0);
        let (parent, dir) = self.create_folder(&name)?;
        let record = FolderRecord {
            format: RECORD_FORMAT,
            purpose: purpose.to_owned(),
            sensitive: sensitivity == Sensitivity::Sensitive,
            created: now_ms(),
        };
        let bytes = serde_json::to_vec_pretty(&record).map_err(io::Error::other)?;
        if let Err(error) = write_atomic(&dir, FOLDER_RECORD, &bytes) {
            drop(dir);
            if parent.remove_dir_all(&name).is_err() {
                self.leave(name);
            }
            return Err(error);
        }
        Ok(PrivateFolder {
            path: self.path().join(&name),
            session: Arc::clone(self),
            name,
            dir: Some(dir),
            sensitivity,
            #[cfg(windows)]
            transfer_staging: matches!(purpose, "archive-drop" | "virtual-file"),
        })
    }
}

impl PrivateFolder {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The open folder, for creating files relative to it.
    pub fn dir(&self) -> &Dir {
        self.dir
            .as_ref()
            .expect("the folder is open until it drops")
    }

    pub fn sensitivity(&self) -> Sensitivity {
        self.sensitivity
    }

    /// The session the folder belongs to.
    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }

    /// Keep a tree whose path is about to be passed to another application.
    /// A receiver may still be reading it after the drag and process end.
    /// The recovery scan leaves such trees in place.
    pub fn keep_after_handoff(mut self) -> io::Result<()> {
        write_atomic(self.dir(), HANDED_OFF, b"1\n")?;
        drop(self.dir.take());
        Ok(())
    }

    /// Retain a tree a receiver already received, even if its retention
    /// marker cannot be written. Report that error without deleting the tree.
    pub fn retain_published(mut self) -> io::Result<()> {
        let saved = write_atomic(self.dir(), HANDED_OFF, b"1\n");
        // Even without a marker, leave the tree for recovery. The session
        // must not retry removal when it ends.
        drop(self.dir.take());
        saved
    }
}

impl Drop for PrivateFolder {
    fn drop(&mut self) {
        // Windows refuses to remove a folder while a handle to it is open.
        let Some(dir) = self.dir.take() else {
            return;
        };
        drop(dir);
        let removed = self
            .session
            .dir()
            .and_then(|dir| dir.remove_dir_all(&self.name));
        if removed.is_err() {
            #[cfg(windows)]
            if self.transfer_staging && retry_transfer_cleanup(&self.session, self.name.clone()) {
                return;
            }
            self.session.leave(self.name.clone());
        }
    }
}

/// The Shell can finish a copy before its last read handle closes. A
/// worker retries removal for a short time without delaying the window.
/// The work number is unique in this session. Use only its open parent,
/// never a reconstructed path. Published folders have already given up
/// their directory handle and never enter this path.
#[cfg(windows)]
fn retry_transfer_cleanup(session: &Arc<Session>, name: String) -> bool {
    let session = Arc::clone(session);
    std::thread::Builder::new()
        .name("archive-transfer-release".into())
        .spawn(move || {
            for delay in [25, 50, 100, 200, 400, 800, 1_000] {
                std::thread::sleep(std::time::Duration::from_millis(delay));
                let Ok(parent) = session.dir() else {
                    return;
                };
                if parent.remove_dir_all(&name).is_ok() {
                    return;
                }
            }
            session.leave(name);
        })
        .is_ok()
}
