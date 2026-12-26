//! Where a path leads that an archive names and that the resolver does not
//! open: a file beside the archive can have the name of the one that is meant
//! and be another.

use std::fs::Metadata;
use std::io;
use std::path::{Path, PathBuf};

use super::super::ArchiveError;
use super::{FileKey, validate_sidecar_name};

/// What is at a path that an archive names and that the resolver does not
/// open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) enum Named {
    /// No file.
    Nothing,
    /// The file that was found beside the archive.
    Same,
    /// Another file, or a link or a volume that ArcForge does not look into.
    Other,
    /// ArcForge did not look, or could not.
    Unknown,
}

/// Look where the relative path `parts` leads from `folder`, to tell whether
/// the file `found` beside an archive is the one that the archive names. No
/// file is read, no link followed, and no name looked up in a folder of
/// another computer or one that mounts what is asked for.
pub(in crate::archive) fn named_file(folder: &Path, parts: &[String], found: FileKey) -> Named {
    let mut at = if folder.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        folder.to_owned()
    };
    let Ok(home) = std::fs::metadata(&at) else {
        return Named::Unknown;
    };
    let mut current = home.clone();
    for (n, part) in parts.iter().enumerate() {
        at.push(part);
        if part == ".." {
            match std::fs::metadata(&at) {
                Ok(parent) => current = parent,
                Err(_) => return Named::Unknown,
            }
            continue;
        }
        if validate_sidecar_name(part).is_err()
            || !(same_volume(&home, &current) || on_this_computer(at.parent().unwrap_or(&at)))
        {
            return Named::Unknown;
        }
        let next = match entry_metadata(&at) {
            Ok(next) => next,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Named::Nothing,
            Err(_) => return Named::Unknown,
        };
        let last = n + 1 == parts.len();
        if next.is_symlink() {
            return Named::Other;
        }
        if last && next.is_file() {
            return match key_at(&at, &next) {
                Ok(key) if key == found => Named::Same,
                _ => Named::Other,
            };
        }
        if !next.is_dir() {
            return Named::Nothing;
        }
        if !same_volume(&current, &next) {
            return Named::Other;
        }
        current = next;
    }
    Named::Nothing
}

/// The metadata of the item at `path`. An automatic mount point stays as it
/// is.
#[cfg(not(target_os = "linux"))]
fn entry_metadata(path: &Path) -> io::Result<Metadata> {
    std::fs::symlink_metadata(path)
}

/// The call that the standard library makes starts an automatic mount. An open
/// of the path alone does not.
#[cfg(target_os = "linux")]
fn entry_metadata(path: &Path) -> io::Result<Metadata> {
    use rustix::fs::{Mode, OFlags};
    let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    std::fs::File::from(rustix::fs::open(path, flags, Mode::empty())?).metadata()
}

#[cfg(unix)]
fn key_at(_path: &Path, metadata: &Metadata) -> Result<FileKey, ArchiveError> {
    use std::os::unix::fs::MetadataExt as _;
    Ok(FileKey::from_parts(metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
fn key_at(path: &Path, _metadata: &Metadata) -> Result<FileKey, ArchiveError> {
    FileKey::at_path(path)
}

#[cfg(unix)]
fn same_volume(one: &Metadata, other: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    one.dev() == other.dev()
}

/// Windows shows a volume in a folder as a link.
#[cfg(not(unix))]
fn same_volume(_one: &Metadata, _other: &Metadata) -> bool {
    true
}

/// Whether a name can be looked up in `folder` without a connection to another
/// computer.
#[cfg(unix)]
fn on_this_computer(folder: &Path) -> bool {
    use super::super::network_flush::Volume;
    #[cfg(target_os = "linux")]
    const AUTOFS_SUPER_MAGIC: u32 = 0x0187;
    #[cfg(target_os = "linux")]
    if rustix::fs::statfs(folder).map_or(true, |volume| volume.f_type as u32 == AUTOFS_SUPER_MAGIC)
    {
        return false;
    }
    Volume::at(folder) == Volume::Local
}

#[cfg(not(unix))]
fn on_this_computer(_folder: &Path) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_looked_up_without_following_links() {
        let folder = std::env::temp_dir().join(format!("arcforge-named-{}", std::process::id()));
        let home = folder.join("vm");
        std::fs::create_dir_all(folder.join("store/deep")).unwrap();
        std::fs::create_dir(&home).unwrap();
        for name in ["vm/base", "store/base", "store/deep/base"] {
            std::fs::write(folder.join(name), name).unwrap();
        }
        let key = FileKey::at_path(&home.join("base")).unwrap();
        let look = |path: &str| {
            let parts: Vec<String> = path.split('/').map(String::from).collect();
            named_file(&home, &parts, key)
        };
        for (path, found) in [
            ("base", Named::Same),
            ("../vm/base", Named::Same),
            ("../store/base", Named::Other),
            ("../store/deep/base", Named::Other),
            ("../store/deep/../../vm/base", Named::Same),
            ("../store/deep", Named::Nothing),
            ("../store/base/more", Named::Nothing),
            ("../gone/base", Named::Nothing),
            ("gone", Named::Nothing),
            ("../NUL", Named::Unknown),
            ("../a:b", Named::Unknown),
        ] {
            assert_eq!(look(path), found, "{path}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("vm", folder.join("link")).unwrap();
            assert_eq!(look("../link/base"), Named::Other);
        }
        #[cfg(target_os = "linux")]
        assert_eq!(
            look(&format!("{}proc/version", "../".repeat(40))),
            Named::Other
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
