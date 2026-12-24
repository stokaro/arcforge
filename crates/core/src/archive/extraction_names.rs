//! The names an extraction writes: which ones the destination can hold,
//! which ones it takes for the same file, and the new name for one that
//! does not fit (#990).

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use cap_std::ambient_authority;
use cap_std::fs::Dir;
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

use super::super::folder_index::{shortened, windows_name};
use super::super::placement::keep_both_name;
use super::{
    ArchiveError, EntryId, ExtractionLimits, Placement, Quoted, charge_plan, join,
    portable_collision_key, reserved_device_name, split_path, stage,
};

/// What to do with a name that the destination cannot hold, or that it
/// takes for the name of another output.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameChoice {
    /// Refuse to start.
    #[default]
    Stop,
    /// Write it under the new name that the preview lists.
    Change,
}

impl NameChoice {
    pub fn name(self) -> &'static str {
        match self {
            Self::Stop => "stop",
            Self::Change => "change",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "stop" => Self::Stop,
            "change" => Self::Change,
            _ => return None,
        })
    }
}

/// Why an output does not get the name it has in the archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NameProblem {
    /// The destination does not allow the name or a character in it.
    NotAllowed,
    /// The name is longer than the destination allows.
    TooLong,
    /// Another output has this name, or one that the destination takes for
    /// the same, such as `Readme` and `README`.
    Taken,
    /// The destination takes the folder for another one. What is in both
    /// goes into that one.
    SameFolder,
    /// The `._` file goes with a file that has a new name.
    GoesWith,
}

/// An output whose name differs from the archive's.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ChangedName {
    /// The entry, or `None` for a folder that is only a parent.
    pub entry_id: Option<EntryId>,
    /// The path in the archive.
    pub path: String,
    /// The path below the destination. The outputs in a folder that has a
    /// new name are under that name and are not listed.
    pub written: String,
    pub directory: bool,
    pub problem: NameProblem,
}

/// Which names a volume takes for the same file, the most names first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[allow(dead_code)] // Each system has some of them.
enum Same {
    /// Those that differ in case or in Unicode normalization. This is also
    /// the answer for a volume that is not known.
    Folded,
    /// Those that differ in Unicode normalization: case-sensitive APFS and
    /// HFS+.
    Normalized,
    /// Only equal ones.
    Exact,
}

/// The names that a volume can hold, the fewest first.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[allow(dead_code)] // Each system has some of them.
enum Held {
    Windows,
    /// FAT and exFAT on Linux.
    LinuxFat,
    /// macOS maps the names that FAT and exFAT cannot hold.
    MacOs,
    Unix,
}

/// What a volume counts in a name, of which it takes 255.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[allow(dead_code)] // Each system has some of them.
enum Length {
    /// Bytes. On macOS also the units below: this is the answer for a
    /// volume that is not known.
    Bytes,
    /// UTF-16 units of the decomposed name, which is what HFS+ stores.
    DecomposedUnits,
    /// UTF-16 units.
    Units,
}

/// What the destination does with names. A file is created only where none
/// exists, but a choice to replace what exists would also replace what this
/// extraction wrote. Two names that may be one file must never pass for two.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct NameRules {
    same: Same,
    held: Held,
    length: Length,
}

impl Default for NameRules {
    /// The rules for a destination that is not known yet.
    fn default() -> Self {
        Self {
            same: Same::Folded,
            #[cfg(windows)]
            held: Held::Windows,
            #[cfg(target_os = "macos")]
            held: Held::MacOs,
            #[cfg(not(any(windows, target_os = "macos")))]
            held: Held::Unix,
            length: if cfg!(any(windows, target_os = "macos")) {
                Length::Units
            } else {
                Length::Bytes
            },
        }
    }
}

impl NameRules {
    /// The rules of the volume that `destination` is on, or will be. An
    /// error is left to the extraction, which opens the destination itself.
    pub(super) fn at(destination: &Path, placement: Placement) -> Self {
        let folder = match placement {
            Placement::ExistingDirectory => Some(destination),
            Placement::NewDirectory => destination.parent().map(|parent| {
                if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                }
            }),
        };
        folder
            .and_then(|folder| Dir::open_ambient_dir(folder, ambient_authority()).ok())
            .map_or_else(Self::default, |folder| Self::of(&folder))
    }

    /// The rules of the volume of `folder`.
    #[cfg(target_os = "macos")]
    pub(super) fn of(folder: &Dir) -> Self {
        let kind = rustix::fs::fstatfs(folder)
            .map_or([0; 16], |volume| volume.f_fstypename.map(|ch| ch as u8));
        let is = |name: &[u8]| kind.starts_with(name) && kind[name.len()] == 0;
        let local = is(b"apfs") || is(b"hfs");
        Self {
            same: if local && arcforge_platform_fs::case_sensitive(folder).unwrap_or(false) {
                Same::Normalized
            } else {
                Same::Folded
            },
            length: if is(b"apfs") || is(b"exfat") || is(b"msdos") {
                Length::Units
            } else if is(b"hfs") {
                Length::DecomposedUnits
            } else {
                Length::Bytes
            },
            ..Self::default()
        }
    }

    /// The rules of the volume of `folder`.
    #[cfg(target_os = "linux")]
    pub(super) fn of(folder: &Dir) -> Self {
        let kind = rustix::fs::fstatfs(folder).map_or(0, |volume| volume.f_type as u32);
        Self {
            same: if keeps_case(kind) && !folds_case(folder) {
                Same::Exact
            } else {
                Same::Folded
            },
            held: if super::network_flush::fat_names(folder) {
                Held::LinuxFat
            } else {
                Held::Unix
            },
            ..Self::default()
        }
    }

    /// The rules of the volume of `folder`.
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub(super) fn of(_folder: &Dir) -> Self {
        Self::default()
    }

    /// Rules that every volume of this system accepts.
    const STRICTEST: Self = Self {
        same: Same::Folded,
        #[cfg(windows)]
        held: Held::Windows,
        #[cfg(target_os = "macos")]
        held: Held::MacOs,
        #[cfg(not(any(windows, target_os = "macos")))]
        held: Held::LinuxFat,
        length: if cfg!(windows) {
            Length::Units
        } else {
            Length::Bytes
        },
    };

    /// These rules together with those of the folders that `outputs` go to
    /// and that exist in `destination`. Another volume can be mounted
    /// there, and on Linux one folder can fold case where the folder above
    /// it does not. `outputs` lists parents before what is in them.
    pub(super) fn with_folders_in<'p>(
        self,
        destination: &Path,
        outputs: impl Iterator<Item = (&'p str, bool)> + Clone,
        check: impl Fn() -> Result<(), ArchiveError>,
    ) -> Result<Self, ArchiveError> {
        // Most archives fit everywhere, and no folder has to be asked.
        let mut keys = HashSet::new();
        let mut fits = true;
        for (path, _) in outputs.clone() {
            check()?;
            fits = Self::STRICTEST.problem(split_path(path).1).is_none()
                && (self.same == Same::Folded || keys.insert(Self::STRICTEST.key(path)));
            if !fits {
                break;
            }
        }
        if fits {
            return Ok(self);
        }
        let Ok(root) = Dir::open_ambient_dir(destination, ambient_authority()) else {
            return Ok(self);
        };
        let mut rules = self;
        let mut missing: Option<&str> = None;
        for (path, directory) in outputs {
            check()?;
            let inside = |folder: &str| {
                path.strip_prefix(folder)
                    .is_some_and(|rest| rest.starts_with('/'))
            };
            if !directory || missing.is_some_and(inside) {
                continue;
            }
            // What is not a folder, a link among it, is never written into.
            match super::open_path(&root, path) {
                Ok(folder) => {
                    let found = Self::of(&folder);
                    rules = Self {
                        same: rules.same.min(found.same),
                        held: rules.held.min(found.held),
                        length: rules.length.min(found.length),
                    };
                }
                Err(_) => missing = Some(path),
            }
        }
        Ok(rules)
    }

    /// Two paths with one key are one file for the destination.
    pub(super) fn key(self, path: &str) -> String {
        match self.same {
            Same::Folded => portable_collision_key(path),
            Same::Normalized => path.nfd().collect(),
            Same::Exact => path.to_owned(),
        }
    }

    pub(super) fn fits(self, name: &str) -> bool {
        // No character takes more units, decomposed or not, than two for
        // each of its bytes.
        let decomposed =
            || name.len() <= 127 || name.nfd().map(char::len_utf16).sum::<usize>() <= 255;
        match self.length {
            Length::Units => name.len() <= 255 || name.encode_utf16().count() <= 255,
            Length::DecomposedUnits => decomposed(),
            Length::Bytes => name.len() <= 255 && (self.held != Held::MacOs || decomposed()),
        }
    }

    /// Why the destination cannot hold `name`, one component of a path.
    fn problem(self, name: &str) -> Option<NameProblem> {
        let allowed = match self.held {
            Held::Windows => {
                !name.ends_with(['.', ' '])
                    && !name.contains(|c: char| c.is_control() || reserved_on_windows(c))
                    && !reserved_device_name(name)
            }
            Held::MacOs | Held::Unix => true,
            Held::LinuxFat => {
                !name.ends_with(['.', ' '])
                    && !name.contains(|c: char| c < ' ' || reserved_on_windows(c))
            }
        };
        if !allowed {
            Some(NameProblem::NotAllowed)
        } else if !self.fits(name) {
            Some(NameProblem::TooLong)
        } else {
            None
        }
    }

    /// Refuse a path that the destination cannot hold.
    pub(super) fn check(
        self,
        entry_id: EntryId,
        path: &str,
        limits: &ExtractionLimits,
    ) -> Result<(), ArchiveError> {
        check_inside(entry_id, path, limits)?;
        let Some((name, problem)) = path
            .split('/')
            .find_map(|name| Some((name, self.problem(name)?)))
        else {
            return Ok(());
        };
        let reason = match problem {
            NameProblem::TooLong => format!("the name {} is too long", Quoted(name)),
            _ if self.held == Held::LinuxFat => format!(
                "a FAT or exFAT disk cannot hold the name {}; choose a folder on another disk",
                Quoted(name)
            ),
            _ => format!("this system does not allow the name {}", Quoted(name)),
        };
        Err(ArchiveError::UnsafeEntryPath { entry_id, reason })
    }

    /// `name` in a form that the destination can hold.
    fn fitted(self, name: &str) -> String {
        let name = match self.held {
            Held::Windows => windows_name(name, true),
            Held::MacOs | Held::Unix => name.to_owned(),
            Held::LinuxFat => windows_name(name, false),
        };
        if self.fits(&name) {
            name
        } else {
            shortened(&name, "~1", |name| self.fits(name))
        }
    }

    /// The name to number for copies of `name`: `name`, or its beginning
    /// when there is no room for a number of seven digits.
    pub(super) fn to_number(self, name: &str, directory: bool) -> Cow<'_, str> {
        let fits = |name: &str| self.fits(&keep_both_name(name, 1_000_000, directory));
        if fits(name) {
            return Cow::Borrowed(name);
        }
        // The number stays at the end of the stem, so cut before it.
        let mut stem = name.to_owned();
        let extension = match name.rfind('.') {
            Some(dot) if !directory && dot > 0 && name.len() - dot < 64 => stem.split_off(dot),
            _ => String::new(),
        };
        while stem.pop().is_some() {
            let cut = format!("{stem}{extension}");
            if fits(&cut) {
                return Cow::Owned(cut);
            }
        }
        Cow::Borrowed(name)
    }
}

fn reserved_on_windows(c: char) -> bool {
    matches!(c, '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
}

/// A Linux file system from its `statfs` type (linux/magic.h) on which names
/// that differ in case are two names, unless a folder is marked otherwise.
/// ZFS is not here, because it has a property for the whole file system.
#[cfg(any(target_os = "linux", test))]
const fn keeps_case(kind: u32) -> bool {
    const EXT4_SUPER_MAGIC: u32 = 0xef53;
    const BTRFS_SUPER_MAGIC: u32 = 0x9123_683e;
    const XFS_SUPER_MAGIC: u32 = 0x5846_5342;
    const TMPFS_MAGIC: u32 = 0x0102_1994;
    const OVERLAYFS_SUPER_MAGIC: u32 = 0x794c_7630;
    const F2FS_SUPER_MAGIC: u32 = 0xf2f5_2010;
    const BCACHEFS_SUPER_MAGIC: u32 = 0xca45_1a4e;
    matches!(
        kind,
        EXT4_SUPER_MAGIC
            | BTRFS_SUPER_MAGIC
            | XFS_SUPER_MAGIC
            | TMPFS_MAGIC
            | OVERLAYFS_SUPER_MAGIC
            | F2FS_SUPER_MAGIC
            | BCACHEFS_SUPER_MAGIC
    )
}

/// Whether `folder` has the case-folding mark, which new folders in it get
/// too. A file system without such marks does not fold.
#[cfg(target_os = "linux")]
fn folds_case(folder: &Dir) -> bool {
    // linux/fs.h.
    const FS_CASEFOLD_FL: u32 = 0x4000_0000;
    use rustix::fs::{Mode, OFlags};
    // The handle of `Dir` names the folder only (`O_PATH`), and the system
    // answers no question about flags through such a handle.
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let Ok(folder) = rustix::fs::openat(folder, ".", flags, Mode::empty()) else {
        return true;
    };
    match rustix::fs::ioctl_getflags(folder) {
        Ok(flags) => flags.bits() & FS_CASEFOLD_FL != 0,
        Err(error) => !matches!(
            error,
            rustix::io::Errno::NOTTY | rustix::io::Errno::OPNOTSUPP
        ),
    }
}

/// Refuse a path that may leave the destination, or that a new name does not
/// make writable. `._.` is where macOS keeps a folder's own metadata.
pub(super) fn check_inside(
    entry_id: EntryId,
    path: &str,
    limits: &ExtractionLimits,
) -> Result<(), ArchiveError> {
    let fail = |reason: &str| {
        Err(ArchiveError::UnsafeEntryPath {
            entry_id,
            reason: reason.into(),
        })
    };
    if path.is_empty() || path.len() > limits.max_path_bytes {
        return fail("empty path or path exceeds the extraction length limit");
    }
    if path.starts_with('/') || path.contains('\0') {
        return fail("an absolute path or a zero byte in the path");
    }
    if matches!(path.as_bytes(), [b'a'..=b'z' | b'A'..=b'Z', b':', ..]) {
        return fail("a path that starts with a drive letter");
    }
    if cfg!(windows) && path.starts_with('\\') {
        return fail("a path that starts at the root of a disk or a server");
    }
    for (depth, name) in path.split('/').enumerate() {
        if depth >= limits.max_path_depth {
            return fail("path nesting exceeds the extraction limit");
        }
        if matches!(name, "" | "." | "..") {
            return fail("empty, current-directory or parent-directory path component");
        }
        // The name of a folder's own metadata, on an entry that is no metadata.
        if name == "._." {
            return fail("overlong component or trailing dot/space alias");
        }
    }
    Ok(())
}

/// Refuse a path with a name that a later extraction would remove.
pub(super) fn check_not_a_stage(entry_id: EntryId, path: &str) -> Result<(), ArchiveError> {
    if path.split('/').any(stage::reserved_name) {
        return Err(ArchiveError::UnsafeEntryPath {
            entry_id,
            reason: "a name reserved for ArcForge's extraction staging".into(),
        });
    }
    Ok(())
}

/// A name that the plan has given to an output.
struct Given {
    /// The last component of its path in the archive.
    raw: String,
    written: String,
    directory: bool,
}

/// Gives each output a name that the destination can hold and that no other
/// output has. A name that fits is kept, also against one that was changed.
pub(super) struct Namer<'l> {
    rules: NameRules,
    limits: &'l ExtractionLimits,
    /// The keys of the paths in the archive whose last name fits.
    own: HashSet<String>,
    /// Where each folder of the archive is written.
    folders: HashMap<String, String>,
    given: HashMap<String, Given>,
    /// The last number tried for a name, so that many equal names do not
    /// each start from two. Long names that have one beginning share it.
    numbers: HashMap<String, u32>,
    changed: Vec<ChangedName>,
    /// The changed folders in `changed`, by their path in the archive.
    changed_folders: HashMap<String, usize>,
    /// The changed names of entries in `changed`.
    changed_entries: HashMap<EntryId, usize>,
}

impl<'l> Namer<'l> {
    /// `paths` are the archive's paths of the outputs.
    pub(super) fn new<'p>(
        rules: NameRules,
        paths: impl Iterator<Item = &'p str>,
        limits: &'l ExtractionLimits,
        plan_bytes: &mut usize,
        check: impl Fn() -> Result<(), ArchiveError>,
    ) -> Result<Self, ArchiveError> {
        let mut own = HashSet::new();
        for path in paths {
            check()?;
            for end in path
                .match_indices('/')
                .map(|(at, _)| at)
                .chain([path.len()])
            {
                let path = &path[..end];
                if rules.problem(split_path(path).1).is_none() {
                    let key = rules.key(path);
                    if !own.contains(&key) {
                        charge_plan(plan_bytes, key.len(), limits)?;
                        own.insert(key);
                    }
                }
            }
        }
        Ok(Self {
            rules,
            limits,
            own,
            folders: HashMap::new(),
            given: HashMap::new(),
            numbers: HashMap::new(),
            changed: Vec::new(),
            changed_folders: HashMap::new(),
            changed_entries: HashMap::new(),
        })
    }

    pub(super) fn into_changed(self) -> Vec<ChangedName> {
        self.changed
    }

    /// The path below the destination for the entry `id`, which is at `path`
    /// in the archive. `describes` is the entry that a `._` file belongs to,
    /// which has its path already: the two names stay together.
    pub(super) fn place(
        &mut self,
        path: &str,
        directory: bool,
        (id, describes): (EntryId, Option<EntryId>),
        plan_bytes: &mut usize,
    ) -> Result<String, ArchiveError> {
        let wanted = describes
            .and_then(|id| self.changed_entries.get(&id))
            .map(|&index| format!("._{}", split_path(&self.changed[index].written).1));
        let mut parent = String::new();
        for (end, _) in path.match_indices('/') {
            parent = self.folder(&path[..end], &parent, None, plan_bytes)?;
        }
        let written = if directory {
            self.folder(path, &parent, Some(id), plan_bytes)?
        } else {
            self.name(
                (path, wanted.as_deref()),
                &parent,
                false,
                Some(id),
                plan_bytes,
            )?
        };
        // A number or another character makes a path longer.
        if written.len() > self.limits.max_path_bytes {
            return Err(ArchiveError::UnsafeEntryPath {
                entry_id: id,
                reason: "empty path or path exceeds the extraction length limit".into(),
            });
        }
        Ok(written)
    }

    fn folder(
        &mut self,
        path: &str,
        parent: &str,
        id: Option<EntryId>,
        plan_bytes: &mut usize,
    ) -> Result<String, ArchiveError> {
        if let Some(written) = self.folders.get(path) {
            // It was made for its contents before its own record.
            if let Some(&index) = self.changed_folders.get(path) {
                let entry = &mut self.changed[index].entry_id;
                *entry = entry.or(id);
                self.changed_entries.extend(id.map(|id| (id, index)));
            }
            return Ok(written.clone());
        }
        let known = self.changed.len();
        let written = self.name((path, None), parent, true, id, plan_bytes)?;
        if self.changed.len() > known {
            self.changed_folders.insert(path.to_owned(), known);
        }
        charge_plan(plan_bytes, path.len() + written.len(), self.limits)?;
        self.folders.insert(path.to_owned(), written.clone());
        Ok(written)
    }

    /// Give the output at `path` in the archive a name in `parent`, a folder
    /// below the destination: `wanted`, or the one it has.
    fn name(
        &mut self,
        (path, wanted): (&str, Option<&str>),
        parent: &str,
        directory: bool,
        id: Option<EntryId>,
        plan_bytes: &mut usize,
    ) -> Result<String, ArchiveError> {
        let rules = self.rules;
        let (raw_parent, raw) = split_path(path);
        let (mut problem, name) = match (wanted, rules.problem(raw)) {
            (Some(wanted), _) => (Some(NameProblem::GoesWith), rules.fitted(wanted)),
            (None, Some(problem)) => (Some(problem), rules.fitted(raw)),
            (None, None) => (None, raw.to_owned()),
        };
        let mut written = join(parent, &name);
        let mut key = rules.key(&written);
        let same_folder = self.given.get(&key).filter(|given| {
            directory && given.directory && rules.key(&given.raw) == rules.key(raw)
        });
        if let Some(given) = same_folder {
            written.clone_from(&given.written);
            problem = Some(NameProblem::SameFolder);
        } else {
            let reserved = |name: &str| self.own.contains(&rules.key(&join(raw_parent, name)));
            if self.given.contains_key(&key) || (problem.is_some() && reserved(&name)) {
                let base = rules.to_number(&name, directory);
                let last = self
                    .numbers
                    .entry(rules.key(&join(parent, &base)))
                    .or_insert(1);
                loop {
                    *last += 1;
                    let candidate = keep_both_name(&base, *last, directory);
                    written = join(parent, &candidate);
                    key = rules.key(&written);
                    if !self.given.contains_key(&key) && !reserved(&candidate) {
                        break;
                    }
                }
                problem.get_or_insert(NameProblem::Taken);
            }
            charge_plan(
                plan_bytes,
                key.len() + raw.len() + written.len(),
                self.limits,
            )?;
            self.given.insert(
                key,
                Given {
                    raw: raw.to_owned(),
                    written: written.clone(),
                    directory,
                },
            );
        }
        if let Some(problem) = problem {
            charge_plan(plan_bytes, path.len() + written.len(), self.limits)?;
            self.changed_entries
                .extend(id.map(|id| (id, self.changed.len())));
            self.changed.push(ChangedName {
                entry_id: id,
                path: path.to_owned(),
                written: written.clone(),
                directory,
                problem,
            });
        }
        Ok(written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: NameRules = NameRules {
        same: Same::Folded,
        held: Held::Windows,
        length: Length::Units,
    };
    const MAC: NameRules = NameRules {
        same: Same::Folded,
        held: Held::MacOs,
        length: Length::Units,
    };
    const MAC_CASE: NameRules = NameRules {
        same: Same::Normalized,
        held: Held::MacOs,
        length: Length::Units,
    };
    const LINUX: NameRules = NameRules {
        same: Same::Exact,
        held: Held::Unix,
        length: Length::Bytes,
    };
    const FAT: NameRules = NameRules {
        same: Same::Folded,
        held: Held::LinuxFat,
        length: Length::Bytes,
    };

    /// The paths that `paths` get; a last slash marks a folder.
    fn place(rules: NameRules, paths: &[&str]) -> (Vec<String>, Vec<ChangedName>) {
        let limits = ExtractionLimits::default();
        let mut bytes = 0;
        let archive = paths.iter().map(|path| path.trim_end_matches('/'));
        let mut namer = Namer::new(rules, archive, &limits, &mut bytes, || Ok(())).unwrap();
        let written = paths
            .iter()
            .enumerate()
            .map(|(id, path)| {
                let directory = path.ends_with('/');
                let path = path.trim_end_matches('/');
                namer
                    .place(path, directory, (id as EntryId, None), &mut bytes)
                    .unwrap()
            })
            .collect::<Vec<_>>();
        for path in &written {
            rules.check(0, path, &limits).unwrap();
        }
        (written, namer.into_changed())
    }

    fn numbered(name: &str) -> String {
        keep_both_name(name, 2, false)
    }

    #[test]
    fn windows_gets_visible_characters_in_place_of_those_it_does_not_allow() {
        let (written, changed) = place(
            WINDOWS,
            &[
                "What's new?.txt",
                "drivers/aux.c",
                "Album feat. Someone.../01.mp3",
                "a\\b",
                "Icon\r",
                "c1\u{85}",
                "plain.txt",
            ],
        );
        assert_eq!(
            written,
            [
                "What's new？.txt",
                "drivers/aux_.c",
                "Album feat. Someone．．．/01.mp3",
                "a＼b",
                "Icon␍",
                "c1\u{fffd}",
                "plain.txt",
            ]
        );
        // The folder is listed, not what is in it.
        assert_eq!(
            changed
                .iter()
                .map(|name| (&*name.path, name.entry_id, name.directory))
                .collect::<Vec<_>>(),
            [
                ("What's new?.txt", Some(0), false),
                ("drivers/aux.c", Some(1), false),
                ("Album feat. Someone...", None, true),
                ("a\\b", Some(3), false),
                ("Icon\r", Some(4), false),
                ("c1\u{85}", Some(5), false),
            ]
        );
        assert!(
            changed
                .iter()
                .all(|name| name.problem == NameProblem::NotAllowed)
        );
    }

    #[test]
    fn names_that_differ_in_case_get_a_number_only_where_they_are_one_file() {
        let names = ["net/xt_MARK.h", "net/xt_mark.h", "net/é", "net/e\u{301}"];
        assert_eq!(
            place(LINUX, &names),
            (names.map(str::to_owned).to_vec(), vec![])
        );
        let (written, changed) = place(MAC_CASE, &names);
        assert_eq!(written[..3], names[..3]);
        assert_eq!(written[3], format!("net/{}", numbered("e\u{301}")));
        assert_eq!(changed.len(), 1);
        for rules in [MAC, WINDOWS] {
            let (written, changed) = place(rules, &names);
            assert_eq!(written[1], format!("net/{}", numbered("xt_mark.h")));
            assert_eq!(
                changed[0],
                ChangedName {
                    entry_id: Some(1),
                    path: "net/xt_mark.h".into(),
                    written: written[1].clone(),
                    directory: false,
                    problem: NameProblem::Taken,
                }
            );
            assert_eq!(changed.len(), 2);
        }
    }

    #[test]
    fn folders_that_are_one_folder_for_the_disk_are_merged() {
        let (written, changed) = place(
            MAC,
            &["Docs/", "Docs/a", "docs/b", "docs/", "docs/A", "DOCS/sub/c"],
        );
        assert_eq!(
            written,
            [
                "Docs".to_owned(),
                "Docs/a".into(),
                "Docs/b".into(),
                "Docs".into(),
                format!("Docs/{}", numbered("A")),
                "Docs/sub/c".into(),
            ]
        );
        assert_eq!(
            changed
                .iter()
                .map(|name| (&*name.path, name.entry_id, name.problem))
                .collect::<Vec<_>>(),
            [
                // Its own record came after a file in it.
                ("docs", Some(3), NameProblem::SameFolder),
                ("docs/A", Some(4), NameProblem::Taken),
                ("DOCS", None, NameProblem::SameFolder),
            ]
        );
    }

    #[test]
    fn a_name_that_fits_is_kept_wherever_it_is_in_the_archive() {
        // Two names of the archive are what others would become.
        let second = numbered("a？.txt");
        let (written, changed) = place(WINDOWS, &["a?.txt", "a？.txt", &second]);
        assert_eq!(written[1..], ["a？.txt".to_owned(), second.clone()]);
        assert_eq!(written[0], keep_both_name("a？.txt", 3, false));
        assert_eq!(changed.len(), 1);
        // A changed folder does not get the files of another one.
        let (written, _) = place(WINDOWS, &["d?/x", "d？/x"]);
        assert_eq!(
            written,
            [
                format!("{}/x", keep_both_name("d？", 2, true)),
                "d？/x".to_owned()
            ]
        );
    }

    #[test]
    fn a_file_and_a_folder_of_one_name_are_both_written() {
        let folder = keep_both_name("a", 2, true);
        let (written, changed) = place(LINUX, &["a", "a/b", "a/"]);
        assert_eq!(
            written,
            ["a".to_owned(), format!("{folder}/b"), folder.clone()]
        );
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].entry_id, Some(2));
    }

    #[test]
    fn a_long_name_is_cut_to_what_the_disk_holds() {
        let long = format!("{}.txt", "ж".repeat(140));
        // 255 UTF-16 units on macOS and Windows, 255 bytes on Linux.
        assert_eq!(place(MAC, &[&long]).1, []);
        assert_eq!(place(WINDOWS, &[&long]).1, []);
        let other = format!("{}2.txt", "ж".repeat(139));
        let (written, changed) = place(LINUX, &[&long, &other]);
        assert!(written[0].len() <= 255 && written[0].ends_with("ж~1.txt"));
        assert!(written[1].len() <= 255 && written[1].ends_with(".txt"));
        assert_ne!(written[0], written[1]);
        assert!(
            changed
                .iter()
                .all(|name| name.problem == NameProblem::TooLong)
        );
        let long = "\u{1f600}".repeat(128);
        let (written, _) = place(MAC, &[&long]);
        assert_eq!(written[0], format!("{}~1", "\u{1f600}".repeat(126)));
    }

    #[test]
    fn many_equal_names_take_one_step_each() {
        let started = std::time::Instant::now();
        let names = vec!["same.txt"; 20_000];
        let (written, changed) = place(MAC, &names);
        assert_eq!(written.iter().collect::<HashSet<_>>().len(), names.len());
        assert_eq!(changed.len(), names.len() - 1);
        // Long names that are different until a number cuts them.
        let names: Vec<_> = (0..10_000)
            .map(|index| format!("{}{index:05}", "n".repeat(250)))
            .collect();
        let twice: Vec<_> = names.iter().chain(&names).map(|name| &**name).collect();
        let (written, _) = place(LINUX, &twice);
        assert_eq!(written.iter().collect::<HashSet<_>>().len(), twice.len());
        assert!(started.elapsed().as_secs() < 40);
    }

    #[test]
    fn hfs_counts_the_decomposed_name() {
        let hfs = NameRules {
            length: Length::DecomposedUnits,
            ..MAC
        };
        for (name, fits) in [
            ("é".repeat(127), true),
            ("é".repeat(128), false),
            ("각".repeat(85), true),
            ("각".repeat(86), false),
            ("n".repeat(255), true),
        ] {
            assert!(MAC.fits(&name));
            assert_eq!(hfs.fits(&name), fits, "{name}");
            // A volume that is not known takes what every one of them does.
            let unknown = NameRules::STRICTEST;
            if cfg!(target_os = "macos") {
                assert_eq!(unknown.fits(&name), fits && name.len() <= 255);
            }
        }
        let (written, _) = place(hfs, &[&"é".repeat(200)]);
        assert_eq!(written[0], format!("{}~1", "é".repeat(126)));
    }

    #[test]
    fn a_folder_that_another_one_is_merged_with_keeps_its_own_names() {
        let second = keep_both_name("a", 2, false);
        let third = keep_both_name("a", 3, false);
        let own = format!("Docs/{second}");
        let (written, changed) = place(MAC, &["Docs/a", "docs/a", &own]);
        assert_eq!(written, ["Docs/a".to_owned(), format!("Docs/{third}"), own]);
        assert_eq!(changed.len(), 2);
    }

    #[test]
    fn a_companion_follows_the_name_of_its_file() {
        let limits = ExtractionLimits::default();
        let mut bytes = 0;
        let paths = ["A.txt", "a.txt", "._a.txt", "b.txt", "._b.txt"];
        let archive = paths.iter().copied();
        let mut namer = Namer::new(MAC, archive, &limits, &mut bytes, || Ok(())).unwrap();
        let written: Vec<_> = [
            ("A.txt", 0, None),
            ("a.txt", 1, None),
            ("._a.txt", 2, Some(1)),
            ("b.txt", 3, None),
            ("._b.txt", 4, Some(3)),
        ]
        .map(|(path, id, describes)| {
            namer
                .place(path, false, (id, describes), &mut bytes)
                .unwrap()
        })
        .into();
        assert_eq!(written[1], numbered("a.txt"));
        assert_eq!(written[2], format!("._{}", written[1]));
        assert_eq!(written[3..], ["b.txt", "._b.txt"]);
        let changed = namer.into_changed();
        assert_eq!(changed.len(), 2);
        assert_eq!(changed[1].problem, NameProblem::GoesWith);
    }

    #[test]
    fn a_folder_with_stricter_rules_decides_for_the_whole_plan() {
        let root = std::env::temp_dir().join(format!("arcforge-rules-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sub/below")).unwrap();
        let folder = Dir::open_ambient_dir(&root, ambient_authority()).unwrap();
        let there = NameRules::of(&folder);
        // As if the folders were on a volume that allows more.
        let loose = NameRules {
            same: Same::Exact,
            held: Held::Unix,
            length: Length::Units,
        };
        let rules = |outputs: &[(&str, bool)]| {
            loose
                .with_folders_in(&root, outputs.iter().copied(), || Ok(()))
                .unwrap()
        };
        let conflict = |folder| [(folder, true), ("sub/A", false), ("sub/a", false)];
        let sub = rules(&conflict("sub"));
        // Windows does not remove a folder that is open.
        drop(folder);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(sub.same, there.same);
        // Nothing to ask where the names fit everywhere, or where the
        // folder does not exist yet.
        assert_eq!(rules(&[("sub", true), ("sub/a", false)]), loose);
        assert_eq!(rules(&conflict("sub")), loose);
    }

    /// The names were tried on both file systems with Linux 7.2.
    #[test]
    fn a_fat_disk_on_linux_holds_device_names_but_no_reserved_characters() {
        let limits = ExtractionLimits::default();
        for name in [
            "plain.txt",
            "aux.c",
            "nul.txt",
            "con .txt",
            "a\u{7f}b",
            "資料/é",
        ] {
            FAT.check(7, name, &limits).unwrap();
        }
        for (name, new) in [
            ("What's new?.txt", "What's new？.txt"),
            ("10:30", "10：30"),
            ("a\\b", "a＼b"),
            ("Icon\r", "Icon␍"),
            ("end.", "end．"),
            ("end /file", "end␠/file"),
        ] {
            let error = FAT.check(7, name, &limits).unwrap_err().to_string();
            assert!(
                error.contains("a FAT or exFAT disk cannot hold the name"),
                "{error}"
            );
            assert_eq!(place(FAT, &[name]).0, [new]);
        }
    }

    #[test]
    fn no_new_name_is_offered_for_a_path_that_leaves_the_destination() {
        let limits = ExtractionLimits::default();
        for path in ["../a", "/a", "a//b", "a/./b", "C:/a", "a\0b", "._.", ""] {
            assert!(check_inside(1, path, &limits).is_err(), "{path:?}");
        }
        let stage = format!(".arcforge-extract-{}", "0".repeat(32));
        assert!(check_not_a_stage(1, &format!("a/{stage}")).is_err());
    }

    #[test]
    fn only_file_systems_known_to_keep_case_do() {
        assert!(keeps_case(0xef53) && keeps_case(0x0102_1994));
        // FAT, exFAT, SMB, FUSE and ZFS.
        for kind in [0x4d44, 0x2011_bab0, 0xfe53_4d42, 0x6573_5546, 0x2fc1_2fc1] {
            assert!(!keeps_case(kind));
        }
    }
}
