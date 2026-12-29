use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[cfg(not(unix))]
use cap_fs_ext::DirExt;
use cap_std::fs::{Dir, DirBuilder};
use same_file::Handle;

use super::ArchiveError;
use super::folder;

/// Keep a refusal at the chosen extraction folder distinct from a
/// failure reading the source, decoding a member or writing an output.
/// The Mac can offer a new folder before any output has been created.
pub(super) fn extraction_folder_error(error: std::io::Error) -> ArchiveError {
    #[cfg(target_os = "macos")]
    if matches!(
        error.kind(),
        std::io::ErrorKind::PermissionDenied
            | std::io::ErrorKind::ReadOnlyFilesystem
            | std::io::ErrorKind::NotFound
            | std::io::ErrorKind::NotADirectory
    ) {
        return ArchiveError::InvalidDestination(format!(
            "cannot use the selected folder ({error})"
        ));
    }
    error.into()
}

pub(super) struct DestinationParent {
    pub path: PathBuf,
    pub parent_path: PathBuf,
    pub leaf: OsString,
    pub parent: Dir,
    identity: Handle,
}

impl DestinationParent {
    pub fn open_file(destination: &Path, description: &str) -> Result<Self, ArchiveError> {
        // Path's component API removes a trailing separator or dot. A
        // file transaction must not publish under that stripped spelling.
        let final_component = destination
            .as_os_str()
            .as_encoded_bytes()
            .rsplit(|&byte| byte == b'/' || (cfg!(windows) && byte == b'\\'))
            .next()
            .unwrap_or_default();
        if matches!(final_component, b"" | b"." | b"..") {
            return Err(ArchiveError::InvalidDestination(description.into()));
        }
        Self::open_with(destination, description, ArchiveError::from)
    }

    pub fn open(destination: &Path, description: &str) -> Result<Self, ArchiveError> {
        Self::open_with(destination, description, extraction_folder_error)
    }

    fn open_with(
        destination: &Path,
        description: &str,
        folder_error: fn(std::io::Error) -> ArchiveError,
    ) -> Result<Self, ArchiveError> {
        let invalid = || ArchiveError::InvalidDestination(description.into());
        if destination.as_os_str().is_empty() {
            return Err(invalid());
        }
        let path = if destination.is_absolute() {
            destination.to_owned()
        } else {
            std::env::current_dir()?.join(destination)
        };
        let leaf = path.file_name().ok_or_else(invalid)?.to_owned();
        let parent_path = path.parent().ok_or_else(invalid)?.to_owned();
        let parent = folder::open(&parent_path).map_err(folder_error)?;
        let identity = directory_identity(&parent)?;
        Ok(Self {
            path,
            parent_path,
            leaf,
            parent,
            identity,
        })
    }

    /// Refuse a new file named `leaf` in this folder when the name is one
    /// ArcForge keeps for its extraction stages, as an extracted entry's
    /// is refused.
    pub fn refuse_stage_name(&self, leaf: &std::ffi::OsStr) -> Result<(), ArchiveError> {
        if super::extraction::reserved_stage_name(leaf) {
            return Err(ArchiveError::InvalidDestination(format!(
                "“{}” is a name ArcForge keeps for its extraction stages; choose another name",
                self.parent_path.join(leaf).display()
            )));
        }
        Ok(())
    }

    pub fn exists_error(&self) -> ArchiveError {
        ArchiveError::DestinationExists(self.path.to_string_lossy().into_owned())
    }

    /// Use another validated filename in the same opened directory.
    pub fn sibling(&self, filename: impl AsRef<std::ffi::OsStr>) -> Result<Self, ArchiveError> {
        let filename = filename.as_ref();
        let parent = self.parent.try_clone()?;
        let identity = directory_identity(&parent)?;
        Ok(Self {
            path: self.parent_path.join(filename),
            parent_path: self.parent_path.clone(),
            leaf: OsString::from(filename),
            parent,
            identity,
        })
    }

    /// Fail with [`ArchiveError::DestinationChanged`] unless the parent
    /// path still names the opened parent folder, links followed as when
    /// it was opened.
    pub fn verify_parent(&self) -> Result<(), ArchiveError> {
        // One `stat` on Unix: an extraction checks this before each entry.
        #[cfg(unix)]
        let same = path_is(&self.parent_path, &self.identity);
        #[cfg(not(unix))]
        let same = {
            let current =
                folder::open(&self.parent_path).map_err(|_| ArchiveError::DestinationChanged)?;
            directory_identity(&current)? == self.identity
        };
        if !same {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }

    /// Fail with [`ArchiveError::DestinationChanged`] unless the parent
    /// path is unchanged and `leaf` in the opened parent folder is still the
    /// folder `identity` was taken of, and not a link to it.
    pub fn verify_directory(&self, leaf: &Path, identity: &Handle) -> Result<(), ArchiveError> {
        self.verify_parent()?;
        #[cfg(unix)]
        let same = self
            .parent
            .symlink_metadata(leaf)
            .is_ok_and(|current| is_identity(&current, identity));
        #[cfg(not(unix))]
        let same = {
            let current = self
                .parent
                .open_dir_nofollow(leaf)
                .map_err(|_| ArchiveError::DestinationChanged)?;
            directory_identity(&current)? == *identity
        };
        if !same {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }
}

impl DestinationParent {
    /// Flush the parent directory after a rename or link so the new entry
    /// survives power loss on Unix filesystems that honor directory fsync.
    /// Windows offers no portable directory flush through std.
    pub fn sync_parent(&self) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            // cap-std holds Linux directories as O_PATH handles, which fsync
            // rejects with EBADF. Open the same directory for reading instead.
            match self.parent.open(".") {
                Ok(readable) => crate::durable::sync_all(&readable.into_std()),
                // A folder that may only be searched is flushed through its
                // own handle.
                Err(error) if folder::not_granted(&error) => {
                    crate::durable::sync_all(&self.parent.try_clone()?.into_std_file())
                }
                Err(error) => Err(error),
            }
        }
        #[cfg(not(unix))]
        {
            Ok(())
        }
    }
}

pub(super) fn directory_identity(directory: &Dir) -> Result<Handle, ArchiveError> {
    Ok(Handle::from_file(directory.try_clone()?.into_std_file())?)
}

/// Whether `directory` is the folder `identity` was taken of. On Unix this
/// reads its device and inode without opening a second handle.
pub(super) fn is_directory(directory: &Dir, identity: &Handle) -> Result<bool, ArchiveError> {
    #[cfg(unix)]
    {
        Ok(is_identity(&directory.dir_metadata()?, identity))
    }
    #[cfg(not(unix))]
    {
        Ok(directory_identity(directory)? == *identity)
    }
}

/// Whether `left` and `right` are the same folder.
#[cfg(any(not(unix), test))]
pub(super) fn same_directory(left: &Dir, right: &Dir) -> Result<bool, ArchiveError> {
    #[cfg(unix)]
    {
        use cap_std::fs::MetadataExt;
        let (left, right) = (left.dir_metadata()?, right.dir_metadata()?);
        Ok((left.dev(), left.ino()) == (right.dev(), right.ino()))
    }
    #[cfg(not(unix))]
    {
        Ok(directory_identity(left)? == directory_identity(right)?)
    }
}

/// Whether `path`, links followed, names the file `identity` was taken
/// of. One `stat`.
#[cfg(unix)]
pub(super) fn path_is(path: &Path, identity: &Handle) -> bool {
    std::fs::metadata(path).is_ok_and(|current| is_identity(&current, identity))
}

/// Whether `metadata` is of the file `identity` was taken of: the same
/// device and inode, which is what [`Handle`] compares on Unix.
#[cfg(unix)]
fn is_identity(metadata: &impl UnixMetadata, identity: &Handle) -> bool {
    metadata.device_and_inode() == (identity.dev(), identity.ino())
}

/// The device and inode of std's and cap-std's metadata, both read from
/// the same `stat` fields as [`Handle`]'s.
#[cfg(unix)]
trait UnixMetadata {
    fn device_and_inode(&self) -> (u64, u64);
}

#[cfg(unix)]
impl UnixMetadata for std::fs::Metadata {
    fn device_and_inode(&self) -> (u64, u64) {
        use std::os::unix::fs::MetadataExt;
        (self.dev(), self.ino())
    }
}

#[cfg(unix)]
impl UnixMetadata for cap_std::fs::Metadata {
    fn device_and_inode(&self) -> (u64, u64) {
        use cap_std::fs::MetadataExt;
        (self.dev(), self.ino())
    }
}

/// The permissions of any new file, from which the system takes the umask.
pub(super) const NEW_FILE: u32 = 0o666;

pub(super) fn private_directory_builder() -> DirBuilder {
    directory_builder(0o700)
}

/// A folder with the permissions `mode`, from which the system takes the
/// umask, or to which it adds the default ACL of the parent.
pub(super) fn directory_builder(#[cfg_attr(not(unix), allow(unused))] mode: u32) -> DirBuilder {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    {
        use cap_std::fs::DirBuilderExt;
        builder.mode(mode);
    }
    builder.recursive(false);
    builder
}
