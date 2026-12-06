use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Component, PathBuf};
use std::sync::Arc;

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::fs::{Metadata, OpenOptions};
use sha2::{Digest as _, Sha256};

use super::{HASH_LIMIT, Session, TemporaryCopy, Written, hex, identity, modified_nanos, private};
use crate::archive::inputs::InputStamp;
use crate::archive::{ArchiveError, CancellationToken};

/// A read-only reference to the copy handed to an editor. The original
/// `TemporaryCopy` still owns its lifetime and cleanup.
#[derive(Clone)]
pub struct EditorCopy {
    session: Arc<Session>,
    payload: PathBuf,
    original: Written,
}

/// One version of the file at the exact name handed to the editor.
#[derive(Clone)]
pub struct EditorVersion {
    stamp: InputStamp,
    digest: Option<[u8; 32]>,
    original: bool,
}

impl EditorVersion {
    pub fn is_original(&self) -> bool {
        self.original
    }

    /// Treat a repeated save of identical bytes as the same edit when the
    /// file is small enough to fingerprint in the background.
    pub fn same_contents(&self, other: &Self) -> bool {
        match (self.digest, other.digest) {
            (Some(left), Some(right)) => left == right,
            _ => self.same_version(other),
        }
    }

    pub fn same_version(&self, other: &Self) -> bool {
        same_stamp(self.stamp, other.stamp) && self.digest == other.digest
    }
}

impl TemporaryCopy {
    pub fn editor_copy(&self) -> EditorCopy {
        EditorCopy {
            session: Arc::clone(&self.session),
            payload: self.payload(),
            original: self.details.record.written.clone(),
        }
    }
}

impl EditorCopy {
    /// Read the editor's current file on a worker. `None` means it is missing
    /// or changed while we read it. Large files use metadata during polling.
    pub fn observe(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Option<EditorVersion>, ArchiveError> {
        cancel.check()?;
        let Some(mut file) = self.open_payload()? else {
            return Ok(None);
        };
        let metadata = file.metadata()?;
        let size = metadata.len();
        let stamp = InputStamp::from_file(&file, &Metadata::from_just_metadata(metadata.clone()))?;
        let digest = if size <= HASH_LIMIT {
            let Some(digest) = digest_version(&mut file, size, cancel)? else {
                return Ok(None);
            };
            Some(digest)
        } else {
            None
        };
        cancel.check()?;
        let Some(named) = self.open_payload()? else {
            return Ok(None);
        };
        if !same_stamp(stamp, read_stamp(&file)?) || !same_stamp(stamp, read_stamp(&named)?) {
            return Ok(None);
        }
        let original = match (self.original.sha256.as_deref(), digest.as_ref()) {
            (Some(expected), Some(digest)) => expected == hex(digest),
            _ => {
                size == self.original.size
                    && modified_nanos(&metadata) == self.original.modified
                    && (self.original.identity.is_none()
                        || identity(&file, &metadata) == self.original.identity)
            }
        };
        Ok(Some(EditorVersion {
            stamp,
            digest,
            original,
        }))
    }

    fn open_payload(&self) -> io::Result<Option<File>> {
        match self.open_owned_payload() {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn open_owned_payload(&self) -> io::Result<File> {
        let mut directory = self.session.dir()?.try_clone()?;
        let (Some(parent), Some(name)) = (self.payload.parent(), self.payload.file_name()) else {
            return Err(io::Error::other("the temporary copy has no file name"));
        };
        for component in parent.components() {
            let Component::Normal(name) = component else {
                return Err(io::Error::other("the temporary copy path is not relative"));
            };
            let metadata = directory.symlink_metadata(name)?;
            if private::is_link(&metadata) || !metadata.is_dir() {
                return Err(io::Error::other("the temporary copy folder was replaced"));
            }
            directory = directory.open_dir_nofollow(name)?;
        }
        check_regular(&directory.symlink_metadata(name)?)?;
        let mut options = OpenOptions::new();
        options.read(true).follow(FollowSymlinks::No);
        #[cfg(unix)]
        cap_std::fs::OpenOptionsExt::custom_flags(
            &mut options,
            rustix::fs::OFlags::NONBLOCK.bits() as i32,
        );
        let file = directory.open_with(name, &options)?;
        check_regular(&file.metadata()?)?;
        Ok(file.into_std())
    }
}

fn check_regular(metadata: &Metadata) -> io::Result<()> {
    if private::is_link(metadata)
        || !metadata.is_file()
        || cap_fs_ext::MetadataExt::nlink(metadata) > 1
    {
        return Err(io::Error::other(
            "the temporary copy must be a regular file without links",
        ));
    }
    Ok(())
}

fn read_stamp(file: &File) -> io::Result<InputStamp> {
    let metadata = Metadata::from_just_metadata(file.metadata()?);
    InputStamp::from_file(file, &metadata)
}

fn same_stamp(before: InputStamp, after: InputStamp) -> bool {
    before == after && before.change_time == after.change_time
}

fn digest_version(
    file: &mut File,
    expected_size: u64,
    cancel: &CancellationToken,
) -> Result<Option<[u8; 32]>, ArchiveError> {
    // Read one byte beyond the observed end to detect a growing file. The
    // caller bounds expected_size by HASH_LIMIT before entering this loop.
    let mut reader = file.take(expected_size + 1);
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        cancel.check()?;
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => digest.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok((reader.limit() == 1).then(|| digest.finalize().into()))
}
