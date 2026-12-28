//! One controlled resolver for the files an archive needs beside it (#53):
//! the other volumes of a set, the next cabinet, an image's extents or its
//! backing file, or the dictionary a Zstandard frame names (#380).
//!
//! The resolver opens a file only when one of these allows it:
//!
//! - It is a plain file name in a folder the policy names as a root, such
//!   as the folder of the file the user opened, and its kind may be found
//!   there: volumes, cabinets and extents may; a backing file may not
//!   unless the policy says so, and a dictionary never, as a frame names
//!   it by number. A set that keeps files beside it in folders names each
//!   folder on the way, which is held to the same rules.
//! - The user chose that exact file for that reference, as in the panel
//!   that asks for a missing part.
//!
//! It never searches: it opens one name in each root, without following a
//! link in any component. A name with a folder, `..`, an absolute, drive
//! or device path, an alternate stream or a reserved device name is
//! refused before anything is opened. A file that is already part of the
//! chain that referred to it is refused as a cycle. A name found in a root
//! must be a regular file with one link: another name for a file elsewhere
//! needs the user's choice, as a symbolic link does. Files are opened
//! without blocking, so a FIFO or a device named like a volume cannot
//! stall the open. Each resolved file keeps a seal, its identity and stamp,
//! that a later resolution can be required to match. The files held open
//! at once, including the handles providers reopen from them, are bounded
//! per traversal through its budget.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use serde::Serialize;

use super::super::ArchiveError;
use super::super::stamp::{self, Evidence, SourceStamp};
use super::{HostFile, ReadSource, TraversalBudget};

/// What a sidecar file is to the archive that needs it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SidecarKind {
    /// Another volume of a volume set, with its index from 0.
    Volume { index: u64 },
    /// The last volume of a set whose last volume says how many it has,
    /// as a split ZIP's `name.zip` does (#491).
    LastVolume,
    /// The next or previous cabinet of a cabinet set.
    Cabinet,
    /// The file that lists what the volumes of a set hold, as `data1.hdr`
    /// of InstallShield does (#1016).
    Header,
    /// A file of a set that lies beside it instead of in a volume (#1016), or
    /// beside an ASAR archive instead of in it (#1039).
    Loose,
    /// The data of an archive whose list is a file of its own, as `01.dat` of
    /// an Egosoft catalog (#1032) and the first archives of Ren'Py (#1029).
    Data,
    /// A part of a disk image stored in a file of its own.
    Extent,
    /// The image a differencing image is based on.
    BackingFile,
    /// The WIM that has the data which another one, made against it, leaves out
    /// (#1139). That one does not name it.
    BaseWim,
    /// The dictionary a Zstandard frame was compressed with, by its ID.
    Dictionary { id: u32 },
}

impl SidecarKind {
    pub(crate) const DICTIONARY: &'static str = "Zstandard dictionary";
    /// [`Self::BaseWim`] in an error, for a host that has to say it in a sentence.
    pub const BASE_WIM: &'static str = "base WIM";

    pub fn label(self) -> String {
        match self {
            Self::Volume { index } => format!("volume {}", index.saturating_add(1)),
            Self::LastVolume => "last volume".into(),
            Self::Cabinet => "cabinet".into(),
            Self::Header => "header file".into(),
            Self::Loose => "loose file".into(),
            Self::Data => "data file".into(),
            Self::Extent => "image extent".into(),
            Self::BackingFile => "backing file".into(),
            Self::BaseWim => Self::BASE_WIM.into(),
            Self::Dictionary { .. } => Self::DICTIONARY.into(),
        }
    }

    /// Whether a root may provide this kind without the user choosing it.
    fn sibling(self, policy: &SidecarPolicy) -> bool {
        match self {
            Self::Volume { .. }
            | Self::LastVolume
            | Self::Cabinet
            | Self::Header
            | Self::Loose
            | Self::Data
            | Self::Extent => true,
            Self::BackingFile => policy.backing_files_in_roots,
            Self::BaseWim | Self::Dictionary { .. } => false,
        }
    }
}

/// The name an archive gives a sidecar.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SidecarReference {
    /// A name stored in the archive or image, as text.
    Stored(String),
    /// A name derived from the referring file's own name, such as the
    /// next volume's, in the platform's representation.
    Derived(OsString),
    /// A file below the archive's folder: the folders and the name.
    Below(Vec<String>),
}

impl SidecarReference {
    /// The reference for messages.
    pub fn display(&self) -> String {
        match self {
            Self::Stored(name) => name.clone(),
            Self::Derived(name) => name.to_string_lossy().into_owned(),
            Self::Below(parts) => parts.join("/"),
        }
    }

    pub(in crate::archive) fn native(&self) -> OsString {
        match self {
            Self::Stored(name) => OsString::from(name),
            Self::Derived(name) => name.clone(),
            Self::Below(parts) => OsString::from(parts.join("/")),
        }
    }
}

/// A file's identity: its device and inode, or its Windows volume serial
/// number and file ID. Compare two of them only while both files are open,
/// or to refuse cycles. To know a file again that was closed, use a
/// [`FileMark`](stamp::FileMark) or [`Facts`](stamp::Facts).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FileKey {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(windows)]
    id: arcforge_platform_fs::FileIdentity,
}

impl FileKey {
    /// The identity of a file or folder with this device and inode.
    #[cfg(unix)]
    pub(in crate::archive) fn from_parts(device: u64, inode: u64) -> Self {
        Self {
            device,
            inode: stamp::inode(inode),
        }
    }

    /// Whether the file can have another identity after it was closed. Then
    /// [`Facts`](stamp::Facts) and what goes with them tell more.
    pub(in crate::archive) fn can_change(self) -> bool {
        self.identities() != stamp::Identities::Last
    }

    /// Whether this identity lasts.
    pub(in crate::archive) fn identities(self) -> stamp::Identities {
        #[cfg(unix)]
        return stamp::identities(self.device);
        #[cfg(not(unix))]
        stamp::Identities::Last
    }

    /// What else tells a file with this identity from another one, `None`
    /// when the identity is enough.
    pub(in crate::archive) fn facts(
        self,
        len: u64,
        modified: Option<std::time::SystemTime>,
    ) -> Option<stamp::Facts> {
        #[cfg(unix)]
        return self
            .can_change()
            .then(|| stamp::Facts::new(self.device, false, len, modified));
        #[cfg(not(unix))]
        {
            let _ = (len, modified);
            None
        }
    }

    /// Identify the regular file at a native path, following the selected
    /// link just as opening an archive does. Call on an I/O worker.
    pub fn at_path(path: &Path) -> Result<Self, ArchiveError> {
        Self::of(&super::open_regular(path)?)
    }

    /// The identity of an open file.
    pub fn of(file: &std::fs::File) -> Result<Self, ArchiveError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let metadata = file.metadata()?;
            Ok(Self::from_parts(metadata.dev(), metadata.ino()))
        }
        #[cfg(windows)]
        {
            Ok(Self {
                id: arcforge_platform_fs::input_file_identity(file)?,
            })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = file;
            Err(ArchiveError::Unsupported(
                "file identities are not available on this system".into(),
            ))
        }
    }
}

/// What the resolver may open.
#[derive(Clone, Debug)]
pub struct SidecarPolicy {
    roots: Vec<PathBuf>,
    approved: Vec<(OsString, PathBuf)>,
    /// The approved names that an archive asked for, shared by the copies of the policy.
    asked: Arc<Mutex<BTreeSet<OsString>>>,
    /// Whether a root may provide a backing file without the user choosing
    /// it. Off by default.
    pub backing_files_in_roots: bool,
    /// The most resolved files held open at once.
    pub max_open_handles: usize,
}

impl Default for SidecarPolicy {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            approved: Vec::new(),
            asked: Arc::default(),
            backing_files_in_roots: false,
            max_open_handles: 64,
        }
    }
}

impl SidecarPolicy {
    /// A policy that resolves nothing until the user chooses a file.
    pub fn none() -> Self {
        Self::default()
    }

    /// The files beside `selected`, the file the user opened: its folder is
    /// the one root.
    pub fn siblings_of(selected: &Path) -> Self {
        let mut policy = Self::default();
        if let Some(folder) = selected.parent() {
            let folder = if folder.as_os_str().is_empty() {
                Path::new(".")
            } else {
                folder
            };
            policy.roots.push(folder.to_owned());
        }
        policy
    }

    /// Allow plain names in another folder the user chose.
    pub fn allow_folder(&mut self, folder: PathBuf) {
        if !self.roots.contains(&folder) {
            self.roots.push(folder);
        }
    }

    /// The user chose `path` for `reference`, as in a panel that asked for
    /// a missing part. Only that reference resolves to it.
    pub fn approve(&mut self, reference: &SidecarReference, path: PathBuf) {
        let name = reference.native();
        self.approved.retain(|(approved, _)| approved != &name);
        self.approved.push((name, path));
    }

    pub(in crate::archive) fn chosen_path(&self, reference: &SidecarReference) -> Option<&Path> {
        let name = reference.native();
        let (_, path) = self
            .approved
            .iter()
            .find(|(approved, _)| *approved == name)?;
        self.asked().insert(name);
        Some(path.as_path())
    }

    fn asked(&self) -> MutexGuard<'_, BTreeSet<OsString>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The names that [`Self::approve`] got and no archive asked for until now. Such a
    /// file has no effect, and the user should know.
    pub fn unused(&self) -> Vec<OsString> {
        let asked = self.asked();
        let names = self.approved.iter().map(|(name, _)| name);
        names
            .filter(|name| !asked.contains(*name))
            .cloned()
            .collect()
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }
}

/// A request to resolve one sidecar.
#[derive(Clone, Debug)]
pub struct SidecarRequest<'a> {
    pub kind: SidecarKind,
    pub reference: SidecarReference,
    /// The identities of the referring file and of every file that led to
    /// it. The resolved file must not be one of them.
    pub chain: &'a [FileKey],
    /// The seal the file had when it was resolved before. A different
    /// file at the name, or the same file changed, fails with
    /// `SourceChanged`.
    pub expect: Option<SidecarSeal>,
}

/// A resolved file's identity and what tells whether its data changed, to
/// require that a later resolution finds it unchanged.
#[derive(Clone, Debug)]
pub struct SidecarSeal {
    key: FileKey,
    evidence: Evidence,
}

impl SidecarSeal {
    /// Whether `found`, the seal of the open `file`, is this file with the
    /// same data ([`Evidence::admits`]).
    fn admits(&self, found: &Self, file: &std::fs::File) -> bool {
        let current = found.evidence.stamp();
        if self.key == found.key {
            self.evidence.admits(file, current)
        } else {
            self.evidence.recognizes(file, current)
        }
    }
}

/// Where a resolved file was found, to open that same file again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SidecarFound {
    /// The file the user chose for the reference.
    Chosen,
    /// The plain name in the policy's root at this index.
    Root(usize),
}

/// A resolved sidecar: its native path, identity and an open source.
#[derive(Debug)]
pub struct ResolvedSidecar {
    pub path: PathBuf,
    pub key: FileKey,
    pub seal: SidecarSeal,
    pub found: SidecarFound,
    source: Arc<HostFile>,
}

impl ResolvedSidecar {
    pub fn source(&self) -> Arc<dyn ReadSource> {
        Arc::clone(&self.source) as Arc<dyn ReadSource>
    }

    pub fn host(&self) -> &Arc<HostFile> {
        &self.source
    }
}

/// Counts one handle of a resolved file held open, in the traversal's
/// count; dropping it frees the place.
#[derive(Debug)]
pub(in crate::archive) struct HandleSlot {
    open: Arc<AtomicUsize>,
    max: usize,
}

impl HandleSlot {
    /// A place in `open`, refused when `max` handles are already open.
    pub(in crate::archive) fn take(
        open: &Arc<AtomicUsize>,
        max: usize,
    ) -> Result<Self, ArchiveError> {
        open.try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
            (count < max).then_some(count + 1)
        })
        .map_err(|_| {
            ArchiveError::LimitExceeded(format!(
                "more than {max} files beside the archive open at once"
            ))
        })?;
        Ok(Self {
            open: Arc::clone(open),
            max,
        })
    }

    /// Another place under the same bound, for a second handle to the
    /// same file.
    pub(in crate::archive) fn another(&self) -> Result<Self, ArchiveError> {
        Self::take(&self.open, self.max)
    }
}

impl Drop for HandleSlot {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The one resolver for sidecar files.
#[derive(Debug)]
pub struct SidecarResolver {
    policy: SidecarPolicy,
    roots: Vec<Root>,
}

/// A folder of the policy, opened when the resolver first looks in it.
///
/// Opening a folder reads it, and on macOS reading a folder such as
/// Downloads makes the system ask the user for access: an archive that
/// needs no file beside it must open without that (#685). The folder's
/// identity is taken when the resolver is made, without opening it, so a
/// folder that takes the root's path later is refused rather than
/// followed. On Windows a folder's identity needs an open handle, and
/// opening a folder asks nothing, so the folder is opened at once.
#[derive(Debug)]
struct Root {
    path: PathBuf,
    /// The folder as it was when the resolver was made, or why it could not
    /// be read.
    #[cfg(unix)]
    seen: Result<(FileKey, stamp::Facts), io::ErrorKind>,
    dir: OnceLock<Result<Dir, RootError>>,
}

#[derive(Clone, Copy, Debug)]
enum RootError {
    /// The folder could not be opened.
    Io(io::ErrorKind),
    /// Another folder took the root's path after the resolver was made.
    #[cfg(unix)]
    Replaced,
}

/// The identity of a folder, and what else tells it from another one.
#[cfg(unix)]
fn seen(metadata: &cap_std::fs::Metadata) -> (FileKey, stamp::Facts) {
    use cap_std::fs::MetadataExt as _;
    (
        FileKey::from_parts(metadata.dev(), metadata.ino()),
        stamp::Facts::of(metadata),
    )
}

impl Root {
    fn new(path: &Path) -> Self {
        let root = Self {
            path: path.to_owned(),
            #[cfg(unix)]
            seen: std::fs::metadata(path)
                .map(|metadata| seen(&cap_std::fs::Metadata::from_just_metadata(metadata)))
                .map_err(|error| error.kind()),
            dir: OnceLock::new(),
        };
        #[cfg(not(unix))]
        let _ = root.dir();
        root
    }

    /// The folder, opened at the first call.
    fn dir(&self) -> Result<&Dir, RootError> {
        self.dir
            .get_or_init(|| {
                #[cfg(test)]
                note_root_opened(&self.path);
                #[cfg(unix)]
                let (key, facts) = self.seen.map_err(RootError::Io)?;
                let dir = Dir::open_ambient_dir(&self.path, ambient_authority())
                    .map_err(|error| RootError::Io(error.kind()))?;
                #[cfg(unix)]
                {
                    let found = dir
                        .dir_metadata()
                        .map_err(|error| RootError::Io(error.kind()))?;
                    let (now, now_facts) = seen(&found);
                    // Any program may have put a file into it.
                    if now != key && !facts.may_be_touched(&now_facts) {
                        return Err(RootError::Replaced);
                    }
                }
                Ok(dir)
            })
            .as_ref()
            .map_err(|error| *error)
    }
}

#[cfg(test)]
thread_local! {
    /// Folder listings [`SidecarResolver::names`] made on this thread, for
    /// tests.
    pub(in crate::archive) static LISTINGS: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// The root folders resolvers opened, in any thread, for tests: each test
/// uses folders of its own.
#[cfg(test)]
pub(super) static OPENED_ROOTS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
fn note_root_opened(root: &Path) {
    OPENED_ROOTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(root.to_owned());
}

impl SidecarResolver {
    /// A resolver for `policy`. Each root is opened when the resolver
    /// first looks in it, and a folder that took its path since the
    /// resolver was made is refused, not followed ([`Root`]). A root that
    /// cannot be opened provides nothing; one that exists but may not be
    /// read, as when macOS privacy settings or permissions deny it, is
    /// reported as a refusal rather than as a missing file.
    pub fn new(policy: SidecarPolicy) -> Self {
        let roots = policy.roots.iter().map(|root| Root::new(root)).collect();
        Self { policy, roots }
    }

    pub fn policy(&self) -> &SidecarPolicy {
        &self.policy
    }

    /// The names of the files in the policy's folders, and the names the
    /// user chose files for: to tell a set that ends from one with a part
    /// missing in the middle. A folder that cannot be read lists nothing; a
    /// folder replaced since the resolver was made fails with
    /// `SourceChanged`, as reading from it does.
    pub fn names(&self, budget: &TraversalBudget) -> Result<Vec<OsString>, ArchiveError> {
        #[cfg(test)]
        LISTINGS.with(|count| count.set(count.get() + 1));
        let mut names: Vec<OsString> = self
            .policy
            .approved
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        names.extend(self.names_below(&[], budget)?);
        Ok(names)
    }

    /// The names in `folder` of the policy's folders, which is not reached
    /// through a link.
    pub fn names_below(
        &self,
        folder: &[String],
        budget: &TraversalBudget,
    ) -> Result<Vec<OsString>, ArchiveError> {
        let mut names = Vec::new();
        if folder
            .iter()
            .any(|name| validate_sidecar_name(name).is_err())
        {
            return Ok(names);
        }
        for root in &self.roots {
            let dir = match root.dir() {
                Ok(dir) => dir,
                Err(RootError::Io(_)) => continue,
                #[cfg(unix)]
                Err(RootError::Replaced) => return Err(ArchiveError::SourceChanged),
            };
            let mut below: Option<Dir> = None;
            if folder.iter().any(|name| {
                let next = below.as_ref().unwrap_or(dir).open_dir_nofollow(name);
                below = next.ok();
                below.is_none()
            }) {
                continue;
            }
            let Ok(entries) = below.as_ref().unwrap_or(dir).entries() else {
                continue;
            };
            for (count, entry) in entries.enumerate() {
                if count % 4096 == 0 {
                    budget.check()?;
                }
                if let Ok(entry) = entry {
                    names.push(entry.file_name());
                }
            }
        }
        Ok(names)
    }

    /// Resolve `request` under the policy. A file the user chose for the
    /// reference is used as chosen, before any file beside the archive:
    /// an explicit choice answers the name, even when a wrong file sits
    /// beside it. Missing files fail with `MissingSidecar` naming the
    /// folders looked in; refused ones with `SidecarDenied`, saying whether
    /// choosing the file would do.
    pub fn resolve(
        &self,
        request: &SidecarRequest<'_>,
        budget: &TraversalBudget,
    ) -> Result<ResolvedSidecar, ArchiveError> {
        budget.check()?;
        let display = request.reference.display();
        let deny = |reason: String, selectable: bool| ArchiveError::SidecarDenied {
            kind: request.kind.label(),
            reference: display.clone(),
            reason,
            selectable,
            native: Box::new(request.reference.native()),
        };
        if let Some(path) = self.policy.chosen_path(&request.reference) {
            return self.open_chosen_file(request, path, budget, &deny);
        }
        let components =
            check_reference(&request.reference).map_err(|reason| deny(reason, false))?;
        if request.kind.sibling(&self.policy) {
            self.find_beside(request, &components, budget, &deny)
        } else {
            Err(deny(
                format!(
                    "a {} is opened only after you choose it",
                    request.kind.label()
                ),
                true,
            ))
        }
    }

    /// Open again the file `found` says a reference resolved to, at `path`,
    /// for a set read long after it was opened: the same file, unchanged,
    /// as `request.expect` requires, never a new resolution, so a file put
    /// beside the archive since does not take the place of the one read.
    pub fn reopen(
        &self,
        request: &SidecarRequest<'_>,
        path: &Path,
        found: SidecarFound,
        budget: &TraversalBudget,
    ) -> Result<ResolvedSidecar, ArchiveError> {
        budget.check()?;
        let deny = |reason: String, selectable: bool| ArchiveError::SidecarDenied {
            kind: request.kind.label(),
            reference: request.reference.display(),
            reason,
            selectable,
            native: Box::new(request.reference.native()),
        };
        match found {
            SidecarFound::Chosen => self.open_chosen_file(request, path, budget, &deny),
            SidecarFound::Root(index) => {
                let root = self.roots.get(index).ok_or(ArchiveError::SourceChanged)?;
                let dir = root.dir().map_err(|error| match error {
                    RootError::Io(kind) => super::look_failed(path, false, io::Error::from(kind)),
                    #[cfg(unix)]
                    RootError::Replaced => ArchiveError::SourceChanged,
                })?;
                let components: Vec<OsString> = path
                    .strip_prefix(&root.path)
                    .map_err(|_| ArchiveError::SourceChanged)?
                    .iter()
                    .map(ToOwned::to_owned)
                    .collect();
                if components.is_empty() {
                    return Err(ArchiveError::SourceChanged);
                }
                match open_no_follow(dir, &components) {
                    Ok(Some(file)) => self.finish(
                        request,
                        (path.to_owned(), found),
                        file.into_std(),
                        budget,
                        &deny,
                    ),
                    Err(Refusal::Io(error)) => Err(super::look_failed(path, false, error)),
                    Ok(None) | Err(_) => Err(ArchiveError::SourceChanged),
                }
            }
        }
    }

    /// Open the file the user chose for `request` as chosen: a link at its
    /// end is followed, but it must be a regular file.
    fn open_chosen_file(
        &self,
        request: &SidecarRequest<'_>,
        path: &Path,
        budget: &TraversalBudget,
        deny: &dyn Fn(String, bool) -> ArchiveError,
    ) -> Result<ResolvedSidecar, ArchiveError> {
        let file = open_chosen(path).map_err(|error| {
            deny(
                format!("the chosen file could not be opened: {error}"),
                true,
            )
        })?;
        self.finish(
            request,
            (path.to_owned(), SidecarFound::Chosen),
            file,
            budget,
            deny,
        )
    }

    /// Find the file `components` names in the policy's folders.
    fn find_beside(
        &self,
        request: &SidecarRequest<'_>,
        components: &[OsString],
        budget: &TraversalBudget,
        deny: &dyn Fn(String, bool) -> ArchiveError,
    ) -> Result<ResolvedSidecar, ArchiveError> {
        let display = request.reference.display();
        let mut searched = Vec::new();
        let mut unreadable = Vec::new();
        for (index, root) in self.roots.iter().enumerate() {
            budget.check()?;
            searched.push(root.path.to_string_lossy().into_owned());
            let dir = match root.dir() {
                Ok(dir) => dir,
                Err(RootError::Io(io::ErrorKind::NotFound)) => continue,
                Err(RootError::Io(_)) => {
                    unreadable.push(root.path.to_string_lossy().into_owned());
                    continue;
                }
                #[cfg(unix)]
                Err(RootError::Replaced) => return Err(ArchiveError::SourceChanged),
            };
            match open_no_follow(dir, components) {
                Ok(Some(file)) => {
                    let path = components
                        .iter()
                        .fold(root.path.clone(), |path, part| path.join(part));
                    return self.finish(
                        request,
                        (path, SidecarFound::Root(index)),
                        file.into_std(),
                        budget,
                        &deny,
                    );
                }
                Ok(None) => {}
                Err(Refusal::Link) => {
                    return Err(deny(
                        "it is a link, and ArcForge does not follow links to the files an archive needs".into(),
                        true,
                    ));
                }
                Err(Refusal::HardLink(links)) => {
                    return Err(deny(
                        format!(
                            "the file has {links} names, so it may be a file from another folder"
                        ),
                        true,
                    ));
                }
                Err(Refusal::NotFile) => {
                    return Err(deny("it is not a regular file".into(), false));
                }
                Err(Refusal::Io(error)) => {
                    return Err(deny(format!("it could not be opened: {error}"), true));
                }
            }
        }
        if !unreadable.is_empty() {
            budget.note_refused_folder();
            return Err(deny(
                format!(
                    "ArcForge may not read the folder {}; allow access to it",
                    unreadable
                        .iter()
                        .map(|root| format!("“{root}”"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                true,
            ));
        }
        Err(ArchiveError::MissingSidecar {
            kind: request.kind.label(),
            reference: display,
            searched,
            native: Box::new(request.reference.native()),
        })
    }

    /// Check the file opened from `path` and make its source; a file the
    /// user chose has a link at its end followed when it is opened again.
    fn finish(
        &self,
        request: &SidecarRequest<'_>,
        (path, found): (PathBuf, SidecarFound),
        file: std::fs::File,
        budget: &TraversalBudget,
        deny: &dyn Fn(String, bool) -> ArchiveError,
    ) -> Result<ResolvedSidecar, ArchiveError> {
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Err(deny("it is not a regular file".into(), false));
        }
        budget.remember(&path, &metadata);
        let key = FileKey::of(&file)?;
        if request.chain.contains(&key) {
            return Err(deny(
                "it is a file the archive was already read from, which would make a cycle".into(),
                false,
            ));
        }
        let stamp = SourceStamp::of(&file)?;
        let evidence = match &request.expect {
            Some(expected) if expected.key == key => expected.evidence.again(&file, stamp),
            _ => Evidence::of(&file, stamp),
        };
        let seal = SidecarSeal { key, evidence };
        if request
            .expect
            .as_ref()
            .is_some_and(|expected| !expected.admits(&seal, &file))
        {
            return Err(ArchiveError::SourceChanged);
        }
        let slot = budget.take_file_handle(self.policy.max_open_handles)?;
        let follow = found == SidecarFound::Chosen;
        let evidence = seal.evidence.clone();
        let source = HostFile::with_evidence(path.clone(), file, Some(slot), follow, evidence)?;
        Ok(ResolvedSidecar {
            path,
            key,
            seal,
            found,
            source: Arc::new(source),
        })
    }
}

enum Refusal {
    Link,
    HardLink(u64),
    NotFile,
    Io(io::Error),
}

/// The open flags that keep opening a FIFO or a device from waiting for a
/// writer or for hardware. They are cleared again once the file is known to
/// be regular.
#[cfg(unix)]
fn nonblocking() -> i32 {
    rustix::fs::OFlags::NONBLOCK.bits() as i32
}

/// Make reads of a regular file opened with [`nonblocking`] blocking again.
#[cfg(unix)]
pub(super) fn clear_nonblocking(file: &impl std::os::fd::AsFd) -> io::Result<()> {
    let flags = rustix::fs::fcntl_getfl(file)?;
    rustix::fs::fcntl_setfl(file, flags - rustix::fs::OFlags::NONBLOCK)?;
    Ok(())
}

/// Open a file the user chose, without waiting on a FIFO or a device, and
/// refuse anything but a regular file.
fn open_chosen(path: &Path) -> io::Result<std::fs::File> {
    let file = super::open_for_reading(path, true)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("it is not a regular file"));
    }
    Ok(file)
}

/// Open `components` under `dir` without following a link in any of
/// them. `None` when the file is not there.
fn open_no_follow(
    dir: &Dir,
    components: &[OsString],
) -> Result<Option<cap_std::fs::File>, Refusal> {
    let (last, folders) = components
        .split_last()
        .expect("a checked reference has a name");
    let mut current: Option<Dir> = None;
    for folder in folders {
        let parent = current.as_ref().unwrap_or(dir);
        match parent.symlink_metadata(folder) {
            Ok(metadata) if metadata.is_symlink() => return Err(Refusal::Link),
            Ok(metadata) if !metadata.is_dir() => return Ok(None),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(Refusal::Io(error)),
        }
        current = Some(parent.open_dir_nofollow(folder).map_err(Refusal::Io)?);
    }
    let parent = current.as_ref().unwrap_or(dir);
    match parent.symlink_metadata(last) {
        Ok(metadata) if metadata.is_symlink() => return Err(Refusal::Link),
        Ok(metadata) if !metadata.is_file() => return Err(Refusal::NotFile),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Refusal::Io(error)),
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    cap_std::fs::OpenOptionsExt::custom_flags(&mut options, nonblocking());
    match parent.open_with(last, &options) {
        Ok(file) => {
            let metadata = file.metadata().map_err(Refusal::Io)?;
            // A new volume had a second name in the private folder of its
            // save, which FUSE counts for up to a second more.
            #[cfg(target_os = "linux")]
            let metadata = if cap_fs_ext::MetadataExt::nlink(&metadata) > 1 {
                let file = file.try_clone().map_err(Refusal::Io)?.into_std();
                super::super::network_times::refresh(&file);
                file.metadata()
                    .map(cap_std::fs::Metadata::from_just_metadata)
                    .map_err(Refusal::Io)?
            } else {
                metadata
            };
            let links = cap_fs_ext::MetadataExt::nlink(&metadata);
            if metadata.is_symlink() {
                Err(Refusal::Link)
            } else if !metadata.is_file() {
                Err(Refusal::NotFile)
            } else if links > 1 {
                Err(Refusal::HardLink(links))
            } else {
                #[cfg(unix)]
                clear_nonblocking(&file).map_err(Refusal::Io)?;
                Ok(Some(file))
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        // Replaced by a link since it was looked at: refuse, do not follow.
        Err(error) => match parent.symlink_metadata(last) {
            Ok(metadata) if metadata.is_symlink() => Err(Refusal::Link),
            _ => Err(Refusal::Io(error)),
        },
    }
}

/// Check a reference and split it into the names to open, refusing it
/// before anything is opened when it is not a plain relative name.
fn check_reference(reference: &SidecarReference) -> Result<Vec<OsString>, String> {
    match reference {
        SidecarReference::Stored(name) => {
            validate_sidecar_name(name)?;
            Ok(vec![OsString::from(name)])
        }
        SidecarReference::Derived(name) => {
            let text = name.to_string_lossy();
            validate_sidecar_name(&text)?;
            let mut components = Path::new(name).components();
            match (components.next(), components.next()) {
                (Some(Component::Normal(only)), None) if only == name.as_os_str() => {
                    Ok(vec![only.to_owned()])
                }
                _ => Err("it is not a plain file name".into()),
            }
        }
        SidecarReference::Below(parts) => {
            if parts.is_empty() || parts.len() > MAX_DEPTH {
                return Err("it is not a path of a file".into());
            }
            for part in parts {
                validate_sidecar_name(part)?;
            }
            Ok(parts.iter().map(OsString::from).collect())
        }
    }
}

/// The most folders a [`SidecarReference::Below`] names.
const MAX_DEPTH: usize = 32;

/// Why `name` cannot name a sidecar, when it cannot: it must be one plain
/// file name, portable to every supported platform.
pub fn validate_sidecar_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("the name is empty".into());
    }
    if name.len() > 255 {
        return Err("the name is longer than 255 bytes".into());
    }
    if name.contains('\0') || name.chars().any(char::is_control) {
        return Err("the name holds a control character".into());
    }
    if name.starts_with(['/', '\\']) {
        return Err("it is an absolute path".into());
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Err("it names a drive".into());
    }
    if name.contains(':') {
        return Err("it names a drive or an alternate data stream".into());
    }
    if name.contains(['/', '\\']) {
        let parts: Vec<_> = name.split(['/', '\\']).collect();
        if parts.contains(&"..") {
            return Err("it leaves the folder with “..”".into());
        }
        return Err("it names a file in another folder".into());
    }
    if name == "." || name == ".." {
        return Err("it names a folder".into());
    }
    if name.ends_with(['.', ' ']) {
        return Err("it ends with a dot or a space, which Windows drops".into());
    }
    if reserved_device_name(name) {
        return Err("it is a reserved device name".into());
    }
    if name.contains(['<', '>', '"', '|', '?', '*']) {
        return Err("it holds a character Windows does not allow in names".into());
    }
    Ok(())
}

/// A Windows device name, which opens the device rather than a file
/// whatever the extension: CON, PRN, AUX, NUL, COM0 to COM9, LPT0 to LPT9
/// and their superscript forms.
pub(in crate::archive) fn reserved_device_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.len() > 3
        && stem[3..]
            .chars()
            .all(|digit| digit.is_ascii_digit() || matches!(digit, '¹' | '²' | '³'))
        && stem[3..].chars().count() == 1)
}
