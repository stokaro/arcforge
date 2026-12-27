//! Whether a file changed while an archive was opened from it.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::super::ArchiveError;
use super::look_failed;

/// A file as it was at a moment. An open takes it before its first read, and compares
/// it when the open fails: what another program writes meanwhile reads as a damaged
/// archive or as none, and the user could throw away a good one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileState {
    path: PathBuf,
    state: State,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct State {
    len: u64,
    modified: Option<SystemTime>,
    /// The volume and, where a file keeps its number after it was closed (#1134),
    /// that number.
    #[cfg(unix)]
    identity: (u64, Option<u64>),
}

impl State {
    fn of(metadata: &std::fs::Metadata) -> Self {
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            identity: {
                use super::super::stamp::{inode, makes_up_identities};
                use std::os::unix::fs::MetadataExt as _;
                let volume = metadata.dev();
                let lasts = !makes_up_identities(volume);
                (volume, lasts.then(|| inode(metadata.ino())))
            },
        }
    }
}

impl FileState {
    /// The file at `path` now.
    pub fn of(path: &Path) -> std::io::Result<Self> {
        Ok(Self::new(path, &std::fs::metadata(path)?))
    }

    pub(in crate::archive) fn new(path: &Path, metadata: &std::fs::Metadata) -> Self {
        Self {
            path: path.to_owned(),
            state: State::of(metadata),
        }
    }

    /// Fail with [`ArchiveError::SourceChanged`] when the file is another one by now,
    /// and with the error of the disk when nothing can be said about it.
    pub(in crate::archive) fn check(&self) -> Result<(), ArchiveError> {
        let metadata =
            std::fs::metadata(&self.path).map_err(|error| look_failed(&self.path, true, error))?;
        if metadata.is_file() && State::of(&metadata) == self.state {
            Ok(())
        } else {
            Err(ArchiveError::SourceChanged)
        }
    }

    /// `error` of the open, or that the file changed since.
    pub(in crate::archive) fn or_changed(&self, error: ArchiveError) -> ArchiveError {
        error.after_a_look(|| self.check())
    }
}
