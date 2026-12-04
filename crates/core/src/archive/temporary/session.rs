//! The private session folder of a running process.

use std::fmt;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use cap_std::fs::{Dir, OpenOptions};
use serde::{Deserialize, Serialize};

use super::{RECORD_FORMAT, hex, now_ms, private};

pub(super) const SESSION_PREFIX: &str = "session-";
pub(super) const LOCK_FILE: &str = "session.lock";
pub(super) const MARKER_FILE: &str = "session.json";
pub(super) const COPY_PREFIX: &str = "copy-";

/// Why a session could not start.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SessionError {
    /// The recovery root is not private to this user, so nothing is
    /// written there.
    NotPrivate {
        path: PathBuf,
        reason: String,
    },
    Io {
        path: PathBuf,
        reason: String,
    },
}

impl SessionError {
    pub(super) fn io(path: &Path, error: &io::Error) -> Self {
        Self::Io {
            path: path.to_path_buf(),
            reason: error.to_string(),
        }
    }
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPrivate { path, reason } => write!(
                f,
                "ArcForge's temporary folder {} is not private to this user ({reason}), so no temporary copy is written there",
                path.display()
            ),
            Self::Io { path, reason } => write!(
                f,
                "ArcForge's temporary folder {} could not be prepared: {reason}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for SessionError {}

/// What `session.json` records about the process that owns a session.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Marker {
    pub format: u32,
    pub application: String,
    /// The random ID in the folder's name.
    pub session: String,
    pub pid: u32,
    /// When the session started, in milliseconds since the Unix epoch.
    pub started: u64,
    /// The effective user ID on macOS and Linux, the SID on Windows.
    pub user: String,
}

pub(super) const APPLICATION: &str = "ArcForge";

/// The recovery root this user's sessions share: `arcforge-<uid>` on macOS
/// and Linux, `arcforge-sessions` on Windows, in the system's temporary
/// folder with links in its path resolved.
pub fn recovery_root() -> io::Result<PathBuf> {
    let temporary = std::fs::canonicalize(std::env::temp_dir())?;
    #[cfg(unix)]
    let name = format!("arcforge-{}", rustix::process::geteuid().as_raw());
    #[cfg(windows)]
    let name = "arcforge-sessions".to_owned();
    Ok(temporary.join(name))
}

/// Whether `path` is inside this user's recovery root, under the root's
/// resolved path or under the system temporary folder's own spelling of it,
/// such as `/var/folders/…` for `/private/var/folders/…` on macOS. A file
/// there is a temporary copy: ArcForge keeps it out of its recent archives.
pub fn in_recovery_root(path: &Path) -> bool {
    let Ok(root) = recovery_root() else {
        return false;
    };
    let alias = root.file_name().map(|name| std::env::temp_dir().join(name));
    path.starts_with(&root) || alias.is_some_and(|alias| path.starts_with(alias))
}

/// The private folder of this running process. Copies hold it through an
/// `Arc`; when the last one is gone the folder is removed, unless a copy was
/// retained for recovery.
pub struct Session {
    root: PathBuf,
    root_dir: Dir,
    name: String,
    path: PathBuf,
    /// Released before the folder is removed: Windows refuses to remove a
    /// folder while a handle to it is open.
    dir: Option<Dir>,
    lock: Option<std::fs::File>,
    next_copy: AtomicU64,
    held: AtomicU64,
    /// Copy folders that could not be removed; tried again at the end.
    leftovers: Mutex<Vec<String>>,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session").field("path", &self.path).finish()
    }
}

impl Session {
    /// Start a session in the user's recovery root; see [`recovery_root`].
    pub fn start_default() -> Result<Arc<Self>, SessionError> {
        let root =
            recovery_root().map_err(|error| SessionError::io(&std::env::temp_dir(), &error))?;
        Self::start(&root)
    }

    /// Start a session in `root`, creating the root when it is missing. Its
    /// parent must exist.
    pub fn start(root: &Path) -> Result<Arc<Self>, SessionError> {
        let root_dir = private::open_root(root)?;
        let user = private::current_user().map_err(|error| SessionError::io(root, &error))?;
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random).map_err(|error| SessionError::Io {
            path: root.to_path_buf(),
            reason: format!("no random session name: {error}"),
        })?;
        let id = hex(&random);
        let name = format!("{SESSION_PREFIX}{id}");
        let path = root.join(&name);
        let dir = private::create_private(&root_dir, root, &name)
            .map_err(|error| SessionError::io(&path, &error))?;
        // The lock comes first: a marker without a held lock means that its
        // process has ended.
        let lock = dir
            .open_with(LOCK_FILE, OpenOptions::new().write(true).create_new(true))
            .map_err(|error| SessionError::io(&path, &error))?
            .into_std();
        if let Err(error) = lock.try_lock() {
            // A file system without locks: other sessions see the same
            // error and leave this session alone, which is safe.
            eprintln!("arcforge: the temporary session lock is unavailable: {error}");
        }
        let marker = Marker {
            format: RECORD_FORMAT,
            application: APPLICATION.into(),
            session: id,
            pid: std::process::id(),
            started: now_ms(),
            user,
        };
        let bytes = serde_json::to_vec_pretty(&marker).map_err(|error| SessionError::Io {
            path: path.clone(),
            reason: error.to_string(),
        })?;
        write_atomic(&dir, MARKER_FILE, &bytes).map_err(|error| SessionError::io(&path, &error))?;
        Ok(Arc::new(Self {
            root: root.to_path_buf(),
            root_dir,
            name,
            path,
            dir: Some(dir),
            lock: Some(lock),
            next_copy: AtomicU64::new(1),
            held: AtomicU64::new(0),
            leftovers: Mutex::new(Vec::new()),
        }))
    }

    /// The recovery root this session lives in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// This session's own folder.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    pub(super) fn root_dir(&self) -> &Dir {
        &self.root_dir
    }

    pub(super) fn dir(&self) -> &Dir {
        self.dir
            .as_ref()
            .expect("the folder is open until the session ends")
    }

    /// Whether `path` is inside the recovery root, such as a temporary
    /// copy that another application handed back to ArcForge.
    pub fn owns(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }

    /// The bytes the live copies of this session take on disk.
    pub fn held_bytes(&self) -> u64 {
        self.held.load(Ordering::Relaxed)
    }

    pub(super) fn hold(&self, bytes: u64) {
        let _ = self
            .held
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
                Some(held.saturating_add(bytes))
            });
    }

    pub(super) fn release(&self, bytes: u64) {
        let _ = self
            .held
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
                Some(held.saturating_sub(bytes))
            });
    }

    /// A number no other folder of this session has.
    pub(super) fn next_number(&self) -> u64 {
        self.next_copy.fetch_add(1, Ordering::Relaxed)
    }

    /// Reserve the name of a new copy folder.
    pub(super) fn next_copy_name(&self) -> String {
        format!("{COPY_PREFIX}{}", self.next_number())
    }

    /// Remember a copy folder that could not be removed, to try again
    /// when the session ends.
    pub(super) fn leave(&self, name: String) {
        self.leftovers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(name);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let Some(dir) = self.dir.take() else {
            return;
        };
        let leftovers = std::mem::take(
            self.leftovers
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for name in leftovers {
            let _ = dir.remove_dir_all(&name);
        }
        // A retained copy keeps the marker and the lock file, so the next
        // session's scan offers it. The lock itself ends with this handle.
        let retained = dir.entries().map_or(true, |entries| {
            entries.flatten().any(|entry| {
                entry
                    .file_name()
                    .to_str()
                    .is_none_or(|name| name != LOCK_FILE && name != MARKER_FILE)
            })
        });
        if retained {
            return;
        }
        let _ = dir.remove_file(MARKER_FILE);
        drop(self.lock.take());
        let _ = dir.remove_file(LOCK_FILE);
        drop(dir);
        let _ = self.root_dir.remove_dir(&self.name);
    }
}

/// Write `name` in `dir` in one rename, so a reader sees the old file or the
/// complete new one, never part of it.
pub(super) fn write_atomic(dir: &Dir, name: &str, bytes: &[u8]) -> io::Result<()> {
    let temporary = format!(".{name}.new");
    let _ = dir.remove_file(&temporary);
    let mut file = dir.open_with(&temporary, OpenOptions::new().write(true).create_new(true))?;
    let written = file
        .write_all(bytes)
        .and_then(|()| crate::durable::sync_all(&file));
    drop(file);
    if let Err(error) = written.and_then(|()| dir.rename(&temporary, dir, name)) {
        let _ = dir.remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}
