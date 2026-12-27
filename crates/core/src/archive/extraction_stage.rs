//! Where extraction stages are made, and how a later run removes the ones a
//! crashed run left behind.
//!
//! Unix removes a folder by name, so a stage is kept only in a folder whose
//! entries other accounts cannot rename: the destination folder itself when
//! it protects its entries, or otherwise a protected folder on the same mount,
//! called a stage home here. The candidates, in order, are this process's
//! temporary session, the system temporary folder, `/var/tmp`, the user's
//! cache folder and the folders above the destination that belong to this
//! account, up to the root of its mount.

#[cfg(unix)]
use std::cell::RefCell;
#[cfg(unix)]
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::Arc;

#[cfg(unix)]
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
#[cfg(unix)]
use cap_std::ambient_authority;
#[cfg(unix)]
use cap_std::fs::{Dir, OpenOptions};

use super::ArchiveError;
#[cfg(unix)]
use super::private_directory_builder;
#[cfg(unix)]
use crate::archive::source::ListedFolder;
#[cfg(unix)]
use crate::archive::temporary::Sensitivity;

/// The staged copy of a replacement file inside its stage.
#[cfg(unix)]
pub(super) const PAYLOAD: &str = "payload.part";
/// Before the exchange this holds staged output. After an interrupted
/// exchange it may hold the user's original, so a later run must leave it.
#[cfg(target_os = "macos")]
pub(super) const REVIEWED_PAYLOAD: &str = "reviewed-replacement";
/// The staged link inside its stage.
#[cfg(unix)]
pub(super) const LINK: &str = "link";
/// The staged folder inside its stage.
#[cfg(unix)]
pub(super) const OUTPUT: &str = "output";
/// The lock a live stage holds. A stage whose lock is free was left by a
/// run that ended without removing it.
#[cfg(unix)]
const LOCK: &str = "lock";
/// The lock until it is held. A stage that still has it is never removed by
/// another run, because its owner may be about to take the lock.
#[cfg(unix)]
const LOCK_PENDING: &str = "lock.pending";
pub(super) const STAGE_PREFIXES: [&str; 4] = [
    ".arcforge-extract-",
    ".arcforge-link-",
    ".arcforge-folder-",
    ".arcforge-spool-",
];
/// The folder in the user's cache that holds stages.
#[cfg(unix)]
const CACHE_FOLDER: &str = crate::BuildVariant::CURRENT.application_name();

/// Why a stage was not made.
#[derive(Debug)]
pub(super) enum StageError {
    /// No folder on the destination's mount can hold a stage safely. The
    /// message names the destination folder and every refused candidate.
    #[cfg_attr(not(unix), allow(dead_code))]
    Unavailable(String),
    Io(io::Error),
}

impl From<io::Error> for StageError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<StageError> for io::Error {
    fn from(error: StageError) -> Self {
        match error {
            StageError::Unavailable(message) => io::Error::new(
                io::ErrorKind::Unsupported,
                ArchiveError::Unsupported(message),
            ),
            StageError::Io(error) => error,
        }
    }
}

impl From<StageError> for ArchiveError {
    fn from(error: StageError) -> Self {
        io::Error::from(error).into()
    }
}

/// A newly created output tree can publish its metadata-bearing folders
/// from one private, locked wrapper. The handle is the original output
/// root. Existing destinations and drag promises use their own placement.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
struct NewTree {
    root: Dir,
    stage: Option<super::PrivateStage>,
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
impl NewTree {
    fn finish(&mut self, warnings: &mut Vec<String>) {
        if let Some(stage) = self.stage.take() {
            stage.finish_cleanup(&self.root, warnings);
        }
    }

    /// Keep a separate local stage when inheritance could differ or when
    /// the two directories cannot be proved to share their mount policy.
    #[cfg(target_os = "linux")]
    fn compatible(scratch: &Dir, parent: &Dir) -> io::Result<bool> {
        use rustix::fs::{AtFlags, StatxAttributes, StatxFlags, statx};

        // Use the live values on both sides for every rename. One statx
        // supplies group inheritance, mount and encryption together. If
        // any required field is unavailable, keep the parent-local stage.
        let fields = StatxFlags::MNT_ID | StatxFlags::MODE | StatxFlags::GID;
        let inspect = |dir: &Dir| statx(dir, "", AtFlags::EMPTY_PATH, fields);
        let from = inspect(scratch)?;
        let into = inspect(parent)?;
        if (from.stx_mask & into.stx_mask) & fields.bits() != fields.bits()
            || from.stx_mnt_id != into.stx_mnt_id
            || from.stx_dev_major != into.stx_dev_major
            || from.stx_dev_minor != into.stx_dev_minor
            || from.stx_gid != into.stx_gid
            || (from.stx_mode ^ into.stx_mode) & 0o2000 != 0
            || (from.stx_attributes | into.stx_attributes).contains(StatxAttributes::ENCRYPTED)
        {
            return Ok(false);
        }
        // O_PATH cannot answer either query. Use one readable handle
        // per side for the project flag and default ACL.
        let from = scratch.open(".")?;
        let into = parent.open(".")?;
        Ok(linux_project_flags(&from) == Some(false)
            && linux_project_flags(&into) == Some(false)
            && super::read_default_acl(&from)? == super::read_default_acl(&into)?)
    }

    #[cfg(not(target_os = "linux"))]
    fn compatible(scratch: &Dir, parent: &Dir) -> io::Result<bool> {
        use cap_std::fs::MetadataExt;
        let from = scratch.dir_metadata()?;
        let into = parent.dir_metadata()?;
        if from.gid() != into.gid() || (from.mode() ^ into.mode()) & 0o2000 != 0 {
            return Ok(false);
        }
        let volume = Volume::of(parent)?;
        if !volume.allows_shared_directory() || volume != Volume::of(scratch)? {
            return Ok(false);
        }
        // On macOS publication reads the actual parent's ACL for each folder.
        Ok(true)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
impl Drop for NewTree {
    fn drop(&mut self) {
        self.finish(&mut Vec::new());
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
impl StageHomes {
    /// Enable reuse only under a fresh root with a compatible policy.
    /// On other volumes leave the existing per-parent stages alone.
    pub(super) fn new_tree(&self, root: &Dir) -> bool {
        if Volume::of(root).is_ok_and(|volume| volume.allows_shared_directory())
            && let Ok(root) = root.try_clone()
        {
            self.tree.replace(Some(NewTree { root, stage: None }));
            true
        } else {
            false
        }
    }

    pub(super) fn try_shared_directory(
        &self,
        parent: &Dir,
        path: (&str, &str),
        mode: u32,
    ) -> io::Result<Option<super::CreatedDirectory>> {
        let mut tree = self.tree.borrow_mut();
        let Some(tree) = tree.as_mut() else {
            return Ok(None);
        };
        let root = &tree.root;
        if exposure(root)?.is_some() {
            return Ok(None);
        }
        let wrapper = match &tree.stage {
            Some(stage) => {
                stage.verify(root)?;
                stage
            }
            None => {
                self.sweep_once(root);
                tree.stage.insert(super::PrivateStage::create(
                    (root, &self.root, super::Holder::Destination),
                    root,
                    ".arcforge-folder-",
                )?)
            }
        };
        if !NewTree::compatible(&wrapper.directory, parent).unwrap_or(false) {
            return Ok(None);
        }
        super::publish_directory(&wrapper.directory, parent, path, mode).map(Some)
    }
}

/// The stage homes of one operation, found when a stage first needs one.
pub(super) struct StageHomes {
    /// The absolute path of the folder that output paths start from.
    root: PathBuf,
    #[cfg(unix)]
    state: RefCell<State>,
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
    tree: RefCell<Option<NewTree>>,
}

#[cfg(unix)]
#[derive(Default)]
struct State {
    sources: Sources,
    /// Homes found so far, by the destination volume they serve.
    homes: Vec<(Volume, Arc<StageHome>)>,
    /// Destination folders no home was found for, with the reason.
    refused: HashMap<PathBuf, String>,
    /// Probe results by destination folder.
    probed: HashMap<PathBuf, Result<(), String>>,
    /// Folders already searched for stages of crashed runs, by identity.
    swept: HashSet<(u64, u64)>,
    /// Folders a warning was given for.
    warned: HashSet<PathBuf>,
    warnings: Vec<String>,
}

/// Where the candidate homes are. Tests replace the system's.
#[cfg(unix)]
#[derive(Clone, Debug, Default)]
pub(super) struct Sources {
    /// Use a private folder of this process's temporary session.
    pub session: bool,
    /// The system temporary folder.
    pub temporary: Option<PathBuf>,
    /// The temporary folder that survives a restart.
    pub var_tmp: Option<PathBuf>,
    /// The user's cache folder. Stages go in its `ArcForge` folder.
    pub cache: Option<PathBuf>,
    /// Try the folders above the destination.
    pub ancestors: bool,
}

#[cfg(unix)]
impl Sources {
    fn system() -> Self {
        #[cfg(test)]
        if let Some(sources) = TEST_SOURCES.with(|sources| sources.borrow().clone()) {
            return sources;
        }
        Self {
            session: true,
            temporary: Some(std::env::temp_dir()),
            var_tmp: Some(PathBuf::from("/var/tmp")),
            cache: user_cache(),
            ancestors: true,
        }
    }
}

#[cfg(all(test, unix))]
thread_local! {
    pub(super) static TEST_SOURCES: RefCell<Option<Sources>> = const { RefCell::new(None) };
    /// Take every volume for one that keeps no owners, such as exFAT.
    pub(super) static TEST_WITHOUT_OWNERS: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// `$XDG_CACHE_HOME`, or `~/.cache`, on Linux; `~/Library/Caches` on macOS.
#[cfg(unix)]
fn user_cache() -> Option<PathBuf> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    #[cfg(target_os = "macos")]
    {
        absolute("HOME").map(|home| home.join("Library/Caches"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|home| home.join(".cache")))
    }
}

/// A protected folder on the destination's mount that holds stages.
#[cfg(unix)]
pub(super) struct StageHome {
    pub dir: Dir,
    pub path: PathBuf,
    /// The session folder that is the home, removed with everything in it
    /// when the operation and its last stage are done with it. It is listed
    /// with the private copies, so a CLI that ends on a signal removes it
    /// first and can then remove its session folder. After a crash the next
    /// process that stages in a session removes it.
    folder: Option<ListedFolder>,
}

#[cfg(unix)]
impl StageHome {
    /// The session folder removes its stages itself.
    pub fn in_session(&self) -> bool {
        self.folder.is_some()
    }
}

/// Why a folder does not protect the names of a stage in it.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Exposure {
    OtherOwner,
    GroupWritable,
    OtherWritable,
    /// The file system does not enforce ownership and permissions.
    NoPermissions,
    /// A macOS ACL lets other accounts change its entries.
    #[cfg(target_os = "macos")]
    AclGrants,
    /// New folders in it inherit a macOS ACL that lets other accounts change
    /// their entries.
    #[cfg(target_os = "macos")]
    InheritedAclGrants,
}

#[cfg(unix)]
impl Exposure {
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::OtherOwner => "is owned by another account",
            Self::GroupWritable => "is writable by its group",
            Self::OtherWritable => "is writable by other accounts",
            Self::NoPermissions => {
                "is on a file system that does not enforce ownership and permissions"
            }
            #[cfg(target_os = "macos")]
            Self::AclGrants => "lets other accounts change its entries through an ACL",
            #[cfg(target_os = "macos")]
            Self::InheritedAclGrants => {
                "passes on an ACL that lets other accounts change the entries of new folders"
            }
        }
    }
}

/// Why other accounts could rename or remove entries in `dir`, or `None`
/// when it is owned by this account and closed to others, or is sticky and
/// owned by this account or root.
#[cfg(unix)]
pub(super) fn exposure(dir: &Dir) -> io::Result<Option<Exposure>> {
    use cap_std::fs::MetadataExt;

    // Ownership and modes mean nothing on a file system that does not
    // enforce them, and no folder on it can do better.
    if !super::private_stage_volume(dir)? {
        return Ok(Some(Exposure::NoPermissions));
    }
    let meta = dir.dir_metadata()?;
    let uid = rustix::process::geteuid().as_raw();
    // A sticky folder owned by this account or root protects our entries
    // from other unprivileged accounts, even if they can add entries.
    let sticky = (meta.uid() == 0 || meta.uid() == uid) && meta.mode() & 0o1000 != 0;
    if !sticky {
        if meta.uid() != uid {
            return Ok(Some(Exposure::OtherOwner));
        }
        if meta.mode() & 0o002 != 0 {
            return Ok(Some(Exposure::OtherWritable));
        }
        if meta.mode() & 0o020 != 0 {
            return Ok(Some(Exposure::GroupWritable));
        }
    }
    #[cfg(target_os = "macos")]
    if arcforge_platform_fs::directory_has_mutating_grants(dir)? {
        return Ok(Some(Exposure::AclGrants));
    }
    Ok(None)
}

/// Whether an entry renamed from folder `from` into folder `into` keeps
/// what each gives its entries: the two are on one mount and alike in
/// Linux fscrypt encryption and project quota inheritance.
#[cfg(unix)]
pub(super) fn renames_alike(from: &Dir, into: &Dir) -> io::Result<bool> {
    Ok(Volume::of(from)? == Volume::of(into)?)
}

/// What decides whether a stage's contents can be renamed into a folder.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Volume {
    device: u64,
    /// The Linux mount ID, or 0.
    mount: u64,
    /// Linux fscrypt encrypts the folder.
    encrypted: bool,
    /// New entries take the folder's Linux project quota ID, or `None` when
    /// its flags cannot be read.
    project: Option<bool>,
}

#[cfg(unix)]
impl Volume {
    fn of(dir: &Dir) -> io::Result<Self> {
        use cap_std::fs::MetadataExt;
        let device = dir.dir_metadata()?.dev();
        #[cfg(target_os = "linux")]
        {
            Ok(Self {
                device,
                mount: super::linux_mount_id(dir)?,
                encrypted: linux_encrypted(dir),
                project: linux_project_inherit(dir),
            })
        }
        #[cfg(not(target_os = "linux"))]
        Ok(Self {
            device,
            mount: 0,
            encrypted: false,
            project: Some(false),
        })
    }

    /// Why a stage in a folder on `home` cannot serve a destination on
    /// `self`, or `None`. `above` says that the home is a folder above the
    /// destination.
    fn refuses(&self, home: &Self, above: bool) -> Option<&'static str> {
        if home.device != self.device {
            return Some("is on another file system");
        }
        if home.mount != self.mount {
            return Some("is on another mount");
        }
        // Linux refuses to rename into an encrypted folder from one with
        // another policy, and a file staged in an encrypted folder would stay
        // encrypted in a plain one. Every folder below an encrypted folder
        // has its policy, so only a folder above the destination is known to
        // share it.
        if home.encrypted != self.encrypted {
            return Some(if self.encrypted {
                "is not encrypted like the destination"
            } else {
                "is encrypted and the destination is not"
            });
        }
        if self.encrypted && !above {
            return Some("may use another encryption policy than the destination");
        }
        // Linux refuses to rename an entry with another project ID into a
        // folder that passes on its own. Without the flag the staged entry
        // gets ID 0. The IDs themselves cannot be read without unsafe code;
        // a folder above the destination is the only one likely to have
        // passed on the same ID, as with encryption.
        if self.project == Some(true) {
            if home.project != Some(true) {
                return Some("does not pass on a project quota ID like the destination");
            }
            if !above {
                return Some("may pass on another project quota ID than the destination");
            }
        }
        None
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
    fn allows_shared_directory(&self) -> bool {
        !self.only_above() && self.project.is_some()
    }

    /// Only a folder above the destination can hold its stages, so a home
    /// found for one destination says nothing about another.
    fn only_above(&self) -> bool {
        self.encrypted || self.project == Some(true)
    }
}

#[cfg(target_os = "linux")]
fn linux_encrypted(dir: &Dir) -> bool {
    use rustix::fs::{AtFlags, StatxAttributes, StatxFlags, statx};
    statx(dir, "", AtFlags::EMPTY_PATH, StatxFlags::empty()).is_ok_and(|stat| {
        stat.stx_attributes_mask
            .contains(StatxAttributes::ENCRYPTED)
            && stat.stx_attributes.contains(StatxAttributes::ENCRYPTED)
    })
}

#[cfg(target_os = "linux")]
fn linux_project_inherit(dir: &Dir) -> Option<bool> {
    use rustix::fs::{Mode, OFlags, openat};
    // FS_IOC_GETFLAGS needs a readable descriptor; cap-std holds O_PATH.
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let readable = openat(dir, ".", flags, Mode::empty()).ok()?;
    linux_project_flags(&readable)
}

#[cfg(target_os = "linux")]
fn linux_project_flags(readable: &impl std::os::fd::AsFd) -> Option<bool> {
    use rustix::fs::{IFlags, ioctl_getflags};
    use rustix::io::Errno;

    match ioctl_getflags(readable) {
        Ok(flags) => Some(flags.contains(IFlags::PROJECT_INHERIT)),
        // A file system without inode flags has no project quota.
        Err(Errno::NOTTY | Errno::OPNOTSUPP | Errno::INVAL) => Some(false),
        Err(_) => None,
    }
}

/// What a candidate search found.
#[cfg(unix)]
enum Found {
    Home(Arc<StageHome>),
    /// Probing only: a home exists or would be created.
    Possible,
}

impl StageHomes {
    /// Homes for an operation whose output paths start at `root`, an
    /// absolute path.
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
            tree: RefCell::new(None),
            #[cfg(unix)]
            state: RefCell::new(State {
                sources: Sources::system(),
                ..State::default()
            }),
        }
    }

    /// The absolute path of output path `relative`, for messages and for
    /// finding the folders above it.
    pub fn absolute(&self, relative: &str) -> PathBuf {
        relative
            .split('/')
            .filter(|component| !component.is_empty())
            .fold(self.root.clone(), |path, component| path.join(component))
    }

    /// Record that no stage can be made for `folder`, open as `directory`:
    /// one warning per folder. On a volume that keeps no owners, files and
    /// links are replaced without a stage, and only folders need one.
    #[cfg(unix)]
    pub fn note_unavailable(&self, directory: &Dir, folder: &Path, message: &str) {
        let mut state = self.state.borrow_mut();
        if state.warned.insert(folder.to_owned()) {
            let files = if super::private_stage_volume(directory).unwrap_or(true) {
                " Existing items there cannot be replaced; choose Skip or Keep Both for them."
            } else {
                ""
            };
            state.warnings.push(format!(
                "{message}.{files} Folders created there do not get the archive's time and permissions: they get the file system's time and mode 0700 less the umask, as without metadata."
            ));
        }
    }

    /// The warnings recorded so far.
    #[cfg(unix)]
    pub fn take_warnings(&self) -> Vec<String> {
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
        if let Some(mut tree) = self.tree.take() {
            tree.finish(&mut self.state.borrow_mut().warnings);
        }
        std::mem::take(&mut self.state.borrow_mut().warnings)
    }

    #[cfg(not(unix))]
    pub fn take_warnings(&self) -> Vec<String> {
        Vec::new()
    }

    /// The home for a stage whose output is renamed into `destination`, the
    /// folder at absolute `path`, or `None` when that folder protects a
    /// stage itself.
    #[cfg(unix)]
    pub fn holder(
        &self,
        destination: &Dir,
        path: &Path,
    ) -> Result<Option<Arc<StageHome>>, StageError> {
        let Some(exposed) = exposure(destination)? else {
            return Ok(None);
        };
        self.home(destination, path, Some(exposed)).map(Some)
    }

    /// The home for a stage that stays out of `destination`, the folder at
    /// absolute `path`, however well that folder protects it: files decoded
    /// before a review are not output yet.
    #[cfg(unix)]
    pub fn outside(&self, destination: &Dir, path: &Path) -> Result<Arc<StageHome>, StageError> {
        let exposed = exposure(destination)?;
        self.home(destination, path, exposed)
    }

    #[cfg(unix)]
    fn home(
        &self,
        destination: &Dir,
        path: &Path,
        exposed: Option<Exposure>,
    ) -> Result<Arc<StageHome>, StageError> {
        if exposed == Some(Exposure::NoPermissions) {
            return Err(StageError::Unavailable(no_permissions(path)));
        }
        let volume = Volume::of(destination)?;
        let mut state = self.state.borrow_mut();
        // A folder above an encrypted or project-quota destination is only
        // known to share its policy with folders below it, so search again
        // for each.
        if !volume.only_above() {
            let cached = state
                .homes
                .iter()
                .find(|(served, _)| *served == volume)
                .map(|(_, home)| Arc::clone(home));
            if let Some(home) = cached
                && exposure(&home.dir)?.is_none()
            {
                return Ok(home);
            }
        }
        if let Some(message) = state.refused.get(path) {
            return Err(StageError::Unavailable(message.clone()));
        }
        match search(&state.sources, path, exposed, &volume, true) {
            Ok(Found::Home(home)) => {
                state.homes.push((volume, Arc::clone(&home)));
                Ok(home)
            }
            Ok(Found::Possible) => unreachable!("a search that creates returns a home"),
            Err(message) => {
                state.refused.insert(path.to_owned(), message.clone());
                Err(StageError::Unavailable(message))
            }
        }
    }

    /// Whether a stage for output renamed into `destination`, the folder at
    /// absolute `path`, could be made. Nothing is created.
    #[cfg(unix)]
    pub fn probe(&self, destination: &Dir, path: &Path) -> io::Result<Result<(), String>> {
        let Some(exposure) = exposure(destination)? else {
            return Ok(Ok(()));
        };
        self.probe_exposed(destination, path, exposure)
    }

    /// Whether a stage could be made for a folder this operation creates
    /// below `ancestor`, the nearest existing folder at absolute `path`. A
    /// new folder is private to this account, so only the file system and,
    /// on macOS, an inherited ACL decide. Nothing is created.
    #[cfg(unix)]
    pub fn probe_below(&self, ancestor: &Dir, path: &Path) -> io::Result<Result<(), String>> {
        if !super::private_stage_volume(ancestor)? {
            return Ok(Err(no_permissions(path)));
        }
        #[cfg(target_os = "macos")]
        if arcforge_platform_fs::directory_inherits_mutating_grants(ancestor)? {
            return self.probe_exposed(ancestor, path, Exposure::InheritedAclGrants);
        }
        Ok(Ok(()))
    }

    #[cfg(unix)]
    fn probe_exposed(
        &self,
        destination: &Dir,
        path: &Path,
        exposure: Exposure,
    ) -> io::Result<Result<(), String>> {
        if exposure == Exposure::NoPermissions {
            return Ok(Err(no_permissions(path)));
        }
        let mut state = self.state.borrow_mut();
        if let Some(result) = state.probed.get(path) {
            return Ok(result.clone());
        }
        let volume = Volume::of(destination)?;
        let result = search(&state.sources, path, Some(exposure), &volume, false).map(|_| ());
        state.probed.insert(path.to_owned(), result.clone());
        Ok(result)
    }

    /// Remove what crashed runs left in `holder` the first time this
    /// operation makes a stage there. The session folder needs no search.
    #[cfg(unix)]
    pub fn sweep_once(&self, holder: &Dir) {
        use cap_std::fs::MetadataExt;
        let Ok(meta) = holder.dir_metadata() else {
            return;
        };
        if self
            .state
            .borrow_mut()
            .swept
            .insert((meta.dev(), meta.ino()))
        {
            sweep(holder);
        }
    }
}

#[cfg(unix)]
fn no_permissions(path: &Path) -> String {
    format!(
        "Extraction staging privacy cannot be verified on the file system of {path:?}: it does not enforce ownership and permissions"
    )
}

/// Find a home for a destination at `path` on `volume` that `exposure`
/// keeps from holding a stage itself, or that is not to hold one when it
/// is `None`. When `create` is false nothing is created and a found home
/// is reported as possible.
#[cfg(unix)]
fn search(
    sources: &Sources,
    path: &Path,
    exposure: Option<Exposure>,
    volume: &Volume,
    create: bool,
) -> Result<Found, String> {
    let mut reasons: Vec<String> = exposure
        .map(|exposure| format!("{path:?} {}", exposure.text()))
        .into_iter()
        .collect();
    let found = |dir: Dir, path: PathBuf| {
        if create {
            Found::Home(Arc::new(StageHome {
                dir,
                path,
                folder: None,
            }))
        } else {
            Found::Possible
        }
    };

    let mut session_failed = !sources.session;
    if sources.session
        && let Some(base) = sources.temporary.clone()
    {
        // The session folder is private to this process by construction;
        // only its mount and policies decide.
        match open(&base).and_then(|dir| Ok(volume.refuses(&Volume::of(&dir)?, false))) {
            Err(error) => {
                reasons.push(format!(
                    "the session folder in {base:?} is unavailable: {error}"
                ));
                session_failed = true;
            }
            Ok(Some(why)) => reasons.push(format!("the session folder in {base:?} {why}")),
            Ok(None) if !create => return Ok(Found::Possible),
            Ok(None) => match session_home() {
                Ok(home) => match refusal(&home.dir, volume, false) {
                    None => return Ok(Found::Home(Arc::new(home))),
                    Some(why) => reasons.push(format!("the session folder {:?} {why}", home.path)),
                },
                Err(error) => {
                    reasons.push(format!("the session folder could not be made: {error}"));
                    session_failed = true;
                }
            },
        }
    }
    // The temporary folder holds the session; try it directly only when the
    // session itself failed.
    let temporary = sources.temporary.clone().filter(|_| session_failed);
    for candidate in [temporary, sources.var_tmp.clone()].into_iter().flatten() {
        match open(&candidate) {
            Err(error) => reasons.push(format!("{candidate:?} is unavailable: {error}")),
            Ok(dir) => match refusal(&dir, volume, false) {
                None => return Ok(found(dir, candidate)),
                Some(why) => reasons.push(format!("{candidate:?} {why}")),
            },
        }
    }
    if let Some(cache) = sources.cache.clone() {
        match cache_home(&cache, volume, create) {
            Ok(Some(dir)) => return Ok(found(dir, cache.join(CACHE_FOLDER))),
            Ok(None) => return Ok(Found::Possible),
            Err(why) => reasons.push(why),
        }
    }
    if sources.ancestors {
        match ancestor_home(path, volume) {
            Ok((dir, ancestor)) => return Ok(found(dir, ancestor)),
            Err(why) => reasons.push(why),
        }
    }
    Err(format!(
        "No protected folder for extraction staging on the file system of {path:?}: {}",
        reasons.join("; ")
    ))
}

/// The nearest folder above the destination at `path` that can hold its
/// stages, or why none can. The folders tried are those of this account
/// on the destination's mount: the walk ends at the root of the mount and
/// at a folder another account owns, since what is above that belongs to
/// others, who could at least see a stage's name there. A destination
/// another account owns is in such a tree itself.
#[cfg(unix)]
fn ancestor_home(path: &Path, volume: &Volume) -> Result<(Dir, PathBuf), String> {
    use cap_std::fs::MetadataExt;

    let uid = rustix::process::geteuid().as_raw();
    let ours = |dir: &Dir| dir.dir_metadata().is_ok_and(|meta| meta.uid() == uid);
    // Resolve links first so the folders tried are the real ones above.
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if !open(&real).is_ok_and(|dir| ours(&dir)) {
        return Err("the folders above it are not tried, because it is not this account's".into());
    }
    let mut nearest = None;
    let mut end = "the root of its mount".to_owned();
    for ancestor in real.ancestors().skip(1) {
        let Ok(dir) = open(ancestor) else {
            end = format!("{ancestor:?}, which could not be opened");
            break;
        };
        let same_mount = Volume::of(&dir)
            .is_ok_and(|home| home.device == volume.device && home.mount == volume.mount);
        if !same_mount {
            break;
        }
        if !ours(&dir) {
            end = format!("{ancestor:?}, which is not this account's");
            break;
        }
        match refusal(&dir, volume, true) {
            None => return Ok((dir, ancestor.to_owned())),
            Some(why) if nearest.is_none() => nearest = Some(format!("{ancestor:?} {why}")),
            Some(_) => {}
        }
    }
    Err(match nearest {
        Some(nearest) => {
            format!("no folder above it qualifies up to {end}; the nearest, {nearest}")
        }
        None => format!("no folder above it qualifies up to {end}"),
    })
}

#[cfg(unix)]
fn open(path: &Path) -> io::Result<Dir> {
    Dir::open_ambient_dir(path, ambient_authority())
}

/// Why `dir` cannot hold a stage for a destination on `volume`, or `None`.
#[cfg(unix)]
fn refusal(dir: &Dir, volume: &Volume, above: bool) -> Option<String> {
    let checked = Volume::of(dir).and_then(|home| match volume.refuses(&home, above) {
        Some(why) => Ok(Some(why)),
        None => Ok(exposure(dir)?.map(Exposure::text)),
    });
    match checked {
        Ok(why) => why.map(str::to_owned),
        Err(error) => Some(format!("could not be checked: {error}")),
    }
}

#[cfg(unix)]
fn session_home() -> io::Result<StageHome> {
    static CLEARED: std::sync::Once = std::sync::Once::new();
    // A stage may hold an entry decrypted from an encrypted archive. The
    // folder is made, and the session started if need be, under the lock of
    // the listed folders: once a CLI that ends on a signal has removed them
    // and holds that lock, neither a stage nor a new session can be made,
    // so it leaves neither in the recovery root.
    let (folder, (dir, path, session)) =
        ListedFolder::create("stage", Sensitivity::Sensitive, |folder| {
            Ok((
                folder.dir().try_clone()?,
                folder.path().to_owned(),
                Arc::clone(folder.session()),
            ))
        })
        .map_err(io::Error::other)?;
    // A run that ended without cleaning up, such as a CLI run that was
    // killed, left its stages in its own session folder, where no sweep
    // looks. The first stage of this process in a session clears such
    // sessions when they hold nothing but private work folders. The scan
    // passes over this process's own session.
    CLEARED.call_once(|| {
        session.clear_abandoned_work();
    });
    Ok(StageHome {
        dir,
        path,
        folder: Some(folder),
    })
}

/// The `ArcForge` folder in the user's cache folder `cache`, created when
/// `create` allows, or why it cannot hold stages. `Ok(None)` means it would
/// be created.
#[cfg(unix)]
fn cache_home(cache: &Path, volume: &Volume, create: bool) -> Result<Option<Dir>, String> {
    let path = cache.join(CACHE_FOLDER);
    let base = open(cache).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!("{cache:?} does not exist"),
        _ => format!("{cache:?} is unavailable: {error}"),
    })?;
    let unavailable = |error: io::Error| format!("{path:?} is unavailable: {error}");
    let dir = match super::open_search_directory(&base, CACHE_FOLDER) {
        Ok(dir) => dir,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            // A new folder takes the cache folder's mount and policies.
            let checked = Volume::of(&base).map(|home| volume.refuses(&home, false));
            match checked {
                Ok(None) => {}
                Ok(Some(why)) => return Err(format!("{cache:?} {why}")),
                Err(error) => return Err(format!("{cache:?} could not be checked: {error}")),
            }
            #[cfg(target_os = "macos")]
            if arcforge_platform_fs::directory_inherits_mutating_grants(&base).unwrap_or(true) {
                return Err(format!("{cache:?} {}", Exposure::InheritedAclGrants.text()));
            }
            if !create {
                return Ok(None);
            }
            match base.create_dir_with(CACHE_FOLDER, &private_directory_builder()) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                    return Err(format!("{path:?} could not be made: {error}"));
                }
                _ => {}
            }
            super::open_search_directory(&base, CACHE_FOLDER).map_err(unavailable)?
        }
        Err(error) => return Err(unavailable(error)),
    };
    match refusal(&dir, volume, false) {
        None => Ok(Some(dir)),
        Some(why) => Err(format!("{path:?} {why}")),
    }
}

/// Create the lock of the stage `stage` and hold it while the stage exists.
/// When the file system offers no lock it stays under its pending name, and
/// no other run removes the stage.
#[cfg(unix)]
pub(super) fn lock_stage(stage: &Dir) -> io::Result<std::fs::File> {
    use cap_std::fs::OpenOptionsExt;
    use std::io::Write as _;

    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true).mode(0o600);
    let file = stage.open_with(LOCK_PENDING, &options)?.into_std();
    if file.try_lock().is_ok() {
        // For a person looking at a leftover; the lock decides.
        let _ = (&file)
            .write_all(format!("ArcForge stage of process {}\n", std::process::id()).as_bytes());
        stage.rename(LOCK_PENDING, stage, LOCK)?;
    }
    Ok(file)
}

/// Remove the lock of a stage that holds nothing else.
#[cfg(unix)]
pub(super) fn unlock_empty_stage(stage: &Dir) -> io::Result<()> {
    for entry in stage.entries()? {
        let name = entry?.file_name();
        if name != LOCK && name != LOCK_PENDING {
            return Err(io::Error::other(format!("it still holds {name:?}")));
        }
    }
    for name in [LOCK, LOCK_PENDING] {
        match stage.remove_file(name) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Remove the stages that ended runs of this account left in `holder`,
/// which must protect its entries. A stage is removed only when its name is
/// a stage name, it is a private folder of this account, its lock exists and
/// is free, and it holds nothing but what a stage holds. Returns how many
/// were removed.
#[cfg(unix)]
pub(super) fn sweep(holder: &Dir) -> usize {
    if !matches!(exposure(holder), Ok(None)) {
        return 0;
    }
    let Ok(entries) = holder.entries() else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_stage_name(name))
        .filter(|name| remove_ended(holder, name).unwrap_or(false))
        .count()
}

/// Whether `name` is a stage's: a stage prefix and 32 lowercase
/// hexadecimal digits.
pub(super) fn is_stage_name(name: &str) -> bool {
    STAGE_PREFIXES.iter().any(|prefix| {
        name.strip_prefix(prefix).is_some_and(|random| {
            random.len() == 32
                && random
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
    })
}

/// Whether extraction must not write `name`: a stage's name, or a Windows
/// replacement's with `.part`. A later run removes a folder with such a name
/// that looks like a stage a crash left behind, so the name is reserved even
/// though only an archive made for the purpose would contain it.
pub(super) fn reserved_name(name: &str) -> bool {
    is_stage_name(name) || name.strip_suffix(".part").is_some_and(is_stage_name)
}

#[cfg(unix)]
fn remove_ended(holder: &Dir, name: &str) -> io::Result<bool> {
    use cap_std::fs::MetadataExt;

    let stage = holder.open_dir_nofollow(name)?;
    let meta = stage.dir_metadata()?;
    if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o077 != 0 {
        return Ok(false);
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).follow(FollowSymlinks::No);
    let Ok(lock) = stage.open_with(LOCK, &options) else {
        return Ok(false);
    };
    let lock = lock.into_std();
    // A live stage holds its lock, also against this process.
    if !lock.metadata()?.is_file() || lock.try_lock().is_err() {
        return Ok(false);
    }
    // A spool holds a file for each entry it decoded before a review.
    let spool = name.starts_with(super::spool::PREFIX);
    let mut names = Vec::new();
    for entry in stage.entries()? {
        names.push(entry?.file_name());
        if !spool && names.len() > 4 {
            return Ok(false);
        }
    }
    let mut staged = Vec::new();
    for name in &names {
        match name.to_str() {
            Some(LOCK | PAYLOAD | LINK) => {}
            // A staged folder is renamed out before anything goes in it.
            Some(OUTPUT) if stage.open_dir_nofollow(OUTPUT)?.entries()?.next().is_none() => {}
            Some(name)
                if spool
                    && super::spool::is_staged_name(name)
                    && stage.symlink_metadata(name)?.is_file() =>
            {
                staged.push(name);
            }
            _ => return Ok(false),
        }
    }
    for name in staged {
        stage.remove_file(name)?;
    }
    for name in [PAYLOAD, LINK] {
        match stage.remove_file(name) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    match stage.remove_dir(OUTPUT) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    stage.remove_file(LOCK)?;
    let named = holder.symlink_metadata(name)?;
    if !named.is_dir() || named.dev() != meta.dev() || named.ino() != meta.ino() {
        return Ok(false);
    }
    holder.remove_dir(name)?;
    Ok(true)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn volume(encrypted: bool, project: Option<bool>) -> Volume {
        Volume {
            device: 1,
            mount: 7,
            encrypted,
            project,
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
    #[test]
    fn only_a_known_plain_volume_can_share_one_folder_stage() {
        assert!(volume(false, Some(false)).allows_shared_directory());
        assert!(!volume(true, Some(false)).allows_shared_directory());
        assert!(!volume(false, Some(true)).allows_shared_directory());
        assert!(!volume(false, None).allows_shared_directory());
    }

    #[test]
    fn a_home_must_share_the_mount_and_the_policies_a_rename_checks() {
        let plain = volume(false, Some(false));
        assert_eq!(plain.refuses(&plain, false), None);
        let other_device = Volume { device: 2, ..plain };
        assert!(plain.refuses(&other_device, true).is_some());
        let other_mount = Volume { mount: 8, ..plain };
        assert!(plain.refuses(&other_mount, true).is_some());

        let encrypted = volume(true, Some(false));
        assert!(plain.refuses(&encrypted, true).is_some());
        assert!(encrypted.refuses(&plain, true).is_some());
        // Only a folder above an encrypted destination shares its policy.
        assert!(encrypted.refuses(&encrypted, false).is_some());
        assert_eq!(encrypted.refuses(&encrypted, true), None);

        let quota = volume(false, Some(true));
        assert!(quota.refuses(&plain, true).is_some());
        assert!(quota.refuses(&volume(false, None), true).is_some());
        // Only a folder above it is likely to pass on the same ID.
        assert!(quota.refuses(&quota, false).is_some());
        assert_eq!(quota.refuses(&quota, true), None);
        assert!(quota.only_above() && encrypted.only_above() && !plain.only_above());
        assert_eq!(plain.refuses(&quota, false), None);
        // Flags that cannot be read do not refuse a home.
        assert_eq!(volume(false, None).refuses(&plain, false), None);
    }

    #[test]
    fn only_names_of_stages_are_searched() {
        let random = "0123456789abcdef0123456789abcdef";
        for prefix in STAGE_PREFIXES {
            assert!(is_stage_name(&format!("{prefix}{random}")));
            assert!(!is_stage_name(&format!("{prefix}{}", &random[1..])));
            assert!(!is_stage_name(&format!("{prefix}{random}0")));
            assert!(!is_stage_name(&format!(
                "{prefix}{}",
                random.to_uppercase()
            )));
        }
        assert!(!is_stage_name(&format!(".arcforge-save-{random}")));
        assert!(!is_stage_name(&format!("arcforge-extract-{random}")));
        assert!(reserved_name(&format!(".arcforge-extract-{random}.part")));
        assert!(!reserved_name(&format!(".arcforge-extract-{random}.txt")));
    }
}
