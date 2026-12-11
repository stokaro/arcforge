//! What a copy of the bytes leaves behind when a source moves to another
//! volume: times, permissions, the owner, and extended attributes where the
//! standard library does not copy them. The source is removed afterward, so
//! an attribute that cannot be carried keeps it instead.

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
    set_modified(copy, folder, metadata.modified()?)?;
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

fn set_modified(path: &Path, folder: bool, modified: std::time::SystemTime) -> io::Result<()> {
    #[cfg(unix)]
    {
        // Needs no write access to a read-only file, only to own it.
        let _ = folder;
        fs::File::open(path)?.set_modified(modified)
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
        options.open(path)?.set_modified(modified)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (path, folder, modified);
        Ok(())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod extended {
    use std::fs::File;
    use std::io;
    use std::path::Path;

    use rustix::fs::{XattrFlags, fsetxattr};
    use rustix::io::Errno;

    use crate::archive::provider::{list_attributes, read_attribute};

    /// Attributes the system gives each file itself, or that only say where
    /// a download came from.
    fn system_owned(name: &[u8]) -> bool {
        [
            b"security.".as_slice(),
            b"trusted.",
            b"user.xdg.",
            b"com.apple.provenance",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
    }

    pub(super) fn carry(source: &Path, copy: &Path) -> io::Result<()> {
        let source = File::open(source)?;
        let copy = File::open(copy)?;
        let names = match list_attributes(&source) {
            Err(error) if unsupported(&error) => return Ok(()),
            names => names?,
        };
        for name in names.iter().filter(|name| !system_owned(name)) {
            let value = read_attribute(&source, name)?;
            fsetxattr(&copy, name.as_slice(), &value, XattrFlags::empty()).map_err(|error| {
                io::Error::other(format!(
                    "the copy cannot keep the attribute {}: {}",
                    String::from_utf8_lossy(name).escape_debug(),
                    io::Error::from(error)
                ))
            })?;
        }
        Ok(())
    }

    /// The source's file system has no extended attributes.
    fn unsupported(error: &io::Error) -> bool {
        [Errno::NOTSUP, Errno::OPNOTSUPP]
            .iter()
            .any(|none| error.raw_os_error() == Some(none.raw_os_error()))
    }
}
