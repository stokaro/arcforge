//! One controlled resolver for the files an archive needs beside it (#53):
//! the other volumes of a set, the next cabinet, an image's extents or its
//! backing file.
//!
//! The resolver opens a file only when one of these allows it:
//!
//! - It is a plain file name in a folder the policy names as a root, such
//!   as the folder of the file the user opened, and its kind may be found
//!   there: volumes, cabinets and extents may; a backing file may not
//!   unless the policy says so.
//! - The user chose that exact file for that reference, as in the panel
//!   that asks for a missing part.
//!
//! It never searches: it opens one name in each root, without following a
//! link in any component. A name with a folder, `..`, an absolute, drive
//! or device path, an alternate stream or a reserved device name is
//! refused before anything is opened. A file that is already part of the
//! chain that referred to it is refused as a cycle. Each resolved file
//! keeps an identity that a later resolution can be required to match, and
//! the number of files held open at once is bounded.

use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use serde::Serialize;

use super::super::ArchiveError;
use super::{HostFile, ReadSource, TraversalBudget};

/// What a sidecar file is to the archive that needs it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SidecarKind {
    /// Another volume of a volume set, with its index from 0.
    Volume { index: u64 },
    /// The next or previous cabinet of a cabinet set.
    Cabinet,
    /// A part of a disk image stored in a file of its own.
    Extent,
    /// The image a differencing image is based on.
    BackingFile,
}

impl SidecarKind {
    pub fn label(self) -> String {
        match self {
            Self::Volume { index } => format!("volume {}", index.saturating_add(1)),
            Self::Cabinet => "cabinet".into(),
            Self::Extent => "image extent".into(),
            Self::BackingFile => "backing file".into(),
        }
    }

    /// Whether a root may provide this kind without the user choosing it.
    fn sibling(self, policy: &SidecarPolicy) -> bool {
        match self {
            Self::Volume { .. } | Self::Cabinet | Self::Extent => true,
            Self::BackingFile => policy.backing_files_in_roots,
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
}

impl SidecarReference {
    /// The reference for messages.
    pub fn display(&self) -> String {
        match self {
            Self::Stored(name) => name.clone(),
            Self::Derived(name) => name.to_string_lossy().into_owned(),
        }
    }

    fn native(&self) -> OsString {
        match self {
            Self::Stored(name) => OsString::from(name),
            Self::Derived(name) => name.clone(),
        }
    }
}

/// A file's identity, kept without holding it open, to recognize the same
/// file again and to refuse cycles: its device and inode, or its Windows
/// volume serial number and file ID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileKey {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(windows)]
    id: arcforge_platform_fs::FileIdentity,
}

impl FileKey {
    /// The identity of an open file.
    pub fn of(file: &std::fs::File) -> Result<Self, ArchiveError> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let metadata = file.metadata()?;
            Ok(Self {
                device: metadata.dev(),
                inode: metadata.ino(),
            })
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
    /// The identity the file had when it was resolved before. A different
    /// file at the name fails with `SourceChanged`.
    pub expect: Option<FileKey>,
}

/// A resolved sidecar: its native path, identity and an open source.
#[derive(Debug)]
pub struct ResolvedSidecar {
    pub path: PathBuf,
    pub key: FileKey,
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

/// Counts a resolved file held open; dropping it frees the place.
#[derive(Debug)]
pub(in crate::archive) struct HandleSlot(Arc<AtomicUsize>);

impl Drop for HandleSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The one resolver for sidecar files.
#[derive(Debug)]
pub struct SidecarResolver {
    policy: SidecarPolicy,
    roots: Vec<(PathBuf, Option<Dir>)>,
    open: Arc<AtomicUsize>,
}

impl SidecarResolver {
    /// Open the policy's roots now, so a root replaced later is not
    /// followed. A root that cannot be opened provides nothing.
    pub fn new(policy: SidecarPolicy) -> Self {
        let roots = policy
            .roots
            .iter()
            .map(|root| {
                (
                    root.clone(),
                    Dir::open_ambient_dir(root, ambient_authority()).ok(),
                )
            })
            .collect();
        Self {
            policy,
            roots,
            open: Arc::default(),
        }
    }

    pub fn policy(&self) -> &SidecarPolicy {
        &self.policy
    }

    /// The number of resolved files held open now.
    pub fn open_handles(&self) -> usize {
        self.open.load(Ordering::Acquire)
    }

    /// Resolve `request` under the policy. Missing files fail with
    /// `MissingSidecar` naming the folders looked in; refused ones with
    /// `SidecarDenied`, saying whether choosing the file would do.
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
        };
        let name = request.reference.native();
        if let Some((_, path)) = self
            .policy
            .approved
            .iter()
            .find(|(approved, _)| approved == &name)
        {
            // The user chose this file; the choice is followed as made.
            let file = std::fs::File::open(path).map_err(|error| {
                deny(
                    format!("the chosen file could not be opened: {error}"),
                    true,
                )
            })?;
            return self.finish(request, path.clone(), file, &deny);
        }
        let components =
            check_reference(&request.reference).map_err(|reason| deny(reason, false))?;
        if !request.kind.sibling(&self.policy) {
            return Err(deny(
                format!(
                    "a {} is opened only after you choose it",
                    request.kind.label()
                ),
                true,
            ));
        }
        let mut searched = Vec::new();
        for (root, dir) in &self.roots {
            budget.check()?;
            searched.push(root.to_string_lossy().into_owned());
            let Some(dir) = dir else { continue };
            match open_no_follow(dir, &components) {
                Ok(Some(file)) => {
                    let path = components
                        .iter()
                        .fold(root.clone(), |path, part| path.join(part));
                    return self.finish(request, path, file.into_std(), &deny);
                }
                Ok(None) => {}
                Err(Refusal::Link) => {
                    return Err(deny(
                        "it is a link, and ArcForge does not follow links to the files an archive needs; choose the file itself".into(),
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
        Err(ArchiveError::MissingSidecar {
            kind: request.kind.label(),
            reference: display,
            searched,
        })
    }

    fn finish(
        &self,
        request: &SidecarRequest<'_>,
        path: PathBuf,
        file: std::fs::File,
        deny: &dyn Fn(String, bool) -> ArchiveError,
    ) -> Result<ResolvedSidecar, ArchiveError> {
        if !file.metadata()?.is_file() {
            return Err(deny("it is not a regular file".into(), false));
        }
        let key = FileKey::of(&file)?;
        if request.chain.contains(&key) {
            return Err(deny(
                "it is a file the archive was already read from, which would make a cycle".into(),
                false,
            ));
        }
        if request.expect.is_some_and(|expected| expected != key) {
            return Err(ArchiveError::SourceChanged);
        }
        let slot = self.take_slot()?;
        let source = HostFile::from_open(path.clone(), file, Some(slot))?;
        Ok(ResolvedSidecar {
            path,
            key,
            source: Arc::new(source),
        })
    }

    fn take_slot(&self) -> Result<HandleSlot, ArchiveError> {
        let max = self.policy.max_open_handles;
        self.open
            .try_update(Ordering::AcqRel, Ordering::Acquire, |open| {
                (open < max).then_some(open + 1)
            })
            .map_err(|_| {
                ArchiveError::LimitExceeded(format!("more than {max} sidecar files open at once"))
            })?;
        Ok(HandleSlot(Arc::clone(&self.open)))
    }
}

enum Refusal {
    Link,
    NotFile,
    Io(io::Error),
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
    match parent.open_with(last, &options) {
        Ok(file) => {
            let metadata = file.metadata().map_err(Refusal::Io)?;
            if metadata.is_symlink() {
                Err(Refusal::Link)
            } else if !metadata.is_file() {
                Err(Refusal::NotFile)
            } else {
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
    }
}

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
