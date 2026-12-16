//! Access to the folders the user chose, for an edition in the App Sandbox
//! of macOS.
//!
//! The sandbox gives an application the files and folders the user names in
//! a panel, drops on it or opens with it, until it quits. A security-scoped
//! bookmark keeps such a folder for later runs: access to it starts when
//! the bookmark is resolved, and has to be stopped again. [`Access`] keeps
//! the bookmarks, and [`Grant`] is the access itself: it starts once for
//! all that hold it, and stops when the last of them ends.
//!
//! What the sandbox allows is asked of the sandbox and not worked out from
//! the bookmarks, so a folder the user dropped, or one the system allows
//! every application, needs no question. The other editions use
//! [`Access::default`], which allows everything and does nothing.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use crate::archive::ArchiveSnapshot;
use crate::archive::source::{HostFile, ReadSource};
#[cfg(not(target_os = "macos"))]
use crate::archive::temporary::dir_identity;

use serde_json::{Value, json};

use crate::settings::{self, SettingsError};

/// The file with the bookmarks, beside the settings.
pub const ACCESS_FILE: &str = "folder-access.json";
const FILE_VERSION: u64 = 1;
/// The folders to keep. The one used longest ago goes first.
const MAX_FOLDERS: usize = 128;
pub(crate) const MAX_BOOKMARK_BYTES: usize = 64 * 1024;
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// What an operation does at a path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Use {
    /// Read the file, or list the folder.
    Read,
    /// List the folder and create, replace and remove files in it.
    Change,
    /// Create or replace the file. The user can allow that for the file
    /// alone, without its folder.
    Save,
}

/// Permissions that a bookmark may restore after relaunch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BookmarkAccess {
    ReadOnly,
    ReadWrite,
}

/// The system's part: what the sandbox refuses, and its bookmarks.
pub trait Sandbox: Send + Sync {
    /// Whether the sandbox keeps this process from using `path`. Not a
    /// question of permissions: those are the same in every edition, and
    /// choosing a folder in a panel does not change them.
    fn refuses(&self, path: &Path, need: Use) -> bool {
        refused(path, need)
    }

    /// A security-scoped bookmark of the file or folder at `path`, which this
    /// process may use now.
    fn bookmark(&self, path: &Path, access: BookmarkAccess) -> io::Result<Vec<u8>>;

    /// Resolve `bookmark` and start access to what it names.
    fn start(&self, bookmark: &[u8]) -> io::Result<Started>;
}

/// Access that a bookmark started.
pub struct Started {
    /// Where the item is now. It may have been moved or renamed.
    pub path: PathBuf,
    /// The bookmark still works and has to be made again.
    pub stale: bool,
    /// Ends the access. Called once.
    pub stop: Box<dyn FnOnce() + Send + Sync>,
}

/// Access to a bookmarked file or folder. It ends when the last clone
/// is dropped.
#[derive(Clone)]
pub struct Grant {
    scope: Arc<Scope>,
}

impl Grant {
    /// The file or folder.
    pub fn path(&self) -> &Path {
        &self.scope.path
    }
}

impl fmt::Debug for Grant {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Grant").field(&self.path()).finish()
    }
}

struct Scope {
    path: PathBuf,
    directory: bool,
    stop: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl Scope {
    fn covers(&self, path: &Path) -> bool {
        self.path == path || (self.directory && path.starts_with(&self.path))
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
    }
}

/// The folders the user lets this application use. Clones share them.
#[derive(Clone, Default)]
pub struct Access(Option<Arc<Folders>>);

struct Folders {
    sandbox: Box<dyn Sandbox>,
    file: Option<PathBuf>,
    recent_settings: Option<PathBuf>,
    active_recent: Mutex<BTreeMap<PathBuf, Vec<RecentScope>>>,
    /// The folder used last is last.
    kept: Mutex<Vec<Kept>>,
}

struct RecentScope {
    bookmark: RecentArchiveBookmark,
    scope: Weak<Scope>,
}

/// A persistent grant and the identity of the archive the user opened.
/// The sandbox may resolve the old path even if a different file is there.
#[derive(Clone, PartialEq, Eq)]
pub struct RecentArchiveBookmark {
    pub(crate) data: Vec<u8>,
    pub(crate) file_identity: String,
}

impl RecentArchiveBookmark {
    fn matches_file_at(&self, path: &Path) -> bool {
        HostFile::open_selected(path)
            .ok()
            .and_then(|file| file.file_record_identity().ok())
            .is_some_and(|identity| identity == self.file_identity)
    }
}

struct Kept {
    /// As [`real_path`] gives it.
    path: PathBuf,
    bookmark: Vec<u8>,
    identity: String,
    active: Weak<Scope>,
}

impl fmt::Debug for Access {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Access")
            .field("sandboxed", &self.is_sandboxed())
            .finish()
    }
}

impl Access {
    /// Access in the App Sandbox, with the bookmarks in `file`. A file that
    /// cannot be read counts as empty: the user is asked again.
    pub fn sandboxed(sandbox: impl Sandbox + 'static, file: Option<PathBuf>) -> Self {
        Self::with_stores(sandbox, file, None)
    }

    /// Keep folder grants beside the settings and file bookmarks inside
    /// the recent archive history that owns them.
    pub fn sandboxed_for_settings(
        sandbox: impl Sandbox + 'static,
        settings: Option<&Path>,
    ) -> Self {
        Self::with_stores(
            sandbox,
            settings.map(|path| path.with_file_name(ACCESS_FILE)),
            settings.map(Path::to_path_buf),
        )
    }

    fn with_stores(
        sandbox: impl Sandbox + 'static,
        file: Option<PathBuf>,
        recent_settings: Option<PathBuf>,
    ) -> Self {
        let kept = file
            .as_deref()
            .and_then(|file| load(file).ok())
            .unwrap_or_default();
        Self(Some(Arc::new(Folders {
            sandbox: Box::new(sandbox),
            file,
            recent_settings,
            active_recent: Mutex::new(BTreeMap::new()),
            kept: Mutex::new(kept),
        })))
    }

    pub fn is_sandboxed(&self) -> bool {
        self.0.is_some()
    }

    /// Whether `path` can be used now, with the grants that are held. It
    /// opens files, so it does not belong on the interface's thread.
    pub fn allows(&self, path: &Path, need: Use) -> bool {
        self.0
            .as_ref()
            .is_none_or(|folders| !folders.sandbox.refuses(path, need))
    }

    /// Remember the exact archive while the system's grant still works.
    /// A recent file's bookmark does not represent its enclosing folder.
    /// The caller stores the data only if it can save the associated recent.
    pub fn make_recent_archive_bookmark(&self, source: &HostFile) -> Option<RecentArchiveBookmark> {
        let folders = self.0.as_ref()?;
        // The user selected this source, not a file that takes the same
        // name while the archive is being opened.
        source.check_unchanged().ok()?;
        let file_identity = source.file_record_identity().ok()?;
        // Open Recent only reads. On macOS creating a writable bookmark may
        // open the source for writing and change its quarantine attribute.
        let data = folders
            .sandbox
            .bookmark(&real_path(source.path()), BookmarkAccess::ReadOnly)
            .ok()?;
        source.check_unchanged().ok()?;
        (!data.is_empty() && data.len() <= MAX_BOOKMARK_BYTES).then_some(RecentArchiveBookmark {
            data,
            file_identity,
        })
    }

    /// Restore the file bookmark of an opened recent archive. A rejected
    /// bookmark leaves the original open flow to ask for fresh access.
    pub fn hold_recent_archive(&self, path: &Path) -> Option<Grant> {
        let folders = self.0.as_ref()?;
        let settings = settings::Settings::load(folders.recent_settings.as_deref()?).ok()?;
        let bookmark = settings.recent_archive_bookmark(path)?;
        self.start_recent_archive(path, bookmark)
    }

    /// A transactional save replaced the file and supplied the verified new
    /// snapshot. Retain the new grant while the original save grant is alive.
    pub fn renew_recent_archive_after_save(
        &self,
        saved: &ArchiveSnapshot,
        selected: &Path,
    ) -> Option<(PathBuf, RecentArchiveBookmark, Grant)> {
        self.0.as_ref()?.recent_settings.as_ref()?;
        // A selected alias may have moved during Save. Retain its recent
        // entry only if it still points to the exact file we published.
        let file = saved.published_host_file(selected).or_else(|| {
            (selected != saved.path())
                .then(|| saved.published_host_file(saved.path()))
                .flatten()
        })?;
        let bookmark = self.make_recent_archive_bookmark(&file)?;
        let grant = self.start_recent_archive(file.path(), bookmark.clone())?;
        Some((file.path().to_owned(), bookmark, grant))
    }

    fn start_recent_archive(&self, path: &Path, bookmark: RecentArchiveBookmark) -> Option<Grant> {
        let folders = self.0.as_ref()?;
        let lookup = real_path(path);
        let mut active = folders.active_recent();
        if let Some(scope) = active.get(&lookup).and_then(|records| {
            records
                .iter()
                .filter(|record| record.bookmark == bookmark)
                .find_map(|record| record.scope.upgrade())
        }) {
            return bookmark.matches_file_at(&lookup).then_some(Grant { scope });
        }
        let started = folders.sandbox.start(&bookmark.data).ok()?;
        let scope = Scope {
            path: real_path(path),
            directory: false,
            stop: Some(started.stop),
        };
        if real_path(&started.path) != scope.path || !bookmark.matches_file_at(&scope.path) {
            return None;
        }
        let scope = Arc::new(scope);
        active.retain(|_, records| {
            records.retain(|record| record.scope.strong_count() > 0);
            !records.is_empty()
        });
        active
            .entry(scope.path.clone())
            .or_default()
            .push(RecentScope {
                bookmark,
                scope: Arc::downgrade(&scope),
            });
        Some(Grant { scope })
    }

    /// Hold access from kept folders and active recent file grants. An
    /// archive's grant applies only to its path, including during edits.
    pub fn hold<'a>(&self, paths: impl IntoIterator<Item = &'a Path>) -> Vec<Grant> {
        let Some(folders) = &self.0 else {
            return Vec::new();
        };
        let mut held: Vec<Grant> = Vec::new();
        if folders.kept().is_empty() && folders.active_recent().is_empty() {
            return held;
        }
        let covered =
            |held: &[Grant], path: &Path| held.iter().any(|grant| grant.scope.covers(path));
        for path in paths {
            if covered(&held, path) {
                continue;
            }
            let real = real_path(path);
            // A link lies in one folder and what it names in another.
            let link = path
                .file_name()
                .map(|name| real_path(path.parent().unwrap_or(path)).join(name))
                .filter(|link| *link != real);
            for path in std::iter::once(real).chain(link) {
                if !covered(&held, &path) {
                    held.extend(folders.start(&path).or_else(|| {
                        folders
                            .active_recent()
                            .get(&path)
                            .and_then(|records| {
                                records.iter().find_map(|record| {
                                    let scope = record.scope.upgrade()?;
                                    record.bookmark.matches_file_at(&path).then_some(scope)
                                })
                            })
                            .map(|scope| Grant { scope })
                    }));
                }
            }
        }
        held
    }

    /// Keep the folder at `path`, which the user has just chosen, for later
    /// runs.
    pub fn keep(&self, path: &Path) -> Result<(), SettingsError> {
        let Some(folders) = &self.0 else {
            return Ok(());
        };
        let path = &real_path(path);
        let error = |error: io::Error| SettingsError::Io(error.to_string());
        let identity = directory_record_identity(path).map_err(error)?;
        let bookmark = folders
            .sandbox
            .bookmark(path, BookmarkAccess::ReadWrite)
            .map_err(error)?;
        if !matches_directory(path, &identity) {
            return Err(SettingsError::Io(
                "the folder changed while ArcForge was keeping access to it".into(),
            ));
        }
        folders.change(|kept| {
            let active = kept
                .iter()
                .position(|folder| folder.path == *path)
                .and_then(|index| {
                    let old = kept.remove(index);
                    (old.identity == identity).then_some(old.active)
                })
                .unwrap_or_default();
            kept.push(Kept {
                path: path.to_owned(),
                bookmark: bookmark.clone(),
                identity: identity.clone(),
                active,
            });
            let excess = kept.len().saturating_sub(MAX_FOLDERS);
            kept.drain(..excess);
        })
    }

    /// Stop keeping the folder at `path`. What holds it now keeps it until
    /// it ends.
    pub fn forget(&self, path: &Path) -> Result<(), SettingsError> {
        let Some(folders) = &self.0 else {
            return Ok(());
        };
        let path = real_path(path);
        folders.change(|kept| kept.retain(|folder| folder.path != path))
    }
}

impl Folders {
    fn active_recent(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Vec<RecentScope>>> {
        self.active_recent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn kept(&self) -> MutexGuard<'_, Vec<Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the kept folders, here and in the file, where another running
    /// copy of the application may have changed them too.
    fn change(&self, change: impl Fn(&mut Vec<Kept>)) -> Result<(), SettingsError> {
        let mut kept = self.kept();
        change(&mut kept);
        let Some(file) = &self.file else {
            return Ok(());
        };
        let _lock = settings::lock(file);
        let mut stored = load(file).unwrap_or_default();
        change(&mut stored);
        save(file, &stored)
    }

    /// Access to the kept folder that holds `path`: the one already
    /// started, or one that starts now.
    fn start(&self, path: &Path) -> Option<Grant> {
        let mut kept = self.kept();
        let holding: Vec<usize> = (0..kept.len())
            .rev()
            .filter(|&index| path.starts_with(&kept[index].path))
            .collect();
        for &index in &holding {
            let folder = &kept[index];
            if let Some(scope) = folder.active.upgrade()
                && matches_directory(&folder.path, &folder.identity)
            {
                return Some(Grant { scope });
            }
        }
        let mut renewed = None;
        let mut grant = None;
        for index in holding {
            let Ok(started) = self.sandbox.start(&kept[index].bookmark) else {
                continue;
            };
            let scope = Scope {
                path: kept[index].path.clone(),
                directory: true,
                stop: Some(started.stop),
            };
            // A bookmark can follow a moved folder or resolve an occupied
            // path. Only the original directory at the chosen path qualifies.
            if real_path(&started.path) != scope.path
                || !matches_directory(&scope.path, &kept[index].identity)
            {
                continue;
            }
            let mut folder = kept.remove(index);
            if started.stale {
                renewed = Some((folder.path.clone(), folder.identity.clone()));
            }
            let scope = Arc::new(scope);
            folder.active = Arc::downgrade(&scope);
            kept.push(folder);
            grant = Some(Grant { scope });
            break;
        }
        drop(kept);
        if let Some((path, identity)) = renewed
            && matches_directory(&path, &identity)
            && let Ok(bookmark) = self.sandbox.bookmark(&path, BookmarkAccess::ReadWrite)
            && matches_directory(&path, &identity)
        {
            // The old bookmark still worked, so a failure here only means
            // that the next run tries again.
            let _ = self.change(|kept| {
                for folder in kept
                    .iter_mut()
                    .filter(|folder| folder.path == path && folder.identity == identity)
                {
                    folder.bookmark.clone_from(&bookmark);
                }
            });
        }
        grant
    }
}

fn directory_record_identity(path: &Path) -> io::Result<String> {
    let directory = cap_std::fs::Dir::open_ambient_dir(path, cap_std::ambient_authority())?;
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::MetadataExt as _;
        use std::time::UNIX_EPOCH;

        let file = directory.into_std_file();
        let uuid = arcforge_platform_fs::volume_uuid(&file)?;
        let metadata = file.metadata()?;
        let (sign, born) = match metadata.created()?.duration_since(UNIX_EPOCH) {
            Ok(born) => ("", born),
            Err(error) => ("-", error.duration()),
        };
        Ok(format!(
            "volume:{}:ino:{}:born:{sign}{}.{:09}",
            settings::hex_encode(&uuid),
            metadata.ino(),
            born.as_secs(),
            born.subsec_nanos()
        ))
    }
    #[cfg(not(target_os = "macos"))]
    dir_identity(&directory)
}

fn matches_directory(path: &Path, identity: &str) -> bool {
    directory_record_identity(path).is_ok_and(|actual| actual == identity)
}

/// `path` without links and as the file system spells it. A panel and a
/// bookmark spell a name with its accents apart, and the list of a folder as
/// it is on disk. What is not there keeps its name in a folder that is.
fn real_path(path: &Path) -> PathBuf {
    if !cfg!(target_os = "macos") {
        return path.to_owned();
    }
    path.canonicalize()
        .unwrap_or_else(|_| match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => real_path(parent).join(name),
            _ => path.to_owned(),
        })
}

/// Whether the App Sandbox refuses this use of `path`. It answers `EPERM`; a
/// folder's permissions answer `EACCES`.
fn refused(path: &Path, need: Use) -> bool {
    #[cfg(target_os = "macos")]
    {
        use rustix::fs::{Access, Mode, OFlags};
        use rustix::io::Errno;
        let reading = || {
            // A path that names a pipe must not wait for its other end.
            let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
            rustix::fs::open(path, flags, Mode::empty()).is_err_and(|error| error == Errno::PERM)
        };
        match need {
            Use::Read => reading(),
            Use::Change => {
                reading() || rustix::fs::access(path, Access::WRITE_OK) == Err(Errno::PERM)
            }
            Use::Save => !crate::archive::may_save(path),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (path, need);
        false
    }
}

fn load(file: &Path) -> Result<Vec<Kept>, SettingsError> {
    let error = |error: io::Error| SettingsError::Io(error.to_string());
    let mut bytes = Vec::new();
    match fs::File::open(file) {
        Err(missing) if missing.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        opened => opened.map_err(error)?,
    }
    .take(MAX_FILE_BYTES + 1)
    .read_to_end(&mut bytes)
    .map_err(error)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(SettingsError::TooLarge);
    }
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|error| SettingsError::Invalid(error.to_string()))?;
    let folders = value
        .get("folders")
        .and_then(Value::as_array)
        .filter(|_| value.get("version").and_then(Value::as_u64) == Some(FILE_VERSION))
        .ok_or_else(|| SettingsError::Invalid("not a list of folders".into()))?;
    Ok(folders
        .iter()
        .take(MAX_FOLDERS)
        .filter_map(|folder| {
            Some(Kept {
                path: settings::decode_native_path(folder.get("path")?)?,
                bookmark: settings::hex_decode(
                    folder.get("bookmark")?.as_str()?,
                    MAX_BOOKMARK_BYTES,
                )?,
                // Earlier records have no identity and have to be renewed
                // through the selection panel.
                identity: folder
                    .get("identity")?
                    .as_str()
                    .filter(|value| !value.is_empty() && value.len() <= 128)?
                    .to_owned(),
                active: Weak::new(),
            })
        })
        .collect())
}

fn save(file: &Path, kept: &[Kept]) -> Result<(), SettingsError> {
    let folders: Vec<Value> = kept
        .iter()
        .map(|folder| {
            json!({
                "path": settings::encode_native_path(&folder.path),
                "bookmark": settings::hex_encode(&folder.bookmark),
                "identity": folder.identity,
            })
        })
        .collect();
    let mut bytes = serde_json::to_vec_pretty(&json!({
        "version": FILE_VERSION,
        "folders": folders,
    }))
    .map_err(|error| SettingsError::Invalid(error.to_string()))?;
    bytes.push(b'\n');
    let parent = file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| SettingsError::Io("the file has no folder".into()))?;
    fs::create_dir_all(parent).map_err(|error| SettingsError::Io(error.to_string()))?;
    settings::replace_file(file, parent, &bytes)
}

#[cfg(test)]
#[path = "access_tests.rs"]
mod tests;
