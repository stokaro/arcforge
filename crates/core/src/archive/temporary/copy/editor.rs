use std::fs::File;
use std::io::{self, Read as _, Write};
use std::path::{Component, PathBuf};
use std::sync::Arc;

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::fs::{Metadata, OpenOptions};
use jiff::tz::TimeZone;
use sha2::{Digest as _, Sha256};

use super::{
    HASH_LIMIT, Sensitivity, Session, TemporaryCopy, Written, hex, identity, modified_nanos,
    private,
};
use crate::archive::free_space::{SpaceChecked, check_needed, volume_space};
use crate::archive::inputs::{InputStamp, StagedInput};
use crate::archive::{ArchiveError, CancellationToken};

/// A read-only reference to the copy handed to an editor. The original
/// `TemporaryCopy` still owns its lifetime and cleanup.
#[derive(Clone)]
pub struct EditorCopy {
    session: Arc<Session>,
    payload: PathBuf,
    original: Written,
    sensitivity: Sensitivity,
}

/// One version of the file at the exact name handed to the editor.
#[derive(Clone)]
pub struct EditorVersion {
    stamp: InputStamp,
    digest: Option<[u8; 32]>,
    original: Option<bool>,
}

impl EditorVersion {
    /// `None` when a large file has no usable change-time baseline and its
    /// other metadata still matches what ArcForge handed to the editor.
    pub fn matches_original(&self) -> Option<bool> {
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
            sensitivity: self.sensitivity(),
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
        self.observe_after(None, cancel)
    }

    /// Reuse a previous fingerprint only when a reliable file change time
    /// and the rest of the stamp agree. `previous` is for this copy only.
    pub fn observe_after(
        &self,
        previous: Option<&EditorVersion>,
        cancel: &CancellationToken,
    ) -> Result<Option<EditorVersion>, ArchiveError> {
        cancel.check()?;
        let Some(mut file) = self.open_payload()? else {
            return Ok(None);
        };
        let metadata = file.metadata()?;
        let size = metadata.len();
        let stamp = InputStamp::from_file(&file, &Metadata::from_just_metadata(metadata.clone()))?;
        let cached =
            previous.filter(|old| stamp.change_time.is_some() && same_stamp(stamp, old.stamp));
        let digest = if let Some(old) = cached {
            old.digest
        } else if size <= HASH_LIMIT {
            let Some(digest) = read_version(&mut file, size, &mut io::sink(), cancel, &mut |_| {})?
            else {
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
        let original = self.matches_original(&file, &metadata, stamp, digest.as_ref());
        Ok(Some(EditorVersion {
            stamp,
            digest,
            original,
        }))
    }

    /// Stage the approved version from a private file that the editor never
    /// handles. A missing or newer editor save invalidates the approval.
    /// The caller validates the intended archive and entry before applying the
    /// input. `progress` gets the number of bytes pinned so far.
    pub fn stage_version(
        &self,
        expected: &EditorVersion,
        cancel: &CancellationToken,
        progress: &mut impl FnMut(u64),
    ) -> Result<Option<StagedInput>, ArchiveError> {
        cancel.check()?;
        if expected.matches_original() == Some(true) {
            return Ok(None);
        }
        let Some(mut file) = self.open_payload()? else {
            return Ok(None);
        };
        let metadata = file.metadata()?;
        let comparable = Metadata::from_just_metadata(metadata.clone());
        let stamp = InputStamp::from_file(&file, &comparable)?;
        if !same_stamp(expected.stamp, stamp) {
            return Ok(None);
        }
        let size = metadata.len();
        let folder = self
            .session
            .private_folder("editor-edit", self.sensitivity)?;
        check_needed(volume_space(folder.dir()), size)?;
        let name = "contents";
        let mut output = SpaceChecked::new(folder.dir().create(name)?.into_std());
        let Some(digest) = read_version(&mut file, size, &mut output, cancel, progress)? else {
            return Ok(None);
        };
        cancel.check()?;
        let Some(named) = self.open_payload()? else {
            return Ok(None);
        };
        if expected.digest.is_some_and(|expected| expected != digest)
            || !same_stamp(stamp, read_stamp(&file)?)
            || !same_stamp(stamp, read_stamp(&named)?)
        {
            return Ok(None);
        }

        let output = output.finish()?;
        if let Ok(modified) = metadata.modified() {
            output.set_modified(modified)?;
        }
        crate::durable::sync_all(&output)?;
        let metadata = Metadata::from_just_metadata(output.metadata()?);
        let stamp = InputStamp::from_file(&output, &metadata)?;
        let input = StagedInput::new(
            folder.path().join(name),
            &metadata,
            &TimeZone::system(),
            stamp,
        );
        drop(output);
        Ok(Some(input.with_private_folder(folder)))
    }

    fn matches_original(
        &self,
        file: &File,
        metadata: &std::fs::Metadata,
        stamp: InputStamp,
        digest: Option<&[u8; 32]>,
    ) -> Option<bool> {
        if let (Some(expected), Some(digest)) = (self.original.sha256.as_deref(), digest) {
            return Some(expected == hex(digest));
        }
        if metadata.len() != self.original.size
            || modified_nanos(metadata) != self.original.modified
            || (self.original.identity.is_some()
                && identity(file, metadata) != self.original.identity)
        {
            return Some(false);
        }
        Some(self.original.change_time? == stamp.change_time?)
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

fn read_version(
    file: &mut File,
    expected_size: u64,
    output: &mut impl Write,
    cancel: &CancellationToken,
    progress: &mut impl FnMut(u64),
) -> Result<Option<[u8; 32]>, ArchiveError> {
    // Read one byte beyond the observed end to detect a growing file.
    let limit = expected_size
        .checked_add(1)
        .ok_or_else(|| ArchiveError::Io("the editor's file size cannot be represented".into()))?;
    let mut reader = file.take(limit);
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        cancel.check()?;
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                if reader.limit() == 0 {
                    return Ok(None);
                }
                digest.update(&buffer[..read]);
                output.write_all(&buffer[..read])?;
                progress(limit - reader.limit());
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok((reader.limit() == 1).then(|| digest.finalize().into()))
}
