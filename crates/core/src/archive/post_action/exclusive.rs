//! Rename one file or folder without replacing anything, and only while it
//! is the item that was checked.

use std::fs;
use std::io;
use std::path::Path;

use super::files::{Seen, is_free, look};
use crate::archive::inputs::InputStamp;

/// What an exclusive rename did not do.
#[derive(Debug)]
pub(super) enum Refusal {
    /// Something has the new name.
    Taken,
    /// The new name is on another volume, where only a copy can go.
    OtherVolume,
    /// The path names another item than the one checked. It is back where
    /// it was, or was never moved.
    AnotherItem,
    /// The item is the one checked, with another size or time.
    Changed,
    Failed(io::Error),
}

/// Give the item at `from` the name `to`. The item must be the one `stamp`
/// was taken of: another one is put back under its old name.
pub(super) fn rename(from: &Path, to: &Path, stamp: InputStamp) -> Result<(), Refusal> {
    let same = |path: &Path| match look(path) {
        Ok(Seen::File(now) | Seen::Folder(now)) => now.same_touched_file(stamp),
        _ => false,
    };
    if !same(from) {
        return Err(Refusal::AnotherItem);
    }
    rename_if_free(from, to, stamp)?;
    if same(to) {
        return Ok(());
    }
    // Another item took the path between the check and the rename. Windows
    // renames the checked handle, so this can only be seen elsewhere.
    match rename_if_free(to, from, stamp) {
        Ok(()) => Err(Refusal::AnotherItem),
        Err(Refusal::Failed(error)) => Err(Refusal::Failed(io::Error::new(
            error.kind(),
            format!(
                "another item took its place, and is now at “{}”: {error}",
                super::plan::shown(to)
            ),
        ))),
        Err(other) => Err(other),
    }
}

/// Whether the file system has no rename that refuses an existing name.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(in crate::archive) fn lacks_exclusive_rename(error: rustix::io::Errno) -> bool {
    use rustix::io::Errno;
    [Errno::INVAL, Errno::NOSYS, Errno::NOTSUP, Errno::OPNOTSUPP].contains(&error)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn rename_if_free(from: &Path, to: &Path, stamp: InputStamp) -> Result<(), Refusal> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        Err(Errno::EXIST) => Err(Refusal::Taken),
        Err(Errno::XDEV) => Err(Refusal::OtherVolume),
        Err(error) if lacks_exclusive_rename(error) => rename_over_placeholder(from, to, stamp),
        Err(error) => Err(Refusal::Failed(error.into())),
    }
}

#[cfg(target_os = "freebsd")]
fn rename_if_free(from: &Path, to: &Path, stamp: InputStamp) -> Result<(), Refusal> {
    fn split(path: &Path) -> io::Result<(fs::File, &std::ffi::OsStr)> {
        let leaf = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        Ok((fs::File::open(parent)?, leaf))
    }

    let (source, old) = split(from).map_err(Refusal::Failed)?;
    let (destination, new) = split(to).map_err(Refusal::Failed)?;
    match arcforge_platform_fs::rename_exclusive(&source, old, &destination, new) {
        Ok(()) => Ok(()),
        // FreeBSD 14 has no exclusive rename.
        Err(error) if error.kind() == io::ErrorKind::Unsupported => {
            rename_over_placeholder(from, to, stamp)
        }
        Err(error) => Err(match error.kind() {
            io::ErrorKind::AlreadyExists => Refusal::Taken,
            io::ErrorKind::CrossesDevices => Refusal::OtherVolume,
            _ => Refusal::Failed(error),
        }),
    }
}

#[cfg(all(
    unix,
    not(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))
))]
fn rename_if_free(from: &Path, to: &Path, stamp: InputStamp) -> Result<(), Refusal> {
    rename_over_placeholder(from, to, stamp)
}

/// For a file system without an exclusive rename: take the new name with an
/// empty item of our own, which fails when something has it, and rename over
/// that one. A folder replaces only an empty folder, so nothing that another
/// program puts into ours is lost.
#[cfg(unix)]
pub(super) fn rename_over_placeholder(
    from: &Path,
    to: &Path,
    _stamp: InputStamp,
) -> Result<(), Refusal> {
    let folder = fs::symlink_metadata(from)
        .map_err(Refusal::Failed)?
        .is_dir();
    let taken = if folder {
        fs::create_dir(to).map(|()| None)
    } else {
        fs::File::options()
            .write(true)
            .create_new(true)
            .open(to)
            .map(Some)
    };
    // Held until the rename: libfuse moves a file out of the way that is
    // open, and some servers behind sshfs rename over no other one.
    let _held = taken.map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => Refusal::Taken,
        _ => Refusal::Failed(error),
    })?;
    let Err(error) = fs::rename(from, to) else {
        return Ok(());
    };
    // Only an empty item is ours to remove.
    if folder {
        let _ = fs::remove_dir(to);
    } else if fs::symlink_metadata(to).is_ok_and(|seen| seen.is_file() && seen.len() == 0) {
        let _ = fs::remove_file(to);
    }
    Err(if error.kind() == io::ErrorKind::CrossesDevices {
        Refusal::OtherVolume
    } else {
        Refusal::Failed(error)
    })
}

/// Rename through a handle to the item itself, which is checked on that
/// handle, so no other item can take the path in between.
#[cfg(windows)]
fn rename_if_free(from: &Path, to: &Path, stamp: InputStamp) -> Result<(), Refusal> {
    const ERROR_NOT_SAME_DEVICE: i32 = 17;
    let (Some(parent), Some(name)) = (to.parent(), to.file_name()) else {
        return Err(Refusal::Failed(io::ErrorKind::InvalidInput.into()));
    };
    let item = arcforge_platform_fs::open_to_move(from).map_err(Refusal::Failed)?;
    if !stamp_of(&item)
        .map_err(Refusal::Failed)?
        .same_touched_file(stamp)
    {
        return Err(Refusal::AnotherItem);
    }
    let parent = cap_std::fs::Dir::open_ambient_dir(parent, cap_std::ambient_authority())
        .map_err(Refusal::Failed)?;
    arcforge_platform_fs::publish_open_file(&item, &parent, name).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            Refusal::Taken
        } else if error.kind() == io::ErrorKind::CrossesDevices
            || error.raw_os_error() == Some(ERROR_NOT_SAME_DEVICE)
        {
            Refusal::OtherVolume
        } else {
            Refusal::Failed(error)
        }
    })
}

#[cfg(windows)]
fn stamp_of(item: &fs::File) -> io::Result<InputStamp> {
    let metadata = cap_std::fs::Metadata::from_just_metadata(item.metadata()?);
    InputStamp::from_file(item, &metadata)
}

/// What an item must still be to be removed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Expected {
    /// The item itself, whatever happened to it.
    Item,
    /// The item, and for a file also its size and time. The time of a folder
    /// changes with every item that is removed from it.
    Unchanged,
}

/// Remove the file or empty folder at `path`, which must be the item `stamp`
/// was taken of.
pub(super) fn remove(path: &Path, stamp: InputStamp, expected: Expected) -> Result<(), Refusal> {
    let check = |now: InputStamp, folder: bool| {
        if !now.same_touched_file(stamp) {
            Err(Refusal::AnotherItem)
        } else if expected == Expected::Unchanged && !folder && now != stamp {
            Err(Refusal::Changed)
        } else {
            Ok(())
        }
    };
    #[cfg(windows)]
    {
        let item = arcforge_platform_fs::open_to_move(path).map_err(Refusal::Failed)?;
        let folder = item.metadata().map_err(Refusal::Failed)?.is_dir();
        check(stamp_of(&item).map_err(Refusal::Failed)?, folder)?;
        arcforge_platform_fs::remove_open_item(&item).map_err(Refusal::Failed)
    }
    #[cfg(not(windows))]
    match look(path) {
        Ok(Seen::File(now)) => {
            check(now, false)?;
            fs::remove_file(path).map_err(Refusal::Failed)
        }
        // Fails for a folder that has something in it.
        Ok(Seen::Folder(now)) => {
            check(now, true)?;
            fs::remove_dir(path).map_err(Refusal::Failed)
        }
        Ok(Seen::Other) => Err(Refusal::AnotherItem),
        Err(error) => Err(Refusal::Failed(error)),
    }
}

/// Fail unless nothing has the name `path`.
pub(super) fn require_free(path: &Path) -> Result<(), Refusal> {
    match is_free(path) {
        Ok(true) => Ok(()),
        Ok(false) => Err(Refusal::Taken),
        Err(error) => Err(Refusal::Failed(error)),
    }
}
