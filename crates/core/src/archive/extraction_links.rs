//! Links, hard links and file copies in extraction.
//!
//! A symbolic link is created only when its target, read as a path from the
//! folder that holds the link, stays inside the destination: it may start
//! with `..` components, no more than there are folders above the link,
//! and then has names only. A `..` after a name is refused, because that
//! name may itself be a link that moves the path elsewhere first. The target
//! is written as checked and never followed.
//!
//! No entry is ever written through a link this extraction created. The
//! plan refuses any path below another entry's path unless that entry is a
//! folder, every folder is opened without following links, and every output
//! is created exclusively or renamed over the old name. Links, hard links
//! and copies are also created after the regular files: after the whole
//! tree, or with Keep metadata, after the other files of the folder that
//! holds them and before its metadata is restored.
//!
//! A hard link or copy whose source this extraction wrote is made from that
//! file, after checking that its name still holds the file written. A hard
//! link the file system refuses becomes a copy, with a warning. Without a
//! written source, the provider reads the source's data from the archive:
//! for the first of the links to one file the extraction leaves out, which
//! then stands in as the file for the others, so its data is decoded once.
//! That link is read where its file is in the archive ([`read_places`]),
//! so a compressed TAR or a solid archive is still decoded in one pass.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Read as _};

use cap_std::fs::{Dir, File};

use super::super::native_names::native;
#[cfg(unix)]
use super::super::stamp::Facts;
use super::{
    ArchiveEntry, ArchiveError, ArchiveSnapshot, EntryId, EntryKind, EntryLink, EntryStream,
    ExtractionPlan, FileData, ModifiedTime, NameRules, Output, PendingDirectory,
    PlannedExtractionEntry, Quoted, SkipReason, SkippedOutput, conflict_error, guard_source, join,
    open_output_directory, open_path, portable_collision_key, probe, publish_progress,
    reserved_device_name, split_path,
};
use super::{ConflictChoice, Decision, ExtractionPhase, ReplacedOutput};

/// Folders whose metadata may wait for a hard link or copy whose source is
/// written later, each holding a directory handle. Past this many, the
/// hard link or copy is written at once from the archive.
const WAITING_FOLDERS: usize = 32;

/// Why a symbolic link is not created. Creating an archive asks the same
/// question of a link on disk ([`super::super::inputs`]).
#[derive(Debug, Eq, PartialEq)]
pub(in crate::archive) enum Refusal {
    /// Absolute, or leads out of the destination.
    Outside,
    /// A `..` after a folder name, which another link could move elsewhere.
    AfterName,
    /// Not a target ArcForge writes safely; the text says why.
    Unsupported(&'static str),
}

const AFTER_NAME: &str =
    "a `..` after a folder name could leave the destination through another link";

impl Refusal {
    pub(super) fn skip_reason(&self) -> SkipReason {
        match self {
            Self::Outside => SkipReason::LinkTargetOutside,
            Self::AfterName | Self::Unsupported(_) => SkipReason::LinkTargetUnsupported,
        }
    }

    fn reason(&self) -> Option<&'static str> {
        match self {
            Self::Outside => None,
            Self::AfterName => Some(AFTER_NAME),
            Self::Unsupported(reason) => Some(reason),
        }
    }

    pub(super) fn sentence(&self, path: &str, target: Option<&str>) -> String {
        match (self, target) {
            (Self::Outside, Some(target)) => format!(
                "Did not create the link {path:?}: its target {target:?} is outside the destination."
            ),
            (Self::Outside, None) => {
                format!("Did not create the link {path:?}: its target is outside the destination.")
            }
            (refusal, Some(target)) => format!(
                "Did not create the link {path:?} to {target:?}: {}.",
                refusal.reason().unwrap_or_default()
            ),
            (refusal, None) => format!(
                "Did not create the link {path:?}: {}.",
                refusal.reason().unwrap_or_default()
            ),
        }
    }
}

const TOO_LONG: &str = "the target is longer than an extracted path may be";

/// A link target checked to stay inside the destination.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::archive) struct Target {
    /// Leading `..` components.
    up: usize,
    names: Vec<String>,
}

impl Target {
    /// Check `text`, a target with `/` between its components, for a link
    /// `depth` folders below the destination.
    pub(in crate::archive) fn check(
        text: &str,
        depth: usize,
        max_bytes: usize,
    ) -> Result<Self, Refusal> {
        if text.is_empty() {
            return Err(Refusal::Unsupported("the target is empty"));
        }
        // Where the target leads comes first, so that a target out of the
        // destination is refused as that, whatever its names are.
        if text.starts_with('/') {
            return Err(Refusal::Outside);
        }
        // A drive (`C:`) names a place outside any destination.
        let first = text.split('/').next().unwrap_or_default();
        if first.len() == 2 && first.ends_with(':') && first.as_bytes()[0].is_ascii_alphabetic() {
            return Err(Refusal::Outside);
        }
        let up = text
            .split('/')
            .filter(|component| !matches!(*component, "" | "."))
            .take_while(|component| *component == "..")
            .count();
        if up > depth {
            return Err(Refusal::Outside);
        }
        if text.len() > max_bytes {
            return Err(Refusal::Unsupported(TOO_LONG));
        }
        // `C:name` starts at the current folder of a drive on Windows. It is an
        // ordinary name elsewhere, as in the path of an entry.
        if cfg!(windows) && matches!(text.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', ..]) {
            return Err(Refusal::Unsupported(
                "the target starts with a drive letter",
            ));
        }
        // Another program may print the target, so a control character in it
        // is refused on every system. The rest are names on macOS and Linux.
        let reserved =
            |c| cfg!(windows) && matches!(c, '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*');
        if text.chars().any(|c| c.is_control() || reserved(c)) {
            return Err(Refusal::Unsupported(
                "the target has characters that are not portable in a path",
            ));
        }
        let mut target = Self {
            up: 0,
            names: Vec::new(),
        };
        for component in text.split('/') {
            match component {
                "" | "." => {}
                ".." if target.names.is_empty() => target.up += 1,
                ".." => return Err(Refusal::AfterName),
                name => {
                    let windows = name.ends_with(['.', ' ']) || reserved_device_name(name);
                    if name.len() > 255 || (cfg!(windows) && windows) {
                        return Err(Refusal::Unsupported(
                            "the target has a name that is not portable",
                        ));
                    }
                    target.names.push(name.to_owned());
                }
            }
        }
        debug_assert!(target.up <= depth);
        Ok(target)
    }

    /// Whether the target is the folder that holds the link or one above
    /// it: `.` or `..` components only.
    pub(super) fn is_ancestor(&self) -> bool {
        self.names.is_empty()
    }

    /// The target as written, with `separator` between its components.
    pub(super) fn render(&self, separator: char) -> String {
        let mut parts: Vec<&str> = vec![".."; self.up];
        parts.extend(self.names.iter().map(String::as_str));
        if parts.is_empty() {
            ".".to_owned()
        } else {
            parts.join(&separator.to_string())
        }
    }

    /// The planned path the target names, for a link in folder `parent`.
    pub(in crate::archive) fn resolve(&self, parent: &str) -> String {
        let mut components: Vec<&str> = parent.split('/').filter(|c| !c.is_empty()).collect();
        components.truncate(components.len().saturating_sub(self.up));
        components.extend(self.names.iter().map(String::as_str));
        components.join("/")
    }
}

/// The target of a link that leads to `path` below the top folder of the archive.
/// The link is in the folder `archived` there, and is written to the folder
/// `written`. `None` when the output does not have the place: a layout left out
/// the folders above the link, and the target is not below them.
fn from_top(path: &str, archived: &str, written: &str) -> Option<String> {
    let parts = |path| -> Vec<&str> {
        str::split(path, '/')
            .filter(|part| !matches!(*part, "" | "."))
            .collect()
    };
    let (path, archived, written) = (parts(path), parts(archived), parts(written));
    // The folders that both paths end with are the same ones. What is before
    // them says where the top folder is now.
    let same = (archived.iter().rev().zip(written.iter().rev()))
        .take_while(|(archived, written)| archived == written)
        .count();
    let (before, now) = (
        &archived[..archived.len() - same],
        &written[..written.len() - same],
    );
    let renamed = before.len() == now.len() && before.first() == now.first();
    let target: Vec<&str> = if renamed {
        path
    } else {
        [now, path.strip_prefix(before)?].concat()
    };
    let shared = (target.iter().zip(&written))
        .take_while(|(target, folder)| target == folder && **target != "..")
        .count();
    let mut link = vec![".."; written.len() - shared];
    link.extend(&target[shared..]);
    Some(if link.is_empty() {
        ".".to_owned()
    } else {
        link.join("/")
    })
}

/// Create a symbolic link to `target` named `name` in `directory`. Windows
/// has file and folder links; `folder` chooses.
pub(super) fn create_symlink(
    directory: &Dir,
    name: &str,
    target: &Target,
    folder: bool,
) -> io::Result<()> {
    #[cfg(unix)]
    {
        let _ = folder;
        directory.symlink(target.render('/'), native(name))
    }
    #[cfg(windows)]
    {
        let text = target.render('\\');
        if folder {
            directory.symlink_dir(text, name)
        } else {
            directory.symlink_file(text, name)
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (directory, name, target, folder);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this system has no symbolic links",
        ))
    }
}

/// Why the system did not create a link, as a phrase.
pub(super) fn refusal_text(error: &io::Error) -> String {
    // ERROR_PRIVILEGE_NOT_HELD
    #[cfg(windows)]
    if error.raw_os_error() == Some(1314) {
        return "Windows creates symbolic links only in Developer Mode or for an account \
                with the Create symbolic links privilege"
            .to_owned();
    }
    error.to_string()
}

/// Whether a link to `target` from folder `parent` is a folder link, which
/// matters on Windows: what the target is in this extraction, else in the
/// archive, else what the archive records for the link, else a junction is
/// a folder link and anything else a file link.
pub(super) fn link_is_folder(
    target_path: &str,
    planned: impl FnOnce(&str) -> Option<bool>,
    archived: impl FnOnce(&str) -> Option<bool>,
    recorded: Option<bool>,
    junction: bool,
) -> bool {
    planned(target_path)
        .or_else(|| archived(target_path))
        .or(recorded)
        .unwrap_or(junction)
}

/// A file or folder this extraction wrote, to know it again although it was
/// closed: see [`Facts`].
#[derive(Clone, Copy, Debug)]
pub(super) struct Identity {
    #[cfg(unix)]
    inode: u64,
    #[cfg(unix)]
    facts: Facts,
    #[cfg(windows)]
    id: arcforge_platform_fs::FileIdentity,
}

impl PartialEq for Identity {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(unix)]
        return self.inode == other.inode && self.facts.volume() == other.facts.volume()
            // A link to it and its metadata came after it was written.
            || self.facts.may_be_touched(&other.facts);
        #[cfg(windows)]
        return self.id == other.id;
        #[cfg(not(any(unix, windows)))]
        return false;
    }
}

impl Identity {
    #[cfg(unix)]
    pub(super) fn from_metadata(metadata: &cap_std::fs::Metadata) -> Self {
        use cap_std::fs::MetadataExt as _;
        Self {
            inode: super::super::stamp::inode(metadata.ino()),
            facts: Facts::of(metadata),
        }
    }

    /// The identity of an open file. On Windows the handle needs read
    /// attributes access.
    pub(super) fn of(file: &File) -> io::Result<Self> {
        #[cfg(unix)]
        {
            Ok(Self::from_metadata(&file.metadata()?))
        }
        #[cfg(windows)]
        {
            Ok(Self {
                id: arcforge_platform_fs::input_file_identity(&file.try_clone()?.into_std())?,
            })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = file;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "file identities are not available",
            ))
        }
    }

    /// Check that `name` in `directory` is still this file, without
    /// following a link.
    pub(super) fn check_named(self, directory: &Dir, name: &str) -> io::Result<()> {
        #[cfg(unix)]
        let matches = {
            let named = directory.symlink_metadata(native(name))?;
            named.is_file() && Self::from_metadata(&named) == self
        };
        #[cfg(not(unix))]
        let matches = {
            use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt as _};
            let mut options = cap_std::fs::OpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            #[cfg(windows)]
            {
                use cap_std::fs::OpenOptionsExt as _;
                const FILE_READ_ATTRIBUTES: u32 = 0x0080;
                options.access_mode(FILE_READ_ATTRIBUTES);
            }
            let named = directory.open_with(native(name), &options)?;
            named.metadata()?.is_file() && Self::of(&named)? == self
        };
        if matches {
            Ok(())
        } else {
            Err(io::Error::other("another object now has its name"))
        }
    }

    /// Open `name` in `directory` for reading, without following a link,
    /// and check that the opened file is this one.
    pub(super) fn open_named(self, directory: &Dir, name: &str) -> io::Result<File> {
        use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt as _};
        let mut options = cap_std::fs::OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No);
        let file = directory.open_with(native(name), &options)?;
        if file.metadata()?.is_file() && Self::of(&file)? == self {
            Ok(file)
        } else {
            Err(io::Error::other("another object now has its name"))
        }
    }
}

/// A file this extraction wrote that a hard link or copy may name.
#[derive(Clone, Debug)]
struct WrittenFile {
    parent: String,
    name: String,
    identity: Identity,
    /// Its CRC32 was verified when it was written.
    verified: bool,
}

/// A symbolic link, hard link or copy waiting for the regular files.
pub(super) struct Deferred<'p> {
    entry: &'p PlannedExtractionEntry,
    /// The actual path of the folder that holds it, already placed.
    parent_actual: String,
    kind: DeferredKind,
}

enum DeferredKind {
    Symbolic {
        target: Target,
        text: String,
        folder: bool,
        /// The target in the archive starts at the top of its file system.
        from_the_top: bool,
    },
    Reference {
        hard: bool,
        /// The entry it names, then the entry that one names, and so on.
        chain: Vec<EntryId>,
    },
}

/// The links and file references of one extraction.
pub(super) struct Links<'p> {
    /// Waiting items by plan order.
    deferred: BTreeMap<usize, Deferred<'p>>,
    /// Waiting items by the planned folder that holds them.
    by_folder: HashMap<&'p str, Vec<usize>>,
    /// For each hard link or copy whose source is planned, its chain.
    references: HashMap<EntryId, (bool, Vec<EntryId>)>,
    /// Planned entries a hard link or copy may take its data from.
    sources: HashSet<EntryId>,
    /// Those of them that are written.
    written: HashMap<EntryId, WrittenFile>,
    /// Those of them that are done, written or not.
    finished: HashSet<EntryId>,
    /// Those of them written without an identity to link or copy from.
    unidentified: HashSet<EntryId>,
    /// Planned outputs by the destination's key: whether each is a folder,
    /// and its entry.
    outputs: HashMap<String, (bool, Option<EntryId>)>,
    rules: NameRules,
    /// The new paths of outputs that do not have the archive's name.
    changed: HashMap<&'p str, &'p str>,
    /// The folders among all of those, also where a file has the name.
    changed_folders: HashMap<&'p str, &'p str>,
    /// Archive paths by portable key: whether each is a folder. Built on
    /// first use.
    archived: Option<HashMap<String, bool>>,
    /// Folders whose metadata waits for a hard link or copy inside.
    pub(super) waiting: Vec<PendingDirectory<'p>>,
}

/// The entries a hard link or copy names, nearest first.
fn chain(snapshot: &ArchiveSnapshot, entry: &ArchiveEntry) -> Vec<EntryId> {
    let mut chain = Vec::new();
    let mut link = entry.link.as_ref();
    // Every step names a different entry, so the walk is bounded.
    while let Some(EntryLink::HardLink { source } | EntryLink::Copy { source }) = link {
        if chain.len() >= snapshot.entries.len() || chain.contains(source) {
            break;
        }
        chain.push(*source);
        link = snapshot.entry(*source).and_then(|next| next.link.as_ref());
    }
    chain
}

/// For each planned hard link or copy whose file the extraction leaves
/// out, that file: its data is read for the link, where the file is in the
/// archive. An extraction that reads entries in the order of these places
/// decodes a compressed TAR or a solid archive once, wherever its links are
/// stored.
pub(super) fn read_places(
    entries: &[PlannedExtractionEntry],
    snapshot: &ArchiveSnapshot,
) -> HashMap<EntryId, EntryId> {
    let planned: HashSet<EntryId> = entries.iter().map(|entry| entry.entry_id).collect();
    entries
        .iter()
        .filter_map(|planned_entry| {
            let entry = snapshot.entry(planned_entry.entry_id)?;
            if !matches!(
                entry.link,
                Some(EntryLink::HardLink { .. } | EntryLink::Copy { .. })
            ) {
                return None;
            }
            let chain = chain(snapshot, entry);
            if chain.iter().any(|id| planned.contains(id)) {
                return None;
            }
            Some((entry.id, *chain.last()?))
        })
        .collect()
}

impl<'p> Links<'p> {
    pub(super) fn new(plan: &'p ExtractionPlan, snapshot: &ArchiveSnapshot) -> Self {
        let planned: HashSet<EntryId> = plan.entries.iter().map(|entry| entry.entry_id).collect();
        let mut references = HashMap::new();
        let mut sources = HashSet::new();
        let mut symbolic = false;
        // The first link to each file the extraction leaves out.
        let mut stand_ins: HashMap<EntryId, EntryId> = HashMap::new();
        for planned_entry in &plan.entries {
            let Some(entry) = snapshot.entry(planned_entry.entry_id) else {
                continue;
            };
            match &entry.link {
                Some(EntryLink::Symbolic { .. }) => symbolic = true,
                Some(EntryLink::HardLink { .. } | EntryLink::Copy { .. }) => {
                    let mut chain = chain(snapshot, entry);
                    let hard = matches!(entry.link, Some(EntryLink::HardLink { .. }));
                    if chain.iter().any(|id| planned.contains(id)) {
                        sources.extend(chain.iter().filter(|id| planned.contains(id)));
                        references.insert(entry.id, (hard, chain));
                    } else if let Some(&file) = chain.last() {
                        // The file is left out: the first link to it is read
                        // from the archive and the others are made from it.
                        match stand_ins.get(&file) {
                            Some(&first) => {
                                sources.insert(first);
                                chain.insert(0, first);
                                references.insert(entry.id, (hard, chain));
                            }
                            None => {
                                stand_ins.insert(file, entry.id);
                            }
                        }
                    }
                }
                None => {}
            }
        }
        let outputs = if symbolic {
            plan.outputs
                .iter()
                .map(|node| (plan.rules.key(&node.path), (node.directory, node.entry)))
                .collect()
        } else {
            HashMap::new()
        };
        // A link to a path that two entries have leads to the one that kept
        // its name. Only a folder has something in it, so a link into one
        // of that name follows the folder.
        let kept: HashSet<&str> = if plan.changed_names.is_empty() {
            HashSet::new()
        } else {
            plan.outputs.iter().map(|node| &*node.path).collect()
        };
        let changed = plan
            .changed_names
            .iter()
            .filter(|name| !kept.contains(&*name.path))
            .map(|name| (&*name.path, &*name.written))
            .collect();
        let changed_folders = plan
            .changed_names
            .iter()
            .filter(|name| name.directory)
            .map(|name| (&*name.path, &*name.written))
            .collect();
        Self {
            deferred: BTreeMap::new(),
            by_folder: HashMap::new(),
            references,
            sources,
            written: HashMap::new(),
            finished: HashSet::new(),
            unidentified: HashSet::new(),
            outputs,
            rules: plan.rules,
            changed,
            changed_folders,
            archived: None,
            waiting: Vec::new(),
        }
    }

    /// Whether the main loop leaves `entry` for later: a symbolic link, or
    /// a hard link or copy whose source this extraction also writes.
    pub(super) fn defers(&self, entry: &ArchiveEntry) -> bool {
        entry.kind == EntryKind::Symlink || self.references.contains_key(&entry.id)
    }

    /// Whether a hard link or copy may name the file written for `id`.
    pub(super) fn is_source(&self, id: EntryId) -> bool {
        self.sources.contains(&id)
    }

    pub(super) fn finish(&mut self, id: EntryId) {
        if self.sources.contains(&id) {
            self.finished.insert(id);
        }
    }

    pub(super) fn record(
        &mut self,
        id: EntryId,
        parent: &str,
        name: &str,
        file: &File,
        verified: bool,
    ) -> io::Result<()> {
        let identity = Identity::of(file).inspect_err(|_| {
            self.unidentified.insert(id);
        })?;
        self.written.insert(
            id,
            WrittenFile {
                parent: parent.to_owned(),
                name: name.to_owned(),
                identity,
                verified,
            },
        );
        Ok(())
    }

    fn push(&mut self, item: Deferred<'p>, sequence: usize) {
        let (parent, _) = split_path(&item.entry.path);
        self.by_folder.entry(parent).or_default().push(sequence);
        self.deferred.insert(sequence, item);
    }

    /// Where the target `path` of a link was written, when that is not the
    /// path that the link names. Both are below the destination.
    fn changed_target(&self, path: &str) -> Option<String> {
        if self.changed.is_empty() && self.changed_folders.is_empty() {
            return None;
        }
        let inside = |(end, _)| {
            let written = self.changed_folders.get(&path[..end])?;
            Some(format!("{written}{}", &path[end..]))
        };
        let changed = self.changed.get(path).map(|&written| written.to_owned());
        changed
            .or_else(|| path.rmatch_indices('/').find_map(inside))
            .filter(|written| self.rules.key(written) != self.rules.key(path))
    }

    /// Whether `item` can be written now, or whether its source is still to
    /// come.
    fn ready(&self, item: &Deferred<'_>) -> bool {
        match &item.kind {
            DeferredKind::Symbolic { .. } => true,
            DeferredKind::Reference { chain, .. } => {
                chain.iter().any(|id| self.written.contains_key(id))
                    || !chain
                        .iter()
                        .any(|id| self.sources.contains(id) && !self.finished.contains(id))
            }
        }
    }

    /// The first written file in `chain`.
    fn written_source(&self, chain: &[EntryId]) -> Option<(EntryId, WrittenFile)> {
        chain
            .iter()
            .find_map(|id| Some((*id, self.written.get(id)?.clone())))
    }

    fn folder_target(
        &mut self,
        snapshot: &ArchiveSnapshot,
        path: &str,
        recorded: Option<bool>,
        junction: bool,
    ) -> bool {
        let key = portable_collision_key(path);
        let planned = |_: &str| {
            let (directory, entry) = *self.outputs.get(&self.rules.key(path))?;
            if directory {
                return Some(true);
            }
            // A link to a link takes what the archive records for it.
            match entry.and_then(|id| snapshot.entry(id)) {
                Some(ArchiveEntry {
                    link: Some(EntryLink::Symbolic { directory, .. }),
                    ..
                }) => *directory,
                _ => Some(false),
            }
        };
        let planned = planned(path);
        if planned.is_some() {
            return link_is_folder(path, |_| planned, |_| None, recorded, junction);
        }
        let archived = self.archived.get_or_insert_with(|| {
            let mut paths = HashMap::new();
            for entry in &snapshot.entries {
                let name = entry.name.display.trim_end_matches('/');
                let mut prefix = String::new();
                let components: Vec<&str> = name.split('/').collect();
                for (index, component) in components.iter().enumerate() {
                    if !prefix.is_empty() {
                        prefix.push('/');
                    }
                    prefix.push_str(component);
                    let folder = index + 1 < components.len() || entry.kind == EntryKind::Directory;
                    paths
                        .entry(portable_collision_key(&prefix))
                        .and_modify(|known: &mut bool| *known |= folder)
                        .or_insert(folder);
                }
            }
            paths
        });
        link_is_folder(
            path,
            |_| None,
            |_| archived.get(&key).copied(),
            recorded,
            junction,
        )
    }
}

/// Where a link was placed.
pub(super) enum Placed {
    Created {
        name: String,
        how: LinkHow,
    },
    Skipped(SkipReason),
    /// The system refused to create it.
    Failed(io::Error),
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum LinkHow {
    New,
    KeepBoth,
    Replace,
}

/// A writer that keeps at most `limit` bytes.
struct Limited {
    bytes: Vec<u8>,
    limit: usize,
}

impl io::Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.bytes.len().saturating_add(bytes.len()) > self.limit {
            return Err(io::Error::other(
                "the link target is longer than its recorded size",
            ));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Copy `size` bytes of a written file into `sink`, calling `step` with
/// each chunk's length. Returns the data's CRC32.
pub(super) fn copy_written(
    source: &mut File,
    sink: &mut dyn io::Write,
    size: u64,
    mut step: impl FnMut(u64) -> Result<(), ArchiveError>,
) -> Result<u32, ArchiveError> {
    let mut hasher = crc32fast::Hasher::new();
    let mut buffer = vec![0; 256 * 1024];
    let mut copied = 0u64;
    loop {
        let read = source.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        copied = copied.saturating_add(read as u64);
        if copied > size {
            return Err(ArchiveError::DestinationChanged);
        }
        hasher.update(&buffer[..read]);
        sink.write_all(&buffer[..read])?;
        step(read as u64)?;
    }
    if copied != size {
        return Err(ArchiveError::DestinationChanged);
    }
    Ok(hasher.finalize())
}

/// A refused target and its text, when it is text.
struct RefusedTarget {
    refusal: Refusal,
    text: Option<String>,
}

impl<'p> Output<'_, 'p> {
    /// Leave a link or a hard link or copy for later, after placing the
    /// folder that holds it. A symbolic link whose target is refused is
    /// reported at once.
    pub(super) fn defer(
        &mut self,
        stream: &mut dyn EntryStream,
        entry: &'p PlannedExtractionEntry,
        anchored: Option<&PendingDirectory<'_>>,
        sequence: usize,
    ) -> Result<(), ArchiveError> {
        let snapshot = self.snapshot;
        let archived = snapshot
            .entry(entry.entry_id)
            .ok_or(ArchiveError::EntryNotFound(entry.entry_id))?;
        let (parent, name) = split_path(&entry.path);
        let Some(parent_actual) =
            self.placer
                .directory(self.root, parent, anchored, self.report, self.marker)?
        else {
            self.report.skipped.push(SkippedOutput {
                entry_id: Some(entry.entry_id),
                path: entry.path.clone(),
                reason: SkipReason::InSkippedFolder,
            });
            self.report.completed_entries.push(entry.entry_id);
            self.links.finish(entry.entry_id);
            return Ok(());
        };
        let kind = if let Some(EntryLink::Symbolic {
            target,
            directory,
            junction,
        }) = &archived.link
        {
            let before = stream.totals().bytes_written;
            let text = match target {
                Some(text) => Ok(text.clone()),
                None => match self.read_target(stream, archived) {
                    Ok(text) => text,
                    Err(error) if self.goes_on_after(stream, &error) => {
                        let path = join(&parent_actual, name);
                        self.left_out(stream, (entry.entry_id, path), before, &error);
                        self.done_without(entry);
                        self.links.finish(entry.entry_id);
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                },
            };
            let depth = parent.split('/').filter(|c| !c.is_empty()).count();
            let mut from_the_top = false;
            let text = text.map(|text| {
                let path = snapshot.session.target_from_top(&text);
                let (archived, _) = split_path(&archived.name.display);
                match path.and_then(|path| from_top(path, archived, parent)) {
                    Some(relative) => {
                        from_the_top = true;
                        relative
                    }
                    None => text,
                }
            });
            let checked = text.and_then(|text| {
                match Target::check(&text, depth, self.limits.max_path_bytes) {
                    Ok(target) => Ok((target, text)),
                    Err(refusal) => Err(RefusedTarget {
                        refusal,
                        text: Some(text),
                    }),
                }
            });
            match checked {
                Ok((target, text)) => {
                    let (archive_parent, _) = split_path(&archived.name.display);
                    if let Some(written) =
                        self.links.changed_target(&target.resolve(archive_parent))
                    {
                        self.report.warnings.push(format!(
                            "The link {} leads to {}, which was written as {}.",
                            Quoted(&entry.path),
                            Quoted(&text),
                            Quoted(&written)
                        ));
                    }
                    // A target with no names is a folder that holds the link.
                    let folder = target.names.is_empty()
                        || self.links.folder_target(
                            snapshot,
                            &target.resolve(parent),
                            *directory,
                            *junction,
                        );
                    DeferredKind::Symbolic {
                        target,
                        text,
                        folder,
                        from_the_top,
                    }
                }
                Err(RefusedTarget { refusal, text }) => {
                    let path = join(&parent_actual, name);
                    self.report
                        .warnings
                        .push(refusal.sentence(&path, text.as_deref()));
                    self.report.skipped.push(SkippedOutput {
                        entry_id: Some(entry.entry_id),
                        path,
                        reason: refusal.skip_reason(),
                    });
                    self.report.completed_entries.push(entry.entry_id);
                    return Ok(());
                }
            }
        } else {
            let (hard, chain) = self
                .links
                .references
                .get(&entry.entry_id)
                .cloned()
                .ok_or_else(|| {
                    ArchiveError::Unsupported(format!("entry {} is not a link", entry.entry_id))
                })?;
            DeferredKind::Reference { hard, chain }
        };
        self.links.push(
            Deferred {
                entry,
                parent_actual,
                kind,
            },
            sequence,
        );
        Ok(())
    }

    /// Read a link target stored as the entry's data, as in ZIP and RAR 4.
    fn read_target(
        &mut self,
        stream: &mut dyn EntryStream,
        archived: &ArchiveEntry,
    ) -> Result<Result<String, RefusedTarget>, ArchiveError> {
        let limit = self.limits.max_path_bytes;
        if archived.recorded_size().unwrap_or(archived.size) > limit as u64 {
            return Ok(Err(RefusedTarget {
                refusal: Refusal::Unsupported(TOO_LONG),
                text: None,
            }));
        }
        let mut sink = Limited {
            bytes: Vec::new(),
            limit,
        };
        let read = stream.verify_entry(archived.id, &mut sink, &mut |_| {})?;
        self.crc32_verified &= read.crc32_verified;
        // The stream counts these bytes as written; no file holds them.
        self.link_bytes = self.link_bytes.saturating_add(read.bytes_written);
        Ok(
            String::from_utf8(sink.bytes).map_err(|error| RefusedTarget {
                refusal: Refusal::Unsupported("the target is not UTF-8 text"),
                text: Some(String::from_utf8_lossy(error.as_bytes()).into_owned()),
            }),
        )
    }

    /// Write the links and references that wait in `folder`, the innermost
    /// pending folder, before its metadata is restored. A hard link or copy
    /// whose source comes later keeps the folder waiting, up to
    /// [`WAITING_FOLDERS`] folders. Returns whether the folder waits.
    fn write_folder_links(
        &mut self,
        stream: &mut dyn EntryStream,
        folder: &PendingDirectory<'p>,
    ) -> Result<bool, ArchiveError> {
        let Some(sequences) = self.links.by_folder.remove(folder.planned) else {
            return Ok(false);
        };
        let can_wait = self.links.waiting.len() < WAITING_FOLDERS;
        let mut kept = Vec::new();
        for sequence in sequences {
            let Some(item) = self.links.deferred.remove(&sequence) else {
                continue;
            };
            if can_wait && !self.links.ready(&item) {
                self.links.deferred.insert(sequence, item);
                kept.push(sequence);
                continue;
            }
            self.write_deferred(stream, item, Some(folder))?;
        }
        let wait = !kept.is_empty();
        if wait {
            self.links.by_folder.insert(folder.planned, kept);
        }
        Ok(wait)
    }

    /// Finish the pending folders that `next_path` leaves: write the links
    /// and references in each, then restore its metadata, or let it wait.
    pub(super) fn leave_directories(
        &mut self,
        stream: &mut dyn EntryStream,
        pending: &mut Vec<PendingDirectory<'p>>,
        next_path: &str,
        verify_root: &dyn Fn() -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        while let Some(folder) = pending.last() {
            if next_path
                .strip_prefix(folder.planned)
                .is_some_and(|suffix| suffix.starts_with('/'))
            {
                break;
            }
            self.check()?;
            verify_root()?;
            let wait = self.write_folder_links(stream, folder)?;
            let folder = pending.pop().expect("a folder was checked above");
            if wait {
                self.links.waiting.push(folder);
            } else {
                folder.verify(self.root)?;
                folder
                    .metadata
                    .restore_directory(&folder.directory, &folder.actual)
                    .report(self.report);
            }
        }
        Ok(())
    }

    /// Write every link and reference still waiting, in plan order, once
    /// the regular files are all written. A folder still pending keeps its
    /// metadata until after this.
    pub(super) fn write_remaining_links(
        &mut self,
        stream: &mut dyn EntryStream,
        pending: &[PendingDirectory<'p>],
    ) -> Result<(), ArchiveError> {
        while let Some((_, item)) = self.links.deferred.pop_first() {
            self.check()?;
            let (parent, _) = split_path(&item.entry.path);
            let waiting = std::mem::take(&mut self.links.waiting);
            // Write through the handle of the folder that holds it, when
            // that folder is one this extraction pinned.
            let anchored = pending
                .iter()
                .chain(waiting.iter())
                .find(|folder| folder.planned == parent);
            let result = self.write_deferred(stream, item, anchored);
            self.links.waiting = waiting;
            result?;
        }
        self.links.by_folder.clear();
        Ok(())
    }

    fn write_deferred(
        &mut self,
        stream: &mut dyn EntryStream,
        item: Deferred<'p>,
        anchored: Option<&PendingDirectory<'_>>,
    ) -> Result<(), ArchiveError> {
        self.check()?;
        let Deferred {
            entry,
            parent_actual,
            kind,
        } = item;
        publish_progress(
            self.progress,
            self.plan,
            self.report,
            ExtractionPhase::Extracting,
            Some(entry.entry_id),
        );
        match kind {
            DeferredKind::Symbolic {
                target,
                text,
                folder,
                from_the_top,
            } => {
                let created = self.report.links_created;
                self.write_symlink(entry, &parent_actual, (&target, &text), folder, anchored)?;
                if from_the_top {
                    self.report.relative_links += self.report.links_created - created;
                }
            }
            DeferredKind::Reference { hard, chain } => {
                self.write_reference(stream, entry, &parent_actual, hard, &chain, anchored)?;
            }
        }
        self.links.finish(entry.entry_id);
        publish_progress(
            self.progress,
            self.plan,
            self.report,
            ExtractionPhase::Extracting,
            None,
        );
        Ok(())
    }

    fn write_symlink(
        &mut self,
        entry: &PlannedExtractionEntry,
        parent_actual: &str,
        (target, text): (&Target, &str),
        folder: bool,
        anchored: Option<&PendingDirectory<'_>>,
    ) -> Result<(), ArchiveError> {
        let (_, name) = split_path(&entry.path);
        let time = self.entry_time(entry.entry_id);
        let directory = open_output_directory(self.root, parent_actual, anchored)?;
        let placed = self.place_link(
            &directory,
            parent_actual,
            (name, &entry.path),
            time,
            |directory, name| create_symlink(directory, name, target, folder),
        )?;
        if let Some(error) = self.report_link(entry, (parent_actual, name), placed) {
            let path = join(parent_actual, name);
            self.report.warnings.push(format!(
                "Could not create the link {path:?} to {text:?}: {}. Nothing was written in its place.",
                refusal_text(&error)
            ));
            self.report.skipped.push(SkippedOutput {
                entry_id: Some(entry.entry_id),
                path,
                reason: SkipReason::LinkNotCreated,
            });
            self.report.completed_entries.push(entry.entry_id);
        }
        Ok(())
    }

    fn write_reference(
        &mut self,
        stream: &mut dyn EntryStream,
        entry: &PlannedExtractionEntry,
        parent_actual: &str,
        hard: bool,
        chain: &[EntryId],
        anchored: Option<&PendingDirectory<'_>>,
    ) -> Result<(), ArchiveError> {
        let id = entry.entry_id;
        let (_, name) = split_path(&entry.path);
        let path = join(parent_actual, name);
        let source = chain
            .first()
            .and_then(|source| self.snapshot.entry(*source))
            .map(|source| source.name.display.clone())
            .unwrap_or_default();
        let Some((_, written)) = self.links.written_source(chain) else {
            // Its data is that of a file which was damaged. A solid archive
            // would be decoded again to find the same damage.
            if let Some(error) = self.damaged.of_link(chain, &source) {
                let given = stream.totals().bytes_written;
                self.left_out(stream, (id, path), given, &error);
                self.done_without(entry);
                return Ok(());
            }
            // The source is not written: the provider reads its data from
            // the archive.
            let reason = if chain.iter().any(|id| self.links.unidentified.contains(id)) {
                "ArcForge could not identify the file it wrote"
            } else if chain
                .iter()
                .any(|id| self.links.sources.contains(id) && !self.links.finished.contains(id))
            {
                // Past the limit of folders that wait for their hard links.
                "this extraction writes that file later"
            } else {
                "this extraction did not write that file"
            };
            if self.write_file(stream, entry, anchored, FileData::Stream)? && hard {
                self.report.warnings.push(format!(
                    "Wrote {path:?} as a copy of {source:?}, not as a hard link: {reason}."
                ));
            }
            return Ok(());
        };
        let source_directory = open_path(self.root, &written.parent)?;
        written
            .identity
            .check_named(&source_directory, &written.name)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        if hard {
            let time = self.entry_time(id);
            let directory = open_output_directory(self.root, parent_actual, anchored)?;
            let placed = self.place_link(
                &directory,
                parent_actual,
                (name, &entry.path),
                time,
                |directory, name| {
                    #[cfg(test)]
                    if super::super::provider::test_file_system::refuses_hard_links() {
                        return Err(io::Error::from_raw_os_error(1));
                    }
                    source_directory.hard_link(native(&written.name), directory, native(name))
                },
            )?;
            if let Placed::Created { name: actual, .. } = &placed {
                // The new name must be the written file, not one swapped in
                // for its source name before the link was made.
                written
                    .identity
                    .check_named(&directory, actual)
                    .map_err(|_| ArchiveError::DestinationChanged)?;
                self.crc32_verified &= written.verified;
                if self.links.is_source(id) {
                    self.links.written.insert(
                        id,
                        WrittenFile {
                            parent: parent_actual.to_owned(),
                            name: actual.clone(),
                            ..written.clone()
                        },
                    );
                }
            }
            let Some(error) = self.report_link(entry, (parent_actual, name), placed) else {
                return Ok(());
            };
            self.report.warnings.push(format!(
                "Wrote {path:?} as a copy of {source:?}: the file system did not create a hard link ({error})."
            ));
        }
        let file = written
            .identity
            .open_named(&source_directory, &written.name)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        // What the archive records for the data is on the file that holds
        // it.
        let root = chain
            .last()
            .and_then(|root| self.snapshot.entry(*root))
            .filter(|root| root.link.is_none());
        let crc32 = root.and_then(ArchiveEntry::recorded_crc32);
        let size = root.map_or(entry.size, |root| root.recorded_size().unwrap_or(root.size));
        self.write_file(
            stream,
            entry,
            anchored,
            FileData::Written {
                file,
                size,
                verified: written.verified,
                crc32,
            },
        )?;
        Ok(())
    }

    fn entry_time(&self, id: EntryId) -> ModifiedTime {
        self.snapshot
            .entry(id)
            .map(|entry| entry.modified_time)
            .unwrap_or_default()
    }

    /// Report a placed link. Returns the error when the system refused to
    /// create it; nothing is reported for it then.
    fn report_link(
        &mut self,
        entry: &PlannedExtractionEntry,
        (parent_actual, name): (&str, &str),
        placed: Placed,
    ) -> Option<io::Error> {
        let id = entry.entry_id;
        match placed {
            Placed::Created { name: written, how } => {
                let written = join(parent_actual, &written);
                self.report.outputs.push(written.clone());
                match how {
                    LinkHow::New => {}
                    LinkHow::KeepBoth => {
                        let place = (parent_actual, name);
                        self.placer.renamed(self.report, entry, place, &written);
                    }
                    LinkHow::Replace => self.report.replaced.push(ReplacedOutput {
                        entry_id: id,
                        path: join(parent_actual, name),
                    }),
                }
                self.report.links_created += 1;
                self.report.completed_entries.push(id);
                None
            }
            Placed::Skipped(reason) => {
                self.report.skipped.push(SkippedOutput {
                    entry_id: Some(id),
                    path: join(parent_actual, name),
                    reason,
                });
                self.report.completed_entries.push(id);
                None
            }
            Placed::Failed(error) => Some(error),
        }
    }

    /// What to do with what exists at `name`, or `None` when nothing does.
    fn decide_link(
        &self,
        choice: ConflictChoice,
        directory: &Dir,
        (name, planned): (&str, &str),
        time: ModifiedTime,
    ) -> Result<Option<Decision>, ArchiveError> {
        let Some(existing) = probe(directory, name)? else {
            return Ok(None);
        };
        let decision = self
            .placer
            .options
            .decide_at(planned, choice, false, &existing, time);
        match &self.placer.source {
            Some(source) => guard_source(decision, directory, name, source).map(Some),
            None => Ok(Some(decision)),
        }
    }

    /// Create a link with `create`, which must fail with `AlreadyExists`
    /// when the name exists, with the choices for what exists that a file
    /// gets.
    fn place_link(
        &mut self,
        directory: &Dir,
        parent_actual: &str,
        (name, planned): (&str, &str),
        time: ModifiedTime,
        create: impl Fn(&Dir, &str) -> io::Result<()>,
    ) -> Result<Placed, ArchiveError> {
        let place = (parent_actual, (name, planned));
        let placed = self.place_link_there(directory, place, time, create)?;
        if let Placed::Created { name, .. } = &placed {
            self.placer.made_at(directory, name);
        }
        Ok(placed)
    }

    fn place_link_there(
        &mut self,
        directory: &Dir,
        (parent_actual, (name, planned)): (&str, (&str, &str)),
        time: ModifiedTime,
        create: impl Fn(&Dir, &str) -> io::Result<()>,
    ) -> Result<Placed, ArchiveError> {
        let mut choice = self.placer.choice(planned, false);
        for _ in 0..4 {
            let Some(decision) = self.decide_link(choice, directory, (name, planned), time)? else {
                match create(directory, name) {
                    Ok(()) => {
                        return Ok(Placed::Created {
                            name: name.to_owned(),
                            how: LinkHow::New,
                        });
                    }
                    // Created by someone else since the check: decide again.
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Ok(Placed::Failed(error)),
                }
            };
            let place = (parent_actual, name, planned);
            if self.placer.meets_another(directory, place, false) {
                choice = self.placer.choice(planned, false);
                continue;
            }
            return match decision {
                Decision::Skip(reason) => Ok(Placed::Skipped(reason)),
                Decision::KeepBoth => {
                    let place = (parent_actual, name, planned);
                    let (written, created) = self.placer.keep_both(place, false, |candidate| {
                        match create(directory, candidate) {
                            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                                Err(error)
                            }
                            other => Ok(other),
                        }
                    })?;
                    Ok(match created {
                        Ok(()) => Placed::Created {
                            name: written,
                            how: LinkHow::KeepBoth,
                        },
                        Err(error) => Placed::Failed(error),
                    })
                }
                Decision::Replace => self.replace_with_link(
                    directory,
                    parent_actual,
                    (name, planned),
                    (choice, time),
                    &create,
                ),
                Decision::Merge | Decision::Blocked(_) => {
                    Err(conflict_error(1, vec![planned.to_owned()]))
                }
            };
        }
        Err(ArchiveError::DestinationChanged)
    }

    /// Create the link under a temporary name and rename it over `name`,
    /// after deciding again with what is there now. What exists is replaced
    /// itself, never followed.
    fn replace_with_link(
        &mut self,
        directory: &Dir,
        parent_actual: &str,
        (name, planned): (&str, &str),
        (choice, time): (ConflictChoice, ModifiedTime),
        create: &dyn Fn(&Dir, &str) -> io::Result<()>,
    ) -> Result<Placed, ArchiveError> {
        // On a Unix volume that keeps no owners no folder protects the link,
        // and it waits under a hidden name beside its own, as on Windows.
        #[cfg(unix)]
        if super::private_stage_volume(directory)? {
            const STAGED: &str = super::stage::LINK;
            let homes = &self.placer.homes;
            let folder = homes.absolute(parent_actual);
            // Review blocks a replacement without a stage, so a missing
            // home means the folder changed since: stop, as for a file.
            let stage = super::PrivateStage::new(directory, &folder, ".arcforge-link-", homes)?;
            let result = (|| {
                if let Err(error) = create(&stage.directory, STAGED) {
                    return Ok(Placed::Failed(error));
                }
                let how = match self.replacing_link(choice, directory, (name, planned), time)? {
                    Ok(how) => how,
                    Err(reason) => return Ok(Placed::Skipped(reason)),
                };
                stage
                    .verify(directory)
                    .map_err(|_| ArchiveError::DestinationChanged)?;
                stage.directory.rename(STAGED, directory, native(name))?;
                Ok(Placed::Created {
                    name: name.to_owned(),
                    how,
                })
            })();
            // Anything left in the private stage is the link made above.
            let _ = stage.directory.remove_file(STAGED);
            stage.finish_cleanup(directory, &mut self.report.warnings);
            return result;
        }
        let temporary = super::random_stage_name(".arcforge-link-", "")?;
        if let Err(error) = create(directory, &temporary) {
            if error.kind() == io::ErrorKind::AlreadyExists {
                return Err(ArchiveError::DestinationChanged);
            }
            return Ok(Placed::Failed(error));
        }
        let result = (|| {
            let how = match self.replacing_link(choice, directory, (name, planned), time)? {
                Ok(how) => how,
                Err(reason) => return Ok(Placed::Skipped(reason)),
            };
            // Windows does not rename a folder link over a file, or
            // anything over a folder link; the old item then stays and
            // the link is reported as not created.
            if let Err(error) = directory.rename(&temporary, directory, native(name)) {
                return Ok(Placed::Failed(error));
            }
            Ok(Placed::Created {
                name: name.to_owned(),
                how,
            })
        })();
        // Unix keeps both names when they are hard links to one file.
        let left = !matches!(result, Ok(Placed::Created { .. }))
            || cfg!(unix) && directory.symlink_metadata(&temporary).is_ok();
        if left
            // A folder link is removed as a folder on Windows.
            && directory
                .remove_file(&temporary)
                .or_else(|_| directory.remove_dir(&temporary))
                .is_err()
        {
            self.report.warnings.push(format!(
                "Could not remove the temporary link {:?}.",
                join(parent_actual, &temporary)
            ));
        }
        result
    }

    /// Decide again just before a link takes `name`: how it does, or why
    /// what is there stays.
    fn replacing_link(
        &self,
        choice: ConflictChoice,
        directory: &Dir,
        (name, planned): (&str, &str),
        time: ModifiedTime,
    ) -> Result<Result<LinkHow, SkipReason>, ArchiveError> {
        match self.decide_link(choice, directory, (name, planned), time)? {
            None => Ok(Ok(LinkHow::New)),
            Some(Decision::Replace) => Ok(Ok(LinkHow::Replace)),
            Some(Decision::Skip(reason)) => Ok(Err(reason)),
            Some(_) => Err(conflict_error(1, vec![planned.to_owned()])),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outside(text: &str, depth: usize) -> bool {
        Target::check(text, depth, 4096) == Err(Refusal::Outside)
    }

    #[test]
    fn targets_stay_inside_the_destination() {
        let rendered = |text: &str, depth| Target::check(text, depth, 4096).map(|t| t.render('/'));
        assert_eq!(rendered("file.txt", 0), Ok("file.txt".into()));
        assert_eq!(rendered("./a//b/./c", 0), Ok("a/b/c".into()));
        assert_eq!(rendered("../c/target.txt", 1), Ok("../c/target.txt".into()));
        assert_eq!(rendered("../..", 2), Ok("../..".into()));
        assert_eq!(rendered(".", 0), Ok(".".into()));
        assert_eq!(
            Target::check("../x", 1, 4096).unwrap().render('\\'),
            "..\\x"
        );
        assert_eq!(
            Target::check("../c/t", 2, 4096).unwrap().resolve("a/b"),
            "a/c/t"
        );
        assert_eq!(Target::check("..", 1, 4096).unwrap().resolve("a"), "");
    }

    #[test]
    fn absolute_and_escaping_targets_are_outside() {
        for (text, depth) in [
            ("/etc/hosts", 3),
            ("../x", 0),
            ("../../x", 1),
            ("..", 0),
            ("C:/Windows", 2),
            ("c:", 2),
            ("/??/C:/target", 2),
            // Where a target leads is decided before its names are judged,
            // as for an absolute target.
            ("../../What?.txt", 1),
            ("./../x\\y", 0),
            ("../name.", 0),
            ("../con", 0),
            ("/What?.txt", 0),
        ] {
            assert!(outside(text, depth), "{text} at depth {depth}");
        }
        let long = format!("../{}", "a".repeat(20));
        assert_eq!(Target::check(&long, 0, 16), Err(Refusal::Outside));
        assert_eq!(
            Target::check(&format!("/{}", "a".repeat(20)), 0, 16),
            Err(Refusal::Outside)
        );
    }

    #[test]
    fn targets_that_could_leave_through_another_link_are_refused() {
        for text in ["sub/../../x", "sub/..", "a/b/../c"] {
            assert_eq!(
                Target::check(text, 5, 4096),
                Err(Refusal::AfterName),
                "{text:?}"
            );
        }
        for text in ["a\u{7}b", ""] {
            assert!(
                matches!(Target::check(text, 5, 4096), Err(Refusal::Unsupported(_))),
                "{text:?}"
            );
        }
        // Names on macOS and Linux that Windows does not allow.
        for text in [
            "x\\y", "10:30", "name.", "name ", "con", "nul.txt", "C:name", "c:a/b",
        ] {
            let checked = Target::check(text, 5, 4096);
            if cfg!(windows) {
                assert!(matches!(checked, Err(Refusal::Unsupported(_))), "{text:?}");
            } else {
                assert_eq!(checked.unwrap().render('/'), text);
            }
        }
        for text in ["C:", "C:/x", "/x"] {
            assert_eq!(Target::check(text, 5, 4096), Err(Refusal::Outside));
        }
        assert_eq!(
            Target::check(&"a".repeat(20), 0, 16),
            Err(Refusal::Unsupported(TOO_LONG))
        );
        let long_name = "n".repeat(256);
        assert!(matches!(
            Target::check(&long_name, 0, 4096),
            Err(Refusal::Unsupported(_))
        ));
    }

    #[test]
    fn a_target_from_the_top_folder_is_as_far_as_the_output_has_it() {
        for (path, archived, written, expected) in [
            ("usr/lib/a", "", "", Some("usr/lib/a")),
            ("usr/lib/a", "usr/bin", "usr/bin", Some("../lib/a")),
            ("usr/bin", "usr/bin", "usr/bin", Some(".")),
            ("", "usr/bin", "usr/bin", Some("../..")),
            ("//usr/./lib/", "etc", "etc", Some("../usr/lib")),
            // Below a new folder, and without the folders above the selection.
            ("etc/a", "usr/bin", "New/usr/bin", Some("../../etc/a")),
            ("usr/lib/a", "usr/bin", "bin", Some("../lib/a")),
            ("etc/a", "usr/bin", "bin", None),
            // All in one folder.
            ("usr/bin/a", "usr/bin", "", Some("a")),
            ("usr/lib/a", "usr/bin", "", None),
            // The disk did not take a name.
            ("etc/a", "x/a:b/c", "x/a_b/c", Some("../../../etc/a")),
        ] {
            let found = from_top(path, archived, written);
            assert_eq!(found.as_deref(), expected, "{path} {archived} {written}");
        }
        // What leads out of the top folder is refused as in any link.
        for path in ["../x", "usr/../../x"] {
            let target = from_top(path, "usr/bin", "usr/bin").unwrap();
            assert!(Target::check(&target, 2, 4096).is_err(), "{target}");
        }
    }

    #[test]
    fn a_folder_link_follows_the_target_then_the_archive() {
        let folder = |planned: Option<bool>, archived: Option<bool>, recorded, junction| {
            link_is_folder("t", |_| planned, |_| archived, recorded, junction)
        };
        assert!(folder(Some(true), Some(false), Some(false), false));
        assert!(!folder(Some(false), Some(true), Some(true), true));
        assert!(folder(None, Some(true), Some(false), false));
        assert!(folder(None, None, Some(true), false));
        assert!(!folder(None, None, Some(false), true));
        assert!(folder(None, None, None, true));
        assert!(!folder(None, None, None, false));
    }
}
