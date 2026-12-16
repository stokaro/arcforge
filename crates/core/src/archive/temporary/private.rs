//! Private folders and their owner, per platform.

use std::io;
use std::path::Path;

use cap_fs_ext::DirExt as _;
use cap_std::ambient_authority;
use cap_std::fs::{Dir, Metadata};

use super::SessionError;

/// The current user, as a marker records it: the effective user ID on
/// macOS and Linux, the security identifier on Windows.
pub(super) fn current_user() -> io::Result<String> {
    #[cfg(unix)]
    {
        Ok(rustix::process::geteuid().as_raw().to_string())
    }
    #[cfg(windows)]
    {
        arcforge_platform_fs::current_user_sid()
    }
}

/// Whether metadata read without following links describes a link: a
/// symbolic link, or on Windows any reparse point, such as a junction.
pub(super) fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use cap_std::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}

/// Whether an opened directory belongs to the current user.
pub(super) fn owned(directory: &Dir) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use cap_std::fs::MetadataExt as _;
        Ok(directory.dir_metadata()?.uid() == rustix::process::geteuid().as_raw())
    }
    #[cfg(windows)]
    {
        arcforge_platform_fs::owned_by_current_user(directory)
    }
}

/// Whether an error says that another program has the file open, so it
/// cannot be removed or moved now. Only Windows refuses that.
pub(super) fn locked(error: &io::Error) -> bool {
    // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
    cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}

/// Whether an error says the two paths are on different volumes, so a
/// rename cannot move the file.
pub(super) fn cross_device(error: &io::Error) -> bool {
    #[cfg(unix)]
    {
        error.raw_os_error() == Some(rustix::io::Errno::XDEV.raw_os_error())
    }
    #[cfg(windows)]
    {
        // ERROR_NOT_SAME_DEVICE.
        error.raw_os_error() == Some(17)
    }
}

/// Open the recovery root at `path`, creating it when it is missing. A link,
/// anything but a folder, and a folder of another user are refused; an
/// own folder that others could read is made private again.
pub(super) fn open_root(path: &Path) -> Result<Dir, SessionError> {
    let not_private = |reason: &str| SessionError::NotPrivate {
        path: path.to_path_buf(),
        reason: reason.to_owned(),
    };
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => create_root(path)?,
        Err(error) => return Err(SessionError::io(path, &error)),
        Ok(_) => {}
    }
    let metadata =
        std::fs::symlink_metadata(path).map_err(|error| SessionError::io(path, &error))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(not_private("it is a link or not a folder"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(not_private("it is a reparse point"));
        }
        let security = arcforge_platform_fs::open_directory_security(path)
            .map_err(|error| SessionError::io(path, &error))?;
        if !arcforge_platform_fs::owned_by_current_user(&security)
            .map_err(|error| SessionError::io(path, &error))?
        {
            return Err(not_private("it belongs to another user"));
        }
        arcforge_platform_fs::make_private_directory(&security)
            .map_err(|error| SessionError::io(path, &error))?;
        let directory = Dir::open_ambient_dir(path, ambient_authority())
            .map_err(|error| SessionError::io(path, &error))?;
        same_windows_directory(&security, &directory)
            .map_err(|error| SessionError::io(path, &error))?;
        Ok(directory)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let user = rustix::process::geteuid().as_raw();
        if metadata.uid() != user {
            return Err(not_private("it belongs to another user"));
        }
        let directory = Dir::open_ambient_dir(path, ambient_authority())
            .map_err(|error| SessionError::io(path, &error))?;
        let opened = {
            use cap_std::fs::MetadataExt as _;
            let opened = directory
                .dir_metadata()
                .map_err(|error| SessionError::io(path, &error))?;
            (opened.dev(), opened.ino(), opened.uid(), opened.mode())
        };
        if (opened.0, opened.1) != (metadata.dev(), metadata.ino()) || opened.2 != user {
            return Err(not_private("it was replaced while it was opened"));
        }
        #[cfg(target_os = "freebsd")]
        if !super::super::network_flush::private_volume(&directory)
            .map_err(|error| SessionError::io(path, &error))?
        {
            return Err(not_private(
                "use a local UFS or tmpfs folder without extended ACLs",
            ));
        }
        if opened.3 & 0o7777 != 0o700 {
            make_private(&directory).map_err(|error| SessionError::io(path, &error))?;
        }
        #[cfg(target_os = "macos")]
        arcforge_platform_fs::clear_staging_acl(&directory)
            .map_err(|error| SessionError::io(path, &error))?;
        Ok(directory)
    }
}

fn create_root(path: &Path) -> Result<(), SessionError> {
    #[cfg(unix)]
    let created = {
        use std::os::unix::fs::DirBuilderExt as _;
        std::fs::DirBuilder::new().mode(0o700).create(path)
    };
    // The private list of permissions is set once the folder is open.
    #[cfg(windows)]
    let created = std::fs::create_dir(path);
    match created {
        // Another session created it first; it is checked like any other.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        result => result.map_err(|error| SessionError::io(path, &error)),
    }
}

/// Create the private folder `name` in `parent`, whose path is
/// `parent_path`, and open it without following links.
pub(super) fn create_private(parent: &Dir, parent_path: &Path, name: &str) -> io::Result<Dir> {
    parent.create_dir_with(
        name,
        &super::super::destination::private_directory_builder(),
    )?;
    let directory = parent.open_dir_nofollow(name)?;
    #[cfg(unix)]
    {
        let _ = parent_path;
        // The umask can take away the owner's own bits; set them exactly.
        make_private(&directory)?;
        #[cfg(target_os = "macos")]
        arcforge_platform_fs::clear_staging_acl(&directory)?;
    }
    #[cfg(windows)]
    {
        // The root's protected entry is inherited; set it explicitly too,
        // in case something changed the root's list while it was open.
        let security = arcforge_platform_fs::open_directory_security(&parent_path.join(name))?;
        same_windows_directory(&security, &directory)?;
        arcforge_platform_fs::make_private_directory(&security)?;
    }
    Ok(directory)
}

#[cfg(unix)]
fn make_private(directory: &Dir) -> io::Result<()> {
    let mode = rustix::fs::Mode::from_raw_mode(0o700);
    // cap-std holds Linux directories as O_PATH handles, which fchmod
    // rejects with EBADF. "." opened through the handle is the same
    // folder, without a path lookup another process could redirect.
    #[cfg(target_os = "linux")]
    let changed = match directory.open(".") {
        Ok(readable) => rustix::fs::fchmod(&readable, mode),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            use std::os::fd::{AsFd as _, AsRawFd as _};
            // A folder its owner cannot read: change the mode through the
            // kernel's link to the held descriptor.
            let entry = directory.as_fd().as_raw_fd().to_string();
            rustix_linux_procfs::proc_self_fd().and_then(|links| {
                rustix::fs::chmodat(links, entry.as_str(), mode, rustix::fs::AtFlags::empty())
            })
        }
        Err(error) => return Err(error),
    };
    // FreeBSD's O_PATH handles support a mode change on the descriptor
    // itself through fchmodat with AT_EMPTY_PATH.
    #[cfg(target_os = "freebsd")]
    let changed = rustix::fs::chmodat(directory, "", mode, rustix::fs::AtFlags::EMPTY_PATH);
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let changed = rustix::fs::fchmod(directory, mode);
    Ok(changed?)
}

/// Refuse when two handles opened by path name different folders, which
/// means the path was replaced in between.
#[cfg(windows)]
fn same_windows_directory(security: &std::fs::File, directory: &Dir) -> io::Result<()> {
    let opened = directory.try_clone()?.into_std_file();
    match (
        arcforge_platform_fs::input_file_identity(security),
        arcforge_platform_fs::input_file_identity(&opened),
    ) {
        (Ok(first), Ok(second)) if first != second => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the folder was replaced while it was opened",
        )),
        // A volume without stable file identifiers cannot be compared.
        (Err(error), _) | (_, Err(error)) if error.kind() != io::ErrorKind::Unsupported => {
            Err(error)
        }
        _ => Ok(()),
    }
}
