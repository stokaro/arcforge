//! Whether what a disk finds by a name is the item with that name (#1059).
//!
//! FAT and NTFS give an item with a long name a short one too, so
//! `LongFileName.txt` is also `LONGFI~1.TXT`, and HFS+ leaves some characters
//! out when it compares names. An entry can have such a second name. What it
//! meets is then no earlier copy of it, but a file of the user or another
//! output of the same extraction, and a choice to replace, to merge or to
//! compare times is not about it. The name is taken, and the entry gets a
//! number.
//!
//! A disk gives the second names itself, when it makes the item. A dry run
//! sees those of what is there, and only the extraction sees the others.

use std::collections::{BTreeSet, HashMap, HashSet};

use cap_std::fs::{Dir, File, Metadata};

use super::super::native_names::native;
use super::super::source::FileKey;
use super::super::stamp::Created;
use super::portable_collision_key;

/// The names kept of the folders looked at. After more, they are read again.
const KEPT_NAMES: usize = 1 << 20;

/// What one extraction knows about the names in its destination.
#[derive(Default)]
pub(super) struct DiskNames {
    /// The files, links and folders that it made.
    made: HashSet<FileKey>,
    /// When it made them, on a volume that gives them other identities later.
    times: BTreeSet<Created>,
    /// The folders looked at, by their paths below the destination.
    folders: HashMap<String, Names>,
    kept: usize,
}

/// The names in a folder.
enum Names {
    /// The volume finds an item by its own name only.
    Only,
    /// The keys of the names that can be a second one of another item.
    Listed(HashSet<String>),
    /// The folder cannot be read.
    Unknown,
}

impl DiskNames {
    /// The extraction made the open file `file`.
    pub(super) fn made_file(&mut self, file: &File) {
        if let Some(key) = key_of(file) {
            self.made(key, || file.metadata());
        }
    }

    fn made(&mut self, key: FileKey, metadata: impl FnOnce() -> std::io::Result<Metadata>) {
        self.made.insert(key);
        if key.can_change()
            && let Some(time) = metadata().ok().and_then(|found| Created::of(&found))
        {
            self.times.insert(time);
        }
    }

    /// The extraction removes the open file `file`, which it made.
    pub(super) fn forget_file(&mut self, file: &File) {
        if !self.made.is_empty()
            && let Some(key) = key_of(file)
        {
            self.made.remove(&key);
        }
    }

    /// The extraction made the item `name` in `directory`.
    pub(super) fn made_at(&mut self, directory: &Dir, name: &str) {
        if let Some(key) = key_at(directory, name) {
            self.made(key, || directory.symlink_metadata(native(name)));
        }
    }

    /// Whether the extraction made what `directory` has at `name`. Where the
    /// identities do not last, this is also said of an item that was made at
    /// the same time by something else. That is safe, as nothing is replaced.
    pub(super) fn has_made(&self, directory: &Dir, name: &str) -> bool {
        if self.made.is_empty() {
            return false;
        }
        let Some(key) = key_at(directory, name) else {
            return false;
        };
        self.made.contains(&key)
            || key.can_change()
                && directory
                    .symlink_metadata(native(name))
                    .ok()
                    .and_then(|found| Created::of(&found))
                    .is_some_and(|time| self.times.contains(&time))
    }

    /// Whether what `directory`, which is at `path` below the destination,
    /// has at `name` is an item with another name. The names are those from
    /// when the folder was looked at first, so an item that got this name
    /// since counts as another one. That is safe, as nothing is replaced.
    pub(super) fn is_another(&mut self, directory: &Dir, path: &str, name: &str) -> bool {
        if !can_be_second(name) {
            return false;
        }
        if !self.folders.contains_key(path) {
            if self.kept > KEPT_NAMES {
                self.folders.clear();
                self.kept = 0;
            }
            let names = names_in(directory);
            if let Names::Listed(names) = &names {
                self.kept += names.len();
            }
            self.folders.insert(path.to_owned(), names);
        }
        match &self.folders[path] {
            Names::Only => false,
            Names::Listed(names) => !names.contains(&portable_collision_key(name)),
            Names::Unknown => true,
        }
    }
}

/// Whether what `directory` has at `name` is an item with another name.
pub(super) fn is_another(directory: &Dir, name: &str) -> bool {
    DiskNames::default().is_another(directory, "", name)
}

/// Whether a disk can have `name` for an item with another name: one with at
/// most eight characters and three after a dot, or one with characters that
/// disks compare in different ways.
pub(super) fn can_be_second(name: &str) -> bool {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    !name.is_ascii() || (stem.len() <= 8 && extension.len() <= 3)
}

/// Whether the volume of `folder` can find an item by another name.
pub(super) fn has_second_names(folder: &Dir) -> bool {
    #[cfg(test)]
    if test_names::any() {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        !rustix::fs::fstatfs(folder).is_ok_and(|volume| {
            let kind = volume.f_fstypename.map(|ch| ch as u8);
            kind.starts_with(b"apfs\0")
        })
    }
    #[cfg(target_os = "linux")]
    {
        !rustix::fs::fstatfs(folder)
            .is_ok_and(|volume| super::names::only_own_names(volume.f_type as u32))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = folder;
        true
    }
}

fn names_in(folder: &Dir) -> Names {
    if !has_second_names(folder) {
        return Names::Only;
    }
    let Ok(entries) = folder.entries() else {
        return Names::Unknown;
    };
    let mut names = HashSet::new();
    for entry in entries {
        let Ok(entry) = entry else {
            return Names::Unknown;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| can_be_second(name)) else {
            continue;
        };
        #[cfg(test)]
        if test_names::is_second(name) {
            continue;
        }
        names.insert(portable_collision_key(name));
    }
    Names::Listed(names)
}

#[cfg(unix)]
fn key_of(file: &File) -> Option<FileKey> {
    use cap_std::fs::MetadataExt as _;
    let metadata = file.metadata().ok()?;
    Some(FileKey::from_parts(metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
fn key_of(file: &File) -> Option<FileKey> {
    FileKey::of(&file.try_clone().ok()?.into_std()).ok()
}

/// The identity of the item itself at `name`, also when it is a link.
#[cfg(unix)]
fn key_at(directory: &Dir, name: &str) -> Option<FileKey> {
    use cap_std::fs::MetadataExt as _;
    let metadata = directory.symlink_metadata(native(name)).ok()?;
    Some(FileKey::from_parts(metadata.dev(), metadata.ino()))
}

/// The identity of the file or folder at `name`. A link has none here.
#[cfg(not(unix))]
fn key_at(directory: &Dir, name: &str) -> Option<FileKey> {
    use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt as _, OpenOptionsMaybeDirExt as _};
    let mut options = cap_std::fs::OpenOptions::new();
    options
        .read(true)
        .follow(FollowSymlinks::No)
        .maybe_dir(true);
    #[cfg(windows)]
    {
        use cap_std::fs::OpenOptionsExt as _;
        options.access_mode(arcforge_platform_fs::INPUT_METADATA_ACCESS);
    }
    key_of(&directory.open_with(native(name), &options).ok()?)
}

/// Lets a test make second names on any disk: it adds a hard link or a folder,
/// and listings leave its name out.
#[cfg(test)]
pub(in crate::archive) mod test_names {
    use std::cell::RefCell;
    use std::path::Path;

    thread_local! {
        static SECOND: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    /// The names are second ones on this thread until this is dropped.
    pub(in crate::archive) struct Guard(());

    impl Drop for Guard {
        fn drop(&mut self) {
            SECOND.with(|names| names.borrow_mut().clear());
        }
    }

    pub(in crate::archive) fn second(names: &[&str]) -> Guard {
        SECOND.with(|second| {
            *second.borrow_mut() = names.iter().map(|&name| name.to_owned()).collect();
        });
        Guard(())
    }

    /// Make `short` a second name of the file `long` in `folder`. A disk with
    /// short names has given it that name already.
    pub(in crate::archive) fn give(folder: &Path, long: &str, short: &str) -> std::io::Result<()> {
        if folder.join(short).exists() {
            return Ok(());
        }
        std::fs::hard_link(folder.join(long), folder.join(short))
    }

    pub(super) fn any() -> bool {
        SECOND.with(|names| !names.borrow().is_empty())
    }

    pub(super) fn is_second(name: &str) -> bool {
        SECOND.with(|names| names.borrow().iter().any(|second| second == name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_short_name_or_one_that_disks_compare_differently_can_be_a_second_one() {
        for name in [
            "LONGFI~1.TXT",
            "LONGFO~1",
            "readme.md",
            "a",
            "naïve-name.txt",
            ".git",
        ] {
            assert!(can_be_second(name), "{name}");
        }
        for name in [
            "LongFileName.txt",
            "LONGFI~1.html",
            "archive.tar.gz",
            "LONGFI~1 (1).TXT",
        ] {
            assert!(!can_be_second(name), "{name}");
        }
    }

    /// On FAT under Linux the identity of what was made does not last.
    #[cfg(unix)]
    #[test]
    fn what_was_made_is_known_after_the_system_forgot_it() {
        use crate::archive::stamp::Forgetting;
        let path = std::env::temp_dir().join(format!("arcforge-disk-names-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let folder = Dir::open_ambient_dir(&path, cap_std::ambient_authority()).unwrap();
        folder.create_dir("earlier").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let _volume = Forgetting::start();
        let mut disk = DiskNames::default();
        folder.create_dir("made").unwrap();
        disk.made_at(&folder, "made");
        disk.made_file(&folder.create("file").unwrap());
        Forgetting::forget();
        folder.write("file", b"written since").unwrap();
        folder.create("made/inside").unwrap();
        let found = ["made", "file", "earlier", "nothing"].map(|name| disk.has_made(&folder, name));
        std::fs::remove_dir_all(&path).unwrap();
        assert_eq!(found, [true, true, false, false]);
    }
}
