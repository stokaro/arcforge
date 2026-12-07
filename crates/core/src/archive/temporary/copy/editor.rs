use std::fs::File;
use std::io::{self, Read as _, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::fs::{Metadata, OpenOptions};
use jiff::tz::TimeZone;
use same_file::Handle;
use sha2::{Digest as _, Sha256};

mod completion;
use super::{
    HASH_LIMIT, Sensitivity, Session, TemporaryCopy, Written, hex, identity, modified_nanos,
    private,
};
use crate::archive::destination::DestinationParent;
use crate::archive::free_space::{SpaceChecked, check_needed, volume_space};
use crate::archive::inputs::{InputStamp, StagedInput};
use crate::archive::provider::StagingZip;
use crate::archive::{ArchiveError, CancellationToken, DownloadMark};
pub(super) use completion::completion_binding;
pub use completion::record_editor_save;

const HASH_BUFFER_SIZE: usize = 64 * 1024;
const MIN_FINGERPRINT_REFRESH_INTERVAL: Duration = Duration::from_secs(5);
const FINGERPRINT_REFRESH_BYTES_PER_SECOND: u64 = 4 * 1024 * 1024;

/// A read-only reference to the copy handed to an editor. The original
/// `TemporaryCopy` still owns its lifetime and cleanup.
#[derive(Clone)]
pub struct EditorCopy {
    session: Arc<Session>,
    payload: PathBuf,
    original: Written,
    sensitivity: Sensitivity,
    download_mark: Option<DownloadMark>,
    completion_binding: Option<String>,
}

/// One version of the file at the exact name handed to the editor.
#[derive(Clone)]
pub struct EditorVersion {
    stamp: InputStamp,
    digest: Option<[u8; 32]>,
    digest_checked_at: Instant,
    original: Option<bool>,
    receipt: Option<[u8; 32]>,
}

impl EditorVersion {
    #[cfg(test)]
    pub(in super::super) fn with_stamp_of(mut self, current: &Self, digest_age: Duration) -> Self {
        self.stamp = current.stamp;
        self.digest_checked_at = Instant::now() - digest_age;
        self
    }

    #[cfg(test)]
    pub(in super::super) fn digest_checked_at(&self) -> Instant {
        self.digest_checked_at
    }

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

    pub fn size(&self) -> u64 {
        self.stamp.size()
    }

    /// A cooperating editor reported completion for this exact version.
    pub fn completed(&self) -> bool {
        self.receipt.is_some() && self.receipt == self.digest
    }
}

impl TemporaryCopy {
    pub fn editor_copy(&self) -> EditorCopy {
        EditorCopy {
            session: Arc::clone(&self.session),
            payload: self.payload(),
            original: self.details.record.written.clone(),
            sensitivity: self.sensitivity(),
            download_mark: self.details.download_mark.clone(),
            completion_binding: self.details.record.completion_binding.clone(),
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

    /// A matching file stamp can survive a quick rewrite. Read small files on
    /// each observation and periodically recheck larger fingerprints even when
    /// the stamp stays fixed. `previous` is for this copy only.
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
        let receipt = self.completion_digest(stamp, &metadata);
        let refresh_interval =
            Duration::from_secs(size.div_ceil(FINGERPRINT_REFRESH_BYTES_PER_SECOND))
                .max(MIN_FINGERPRINT_REFRESH_INTERVAL);
        let cached = previous.filter(|old| {
            size > HASH_BUFFER_SIZE as u64
                && size <= HASH_LIMIT
                && old.digest.is_some()
                && stamp.change_time.is_some()
                && same_stamp(stamp, old.stamp)
                // A stale receipt can keep matching the stamp after a
                // rewrite. Refresh once when the receipt itself changes.
                && receipt == old.receipt
                && old.digest_checked_at.elapsed() < refresh_interval
        });
        let (digest, digest_checked_at) = if let Some(old) = cached {
            (old.digest, old.digest_checked_at)
        } else if size <= HASH_LIMIT {
            let Some(digest) = read_version(&mut file, size, &mut io::sink(), cancel, &mut |_| {})?
            else {
                return Ok(None);
            };
            (Some(digest), Instant::now())
        } else {
            (receipt, Instant::now())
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
            digest_checked_at,
            original,
            receipt,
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
        let Some((mut file, metadata)) = self.open_version(expected, cancel)? else {
            return Ok(None);
        };
        let folder = self
            .session
            .private_folder("editor-edit", self.sensitivity)?;
        check_needed(volume_space(folder.dir()), metadata.len())?;
        let name = "contents";
        let mut output = SpaceChecked::new(folder.dir().create(name)?.into_std());
        if !self.write_approved(
            &mut file,
            metadata.len(),
            expected,
            &mut output,
            cancel,
            progress,
        )? {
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

    /// Save a checked editor version to a new file without moving the editor
    /// copy or replacing any file at the chosen destination.
    pub fn export_version(
        &self,
        expected: &EditorVersion,
        destination: &Path,
        cancel: &CancellationToken,
    ) -> Result<bool, ArchiveError> {
        let Some((mut file, metadata)) = self.open_version(expected, cancel)? else {
            return Ok(false);
        };
        let target = DestinationParent::open_file(destination, "choose a new filename")?;
        target.refuse_stage_name(&target.leaf)?;
        #[cfg(windows)]
        if crate::archive::extraction::reserved_device_name(&target.leaf.to_string_lossy()) {
            return Err(ArchiveError::InvalidDestination(
                "choose a regular filename".into(),
            ));
        }
        match target.parent.symlink_metadata(&target.leaf) {
            Ok(_) => return Err(target.exists_error()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        check_needed(volume_space(&target.parent), metadata.len())?;
        let stage = StagingZip::new(&target)?;
        let output = stage.create_file()?;
        if let Some(mark) = &self.download_mark {
            stage.mark_export_file(&output, mark)?;
        }
        let mut output = SpaceChecked::new(output.into_std());
        if !self.write_approved(
            &mut file,
            metadata.len(),
            expected,
            &mut output,
            cancel,
            &mut |_| {},
        )? {
            return Ok(false);
        }
        let output = output.finish()?;
        if let Ok(modified) = metadata.modified() {
            output.set_modified(modified)?;
        }
        crate::durable::sync_all(&output)?;
        let identity = Handle::from_file(output)?;
        cancel.check()?;
        stage.publish(&identity)?;
        Ok(true)
    }

    fn open_version(
        &self,
        expected: &EditorVersion,
        cancel: &CancellationToken,
    ) -> Result<Option<(File, std::fs::Metadata)>, ArchiveError> {
        cancel.check()?;
        let Some(file) = self.open_payload()? else {
            return Ok(None);
        };
        let metadata = file.metadata()?;
        let comparable = Metadata::from_just_metadata(metadata.clone());
        let stamp = InputStamp::from_file(&file, &comparable)?;
        Ok(same_stamp(expected.stamp, stamp).then_some((file, metadata)))
    }

    fn write_approved(
        &self,
        file: &mut File,
        size: u64,
        expected: &EditorVersion,
        output: &mut impl Write,
        cancel: &CancellationToken,
        progress: &mut impl FnMut(u64),
    ) -> Result<bool, ArchiveError> {
        let Some(digest) = read_version(file, size, output, cancel, progress)? else {
            return Ok(false);
        };
        cancel.check()?;
        let Some(named) = self.open_payload()? else {
            return Ok(false);
        };
        Ok(expected.digest.is_none_or(|expected| expected == digest)
            && same_stamp(expected.stamp, read_stamp(file)?)
            && same_stamp(expected.stamp, read_stamp(&named)?))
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

    fn open_payload(&self) -> Result<Option<File>, ArchiveError> {
        match self.open_owned_payload() {
            Ok(file) => Ok(Some(file)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::IsADirectory => {
                Err(ArchiveError::Unsupported(
                    "The editor saved a document package. Use Save As in the editor to keep the package outside ArcForge.".into(),
                ))
            }
            Err(error) => Err(error.into()),
        }
    }

    fn open_owned_payload(&self) -> io::Result<File> {
        open_regular_at(self.session.dir()?.as_ref(), &self.payload)
    }
}

fn open_regular_at(root: &cap_std::fs::Dir, relative: &Path) -> io::Result<File> {
    let mut directory = root.try_clone()?;
    let (Some(parent), Some(name)) = (relative.parent(), relative.file_name()) else {
        return Err(io::Error::other("the temporary copy has no file name"));
    };
    for component in parent.components() {
        let Component::Normal(name) = component else {
            return Err(io::Error::other("the temporary copy path is not relative"));
        };
        directory = open_folder(&directory, name)?;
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

fn open_folder(root: &cap_std::fs::Dir, name: &std::ffi::OsStr) -> io::Result<cap_std::fs::Dir> {
    let metadata = root.symlink_metadata(name)?;
    if private::is_link(&metadata) || !metadata.is_dir() {
        return Err(io::Error::other("the temporary copy folder was replaced"));
    }
    root.open_dir_nofollow(name)
}

fn check_regular(metadata: &Metadata) -> io::Result<()> {
    if metadata.is_dir() && !private::is_link(metadata) {
        return Err(io::Error::from(io::ErrorKind::IsADirectory));
    }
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
    let mut buffer = vec![0; HASH_BUFFER_SIZE];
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
