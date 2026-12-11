//! What a copy of the bytes leaves behind when a source moves to another
//! volume: times, permissions, the owner, and extended attributes where the
//! standard library does not copy them. The source is removed afterward, so
//! an attribute that cannot be carried keeps it instead, unless the system
//! gave it or it only says where a download came from.

use std::fs;
use std::io;
use std::path::Path;

/// Give `copy` the times, permissions, owner and extended attributes of
/// `source`. `folder` says what both are.
///
/// On macOS and Windows `fs::copy` did the files already, except for the
/// times.
pub(super) fn carry(source: &Path, copy: &Path, folder: bool) -> io::Result<()> {
    let metadata = fs::symlink_metadata(source)?;
    // Before the permissions: Linux takes no attribute for a read-only file.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if folder || cfg!(target_os = "linux") {
        extended::carry(source, copy)?;
    }
    set_times(copy, folder, &metadata)?;
    #[cfg(unix)]
    set_access(copy, &metadata)?;
    #[cfg(not(unix))]
    if folder {
        fs::set_permissions(copy, metadata.permissions())?;
    }
    Ok(())
}

/// The owner, the group and the permissions.
#[cfg(unix)]
fn set_access(copy: &Path, source: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, lchown};
    let mut mode = source.mode() & 0o7777;
    let now = fs::symlink_metadata(copy)?;
    if (now.uid(), now.gid()) != (source.uid(), source.gid())
        && let Err(error) = lchown(copy, Some(source.uid()), Some(source.gid()))
    {
        if now.uid() != source.uid() {
            return Err(io::Error::other(format!(
                "the copy would belong to another user: {error}"
            )));
        }
        // Another group, which a user often cannot set. The file must not
        // run with the rights of that one.
        mode &= !0o6000;
    }
    fs::set_permissions(copy, fs::Permissions::from_mode(mode))
}

/// The modification time, and the creation time where the system can set
/// one. Not every volume stores the second, and nothing depends on it.
fn set_times(copy: &Path, folder: bool, source: &fs::Metadata) -> io::Result<()> {
    let file = open_for_times(copy, folder)?;
    let modified = source.modified()?;
    file.set_modified(modified)?;
    #[cfg(any(target_os = "macos", windows))]
    if let Ok(created) = source.created() {
        #[cfg(target_os = "macos")]
        use std::os::macos::fs::FileTimesExt;
        #[cfg(windows)]
        use std::os::windows::fs::FileTimesExt;
        let times = fs::FileTimes::new()
            .set_modified(modified)
            .set_created(created);
        let _ = file.set_times(times);
    }
    Ok(())
}

fn open_for_times(path: &Path, folder: bool) -> io::Result<fs::File> {
    #[cfg(not(windows))]
    {
        // Needs no write access to a read-only file, only to own it.
        let _ = folder;
        fs::File::open(path)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let mut options = fs::File::options();
        options.access_mode(FILE_WRITE_ATTRIBUTES);
        if folder {
            options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        }
        options.open(path)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod extended {
    use std::fs::File;
    use std::io;
    use std::path::Path;

    use rustix::fs::{XattrFlags, fsetxattr};
    use rustix::io::Errno;

    use crate::archive::apple_double::is_system_managed;
    use crate::archive::provider::{list_attributes, read_attribute};

    /// Labels that Linux gives each file itself, and what it keeps about the
    /// file's content for its own checks.
    const LINUX: [&str; 5] = [
        "security.selinux",
        "security.SMACK64",
        "security.apparmor",
        "security.ima",
        "security.evm",
    ];
    /// The address a download came from, which browsers on Linux store. Many
    /// volumes cannot hold it, and a file has lost nothing without it.
    const ORIGIN: [&str; 2] = ["user.xdg.origin.url", "user.xdg.referrer.url"];

    /// Whether the system gives every file the attribute `name` itself. Each
    /// is named in full: one that only looks like it can be the user's.
    fn system_owned(name: &str) -> bool {
        LINUX.contains(&name) || is_system_managed(name)
    }

    pub(super) fn carry(source: &Path, copy: &Path) -> io::Result<()> {
        let source = File::open(source)?;
        let copy = File::open(copy)?;
        let names = match list_attributes(&source) {
            Err(error) if unsupported(&error) => return Ok(()),
            names => names?,
        };
        for name in &names {
            let shown = String::from_utf8_lossy(name);
            if system_owned(&shown) {
                continue;
            }
            let value = read_attribute(&source, name)?;
            let carried = fsetxattr(&copy, name.as_slice(), &value, XattrFlags::empty());
            if let Err(error) = carried
                && !ORIGIN.contains(&&*shown)
            {
                return Err(io::Error::other(format!(
                    "the copy cannot keep the attribute {}: {}",
                    shown.escape_debug(),
                    io::Error::from(error)
                )));
            }
        }
        Ok(())
    }

    /// The source's file system has no extended attributes.
    fn unsupported(error: &io::Error) -> bool {
        [Errno::NOTSUP, Errno::OPNOTSUPP]
            .iter()
            .any(|none| error.raw_os_error() == Some(none.raw_os_error()))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_what_the_system_names_itself_is_left_out() {
            for name in [
                "security.selinux",
                "security.ima",
                "com.apple.provenance",
                "com.apple.macl",
            ] {
                assert!(system_owned(name), "{name}");
            }
            for name in [
                "security.capability",
                "security.selinux.note",
                "trusted.backup",
                "user.xdg.tags",
                "user.xdg.comment",
                "user.xdg.origin.url",
                "com.apple.provenance.note",
                "com.apple.metadata:_kMDItemUserTags",
                "com.apple.quarantine",
            ] {
                assert!(!system_owned(name), "{name}");
            }
        }
    }
}
