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

pub(super) const APPLICATION: &str = crate::BuildVariant::CURRENT.application_name();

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

/// Whether `path` is inside this user's recovery root, under any spelling
/// of [`root_spellings`]. A file there is a temporary copy: ArcForge keeps
/// it out of its recent archives.
pub fn in_recovery_root(path: &Path) -> bool {
    let Ok(root) = recovery_root() else {
        return false;
    };
    root_spellings(&root).any(|root| path.starts_with(root))
}

/// The resolved `root`, and the spellings other programs give it: without
/// the `\\?\` prefix that Windows resolves a path to, as File Explorer and
/// the clipboard name files, and below the system temporary folder's own
/// spelling, such as `/var/folders/…` for `/private/var/folders/…` on macOS
/// or a short `RUNNER~1` name on Windows.
pub(super) fn root_spellings(root: &Path) -> impl Iterator<Item = PathBuf> {
    let plain = plain_path(root);
    let alias = root.file_name().map(|name| std::env::temp_dir().join(name));
    std::iter::once(root.to_path_buf())
        .chain(plain)
        .chain(alias)
}

/// `path` without the `\\?\` prefix that Windows resolves a path to, as file
/// managers and the clipboard spell it: `\\?\C:\x` is `C:\x`, and
/// `\\?\UNC\server\share\x` is `\\server\share\x`. `None` for any other path.
pub fn plain_path(path: &Path) -> Option<PathBuf> {
    let rest = path.to_str()?.strip_prefix(r"\\?\")?;
    if let Some(share) = rest.strip_prefix(r"UNC\") {
        return Some(PathBuf::from(format!(r"\\{share}")));
    }
    (rest.as_bytes().get(1) == Some(&b':')).then(|| PathBuf::from(rest))
}

/// The private folder of this running process. Copies hold it through an
/// `Arc`; when the last one is gone the folder is removed, unless a copy was
/// retained for recovery.
pub struct Session {
    root: PathBuf,
    root_dir: Dir,
    name: String,
    path: PathBuf,
    /// `None` once the session has ended. Taken, and closed, before the
    /// folder is removed: Windows refuses to remove a folder while a handle
    /// to it is open.
    dir: Mutex<Option<Arc<Dir>>>,
    lock: Mutex<Option<std::fs::File>>,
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
            dir: Mutex::new(Some(Arc::new(dir))),
            lock: Mutex::new(Some(lock)),
            next_copy: AtomicU64::new(1),
            held: AtomicU64::new(0),
            leftovers: Mutex::new(Vec::new()),
        }))
    }

    /// Close the session's lock as its process would by ending.
    #[cfg(test)]
    pub(super) fn release_lock_for_test(&self) {
        drop(
            self.lock
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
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

    /// The open session folder, until the session ends.
    pub(super) fn dir(&self) -> io::Result<Arc<Dir>> {
        self.dir
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "the temporary session has ended")
            })
    }

    /// Create the private folder `name` in the session folder, and return
    /// both. The session cannot end meanwhile, so [`Self::end`] either
    /// sees the new folder and keeps the session, or has ended it and the
    /// creation fails: no folder is ever left in a session folder whose
    /// marker is gone, where no later scan would find it.
    pub(super) fn create_folder(&self, name: &str) -> io::Result<(Arc<Dir>, Dir)> {
        let slot = self.dir.lock().unwrap_or_else(PoisonError::into_inner);
        let parent = slot.clone().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "the temporary session has ended")
        })?;
        let folder = private::create_private(&parent, self.path(), name)?;
        Ok((parent, folder))
    }

    /// Write the record `name` in the session folder in one rename, under
    /// the same lock as [`Self::create_folder`], so a record is never
    /// written into a folder [`Self::end`] has removed. The record is not
    /// flushed: it describes work for a later scan after this process
    /// ends, and the system keeps written data when a process ends.
    pub(super) fn write_record(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        let slot = self.dir.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = slot.as_ref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "the temporary session has ended")
        })?;
        write_atomic_with(dir, name, bytes, false)
    }

    /// Remove the record `name` from the session folder.
    pub(super) fn remove_record(&self, name: &str) -> io::Result<()> {
        self.dir()?.remove_file(name)
    }

    /// Whether [`Self::end`] removed the session's folder.
    pub fn has_ended(&self) -> bool {
        self.dir
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }

    /// End the session now, as dropping its last holder does, for a process
    /// that quits or is about to exit on a signal while other holders may
    /// remain. The folders that could not be removed earlier are tried
    /// again; then, when the session holds nothing but its marker and lock,
    /// the marker, the lock and the session's own folder are removed and
    /// `true` is returned. A session that still holds a copy or a private
    /// folder keeps all three, so a later end, the drop of its last holder
    /// or the next startup scan deals with what it holds. Only this
    /// session's folder is touched, through the handles it opened, and only
    /// while the entry of that name in the recovery root is still it.
    /// Ending an ended session returns `true` and does nothing.
    pub fn end(&self) -> bool {
        self.finish(true)
    }

    fn finish(&self, keep_open: bool) -> bool {
        let mut slot = self.dir.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(dir) = slot.as_ref().map(Arc::clone) else {
            return true;
        };
        let leftovers = std::mem::take(
            &mut *self
                .leftovers
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for name in leftovers {
            if dir.remove_dir_all(&name).is_err() {
                self.leave(name);
            }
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
        if retained || !self.is_named_entry(&dir) {
            if !keep_open {
                *slot = None;
            }
            return false;
        }
        *slot = None;
        let _ = dir.remove_file(MARKER_FILE);
        drop(
            self.lock
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        let _ = dir.remove_file(LOCK_FILE);
        drop(dir);
        drop(slot);
        self.root_dir.remove_dir(&self.name).is_ok()
    }

    /// Whether the entry named after this session in the recovery root is
    /// still the folder this session opened, and not a link.
    fn is_named_entry(&self, dir: &Dir) -> bool {
        let Ok(named) = self.root_dir.symlink_metadata(&self.name) else {
            return false;
        };
        if private::is_link(&named) || !named.is_dir() {
            return false;
        }
        #[cfg(unix)]
        {
            use cap_std::fs::MetadataExt as _;
            dir.dir_metadata()
                .is_ok_and(|opened| (opened.dev(), opened.ino()) == (named.dev(), named.ino()))
        }
        #[cfg(not(unix))]
        {
            // Windows keeps a folder with an open handle from being
            // renamed or replaced: the handle does not share deletion.
            let _ = dir;
            true
        }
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

    /// Take the number of a folder this session will create, so that the
    /// folder's path can be given out before anything is written: an X11
    /// receiver asks for a drag's file list while the button is still held.
    pub fn reserve(&self) -> Reserved {
        Reserved(self.next_number())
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

/// A folder number of a session that nothing has used yet. Dropping it
/// unused leaves a gap in the numbers and nothing on disk.
#[derive(Debug, PartialEq, Eq)]
pub struct Reserved(pub(super) u64);

impl Drop for Session {
    fn drop(&mut self) {
        self.finish(false);
    }
}

/// End a test's `session` and wait until its lock is free, as it is for
/// the next start after the process ends. Dropping the last handle closes
/// the lock, but a lock lasts while any copy of its handle is open: a
/// process that another test starts at that moment holds one until it
/// runs its program. A lock still held after ten seconds fails the test.
#[cfg(test)]
pub(in crate::archive) fn end_session(session: Arc<Session>) {
    let path = session.path.clone();
    drop(session);
    wait_for_unlock(&path);
}

/// A recovery offer holds the same session lock until it is dropped.
#[cfg(test)]
pub(super) fn wait_for_unlock(path: &Path) {
    let lock = path.join(LOCK_FILE);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let Ok(file) = std::fs::OpenOptions::new().write(true).open(&lock) else {
            return;
        };
        if file.try_lock().is_ok() {
            // A concurrent spawn may inherit the probe handle too.
            file.unlock().unwrap();
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the lock of {} is still held",
            lock.display()
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Write `name` in `dir` in one rename, so a reader sees the old file or the
/// complete new one, never part of it.
pub(super) fn write_atomic(dir: &Dir, name: &str, bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(dir, name, bytes, true)
}

/// [`write_atomic`], flushing the new file before the rename only when
/// `flush` asks for it.
fn write_atomic_with(dir: &Dir, name: &str, bytes: &[u8], flush: bool) -> io::Result<()> {
    let temporary = format!(".{name}.new");
    let _ = dir.remove_file(&temporary);
    let mut file = dir.open_with(&temporary, OpenOptions::new().write(true).create_new(true))?;
    let written = file.write_all(bytes).and_then(|()| {
        if flush {
            crate::durable::sync_all(&file)
        } else {
            Ok(())
        }
    });
    drop(file);
    if let Err(error) = written.and_then(|()| dir.rename(&temporary, dir, name)) {
        let _ = dir.remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}
