use std::ffi::OsString;
use std::path::{Path, PathBuf};

use cap_fs_ext::DirExt;
use cap_std::fs::{Dir, DirBuilder};
use same_file::Handle;

use super::ArchiveError;
use super::folder;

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
        Self::open(destination, description)
    }

    pub fn open(destination: &Path, description: &str) -> Result<Self, ArchiveError> {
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
        let parent = folder::open(&parent_path)?;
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
    pub fn sibling(&self, filename: &str) -> Result<Self, ArchiveError> {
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

    pub fn verify_parent(&self) -> Result<(), ArchiveError> {
        let current =
            folder::open(&self.parent_path).map_err(|_| ArchiveError::DestinationChanged)?;
        if directory_identity(&current)? != self.identity {
            return Err(ArchiveError::DestinationChanged);
        }
        Ok(())
    }

    pub fn verify_directory(&self, leaf: &Path, identity: &Handle) -> Result<(), ArchiveError> {
        self.verify_parent()?;
        let current = self
            .parent
            .open_dir_nofollow(leaf)
            .map_err(|_| ArchiveError::DestinationChanged)?;
        if directory_identity(&current)? != *identity {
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

pub(super) fn private_directory_builder() -> DirBuilder {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    {
        use cap_std::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(false);
    builder
}
