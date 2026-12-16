use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::fs::{Metadata, OpenOptions};
use jiff::tz::TimeZone;
use same_file::Handle;
use sha2::{Digest as _, Sha256};

mod completion;
use super::super::RecoverySaveMarker;
use super::{
    CopyRecord, LiveRecovery, Sensitivity, Session, TemporaryCopy, Written,
    dragged_source_unchanged, hex, identity, modified_nanos, observed_file, private, sha256,
};
use crate::archive::destination::DestinationParent;
use crate::archive::free_space::{SpaceChecked, check_needed, volume_space};
use crate::archive::inputs::{InputStamp, StagedInput};
use crate::archive::provider::StagingZip;
use crate::archive::{ArchiveError, CancellationToken, DownloadMark};
pub(in crate::archive::temporary) use completion::completion_binding;
pub use completion::record_editor_save;

const HASH_BUFFER_SIZE: usize = 64 * 1024;
const MAX_PROBE_BYTES: u64 = 32 * 1024 * 1024;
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
    dragged_record: Option<Box<CopyRecord>>,
    live_recovery: Arc<Mutex<Option<LiveRecovery>>>,
}

/// One version of the file at the exact name handed to the editor.
#[derive(Clone)]
pub struct EditorVersion {
    stamp: InputStamp,
    fingerprint: Fingerprint,
    original: Option<bool>,
    receipt: Option<[u8; 32]>,
}

#[derive(Clone)]
enum Fingerprint {
    Reading(Box<FingerprintRead>),
    Checked { digest: [u8; 32], at: Instant },
}

impl Fingerprint {
    fn checked(digest: [u8; 32]) -> Self {
        Self::Checked {
            digest,
            at: Instant::now(),
        }
    }

    fn digest(&self) -> Option<[u8; 32]> {
        match self {
            Self::Reading(_) => None,
            Self::Checked { digest, .. } => Some(*digest),
        }
    }
}

#[derive(Clone, Default)]
struct FingerprintRead {
    offset: u64,
    hash: Sha256,
}

impl EditorVersion {
    #[cfg(test)]
    pub(in super::super) fn with_stamp_of(mut self, current: &Self, digest_age: Duration) -> Self {
        self.stamp = current.stamp;
        if let Fingerprint::Checked { at, .. } = &mut self.fingerprint {
            *at = Instant::now() - digest_age;
        }
        self
    }

    #[cfg(test)]
    pub(in super::super) fn digest_checked_at(&self) -> Instant {
        let Fingerprint::Checked { at, .. } = &self.fingerprint else {
            panic!("the full fingerprint has not been checked");
        };
        *at
    }

    /// `None` until the worker has checked the complete contents.
    pub fn matches_original(&self) -> Option<bool> {
        self.original
    }

    /// Full file contents have been read.
    pub fn has_fingerprint(&self) -> bool {
        self.fingerprint.digest().is_some()
    }

    /// Treat a repeated save of identical checked bytes as the same edit.
    pub fn same_contents(&self, other: &Self) -> bool {
        self.fingerprint
            .digest()
            .is_some_and(|digest| Some(digest) == other.fingerprint.digest())
    }

    pub fn same_version(&self, other: &Self) -> bool {
        same_stamp(self.stamp, other.stamp) && self.same_contents(other)
    }

    pub fn size(&self) -> u64 {
        self.stamp.size()
    }

    /// A cooperating editor reported completion for this exact version.
    pub fn completed(&self) -> bool {
        self.receipt
            .is_some_and(|receipt| Some(receipt) == self.fingerprint.digest())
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
            dragged_record: (self.details.can_replace
                && self.details.record.dragged_out_at.is_some())
            .then(|| Box::new(self.details.record.clone())),
            live_recovery: Arc::clone(&self.live_recovery),
        }
    }
}

impl EditorCopy {
    /// Whether a closed archive is still the exact backing source from the
    /// drag, or from the last Save that wrote this copy's version into it.
    /// None means this copy cannot reopen an archive. Checks the file
    /// identities on a worker; no archive contents are read.
    pub fn dragged_source_unchanged(&self) -> Option<bool> {
        if self.sensitivity == Sensitivity::Sensitive {
            return None;
        }
        let record = self.dragged_record.as_ref()?;
        // Copy the files out, so the writer is not kept waiting for the
        // lock while they are checked on disk.
        let saved = self
            .live_recovery
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|saved| saved.saved.source_files.clone());
        match saved {
            Some(files) => Some(dragged_source_unchanged(&files)),
            None => record
                .dragged_source
                .as_deref()
                .map(dragged_source_unchanged),
        }
    }

    /// Start reading the editor's current file on a worker. `None` means it
    /// was missing or changed during the read.
    pub fn observe(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Option<EditorVersion>, ArchiveError> {
        self.observe_after(None, cancel)
    }

    /// A matching file stamp can survive a quick rewrite. Read small files on
    /// each observation and periodically recheck larger fingerprints even when
    /// the stamp stays fixed. Each probe reads a bounded part of the file and
    /// resumes with `previous` only if its stamp still matches.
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
        let completion = self.completion_digest(stamp, &metadata);
        let refresh_interval =
            Duration::from_secs(size.div_ceil(FINGERPRINT_REFRESH_BYTES_PER_SECOND))
                .max(MIN_FINGERPRINT_REFRESH_INTERVAL);
        let previous = previous
            .filter(|old| same_stamp(stamp, old.stamp) && old.receipt == completion)
            .map(|old| &old.fingerprint);
        let fingerprint = match previous {
            Some(fingerprint @ Fingerprint::Checked { at, .. })
                if size > HASH_BUFFER_SIZE as u64
                    && stamp.change_time.is_some()
                    && at.elapsed() < refresh_interval =>
            {
                fingerprint.clone()
            }
            previous => {
                let resume = match previous {
                    Some(Fingerprint::Reading(partial)) => partial.clone(),
                    _ => Box::<FingerprintRead>::default(),
                };
                let Some(fingerprint) = fingerprint_part(&mut file, size, resume, cancel)? else {
                    return Ok(None);
                };
                fingerprint
            }
        };
        cancel.check()?;
        let Some(named) = self.open_payload()? else {
            return Ok(None);
        };
        if !same_stamp(stamp, read_stamp(&file)?) || !same_stamp(stamp, read_stamp(&named)?) {
            return Ok(None);
        }
        let digest = fingerprint.digest();
        let original =
            digest.and_then(|digest| self.matches_original(&file, &metadata, stamp, &digest));
        Ok(Some(EditorVersion {
            stamp,
            fingerprint,
            original,
            receipt: completion,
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
        let Some((mut file, metadata, started)) = self.open_version(expected, cancel)? else {
            return Ok(None);
        };
        let written = self
            .dragged_record
            .as_ref()
            .map(|_| observed_file(&file))
            .transpose()?;
        let input = stage_checked_input(&self.session, self.sensitivity, &metadata, |output| {
            self.write_approved(&mut file, started, expected, output, cancel, progress)
        })?;
        let Some(input) = input else {
            return Ok(None);
        };
        let Some((record, mut written)) = self.dragged_record.as_deref().zip(written) else {
            return Ok(Some(input));
        };
        written.sha256 = expected.fingerprint.digest().map(|digest| hex(&digest));
        let marker = RecoverySaveMarker::live(
            &self.session,
            &self.payload,
            record,
            written,
            &self.live_recovery,
        )?;
        Ok(Some(input.with_recovery_save_marker(marker)))
    }

    /// Save a checked editor version to a new file without moving the editor
    /// copy or replacing any file at the chosen destination.
    pub fn export_version(
        &self,
        expected: &EditorVersion,
        destination: &Path,
        cancel: &CancellationToken,
    ) -> Result<bool, ArchiveError> {
        let Some((mut file, metadata, started)) = self.open_version(expected, cancel)? else {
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
            started,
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
    ) -> Result<Option<(File, std::fs::Metadata, InputStamp)>, ArchiveError> {
        cancel.check()?;
        if !expected.has_fingerprint() {
            return Ok(None);
        }
        let Some(file) = self.open_payload()? else {
            return Ok(None);
        };
        let metadata = file.metadata()?;
        let comparable = Metadata::from_just_metadata(metadata.clone());
        let stamp = InputStamp::from_file(&file, &comparable)?;
        // An editor can update file status after saving its data. Bind the
        // approved payload to the same file, size, and mtime here. The stream
        // checks its approved digest and the fresh ctime through completion.
        Ok((expected.stamp == stamp).then_some((file, metadata, stamp)))
    }

    fn write_approved(
        &self,
        file: &mut File,
        started: InputStamp,
        expected: &EditorVersion,
        output: &mut impl Write,
        cancel: &CancellationToken,
        progress: &mut impl FnMut(u64),
    ) -> Result<bool, ArchiveError> {
        let Some(digest) = read_version(file, started.size(), output, cancel, progress)? else {
            return Ok(false);
        };
        cancel.check()?;
        let Some(named) = self.open_payload()? else {
            return Ok(false);
        };
        Ok(expected.fingerprint.digest() == Some(digest)
            && same_stamp(started, read_stamp(file)?)
            && same_stamp(started, read_stamp(&named)?))
    }

    fn matches_original(
        &self,
        file: &File,
        metadata: &std::fs::Metadata,
        stamp: InputStamp,
        digest: &[u8; 32],
    ) -> Option<bool> {
        if let Some(expected) = self.original.sha256.as_deref() {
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

/// The private payload that the recovery scan found changed.
#[derive(Clone)]
pub(in crate::archive::temporary) struct RecoveredEditorVersion {
    stamp: InputStamp,
    pub written: Written,
    sensitivity: Sensitivity,
}

impl RecoveredEditorVersion {
    pub fn observe(
        directory: &cap_std::fs::Dir,
        payload: &Path,
        original_digest: &str,
        sensitivity: Sensitivity,
        hash_budget: &mut u64,
        expired: &dyn Fn() -> bool,
    ) -> Option<Self> {
        let file = open_regular_at(directory, payload).ok()?;
        let stamp = read_stamp(&file).ok()?;
        let mut written = observed_file(&file).ok()?;
        *hash_budget = hash_budget.checked_sub(stamp.size())?;
        let digest = sha256(&file, stamp.size(), expired).ok()??;
        let named = open_regular_at(directory, payload).ok()?;
        if digest == original_digest
            || !same_stamp(stamp, read_stamp(&file).ok()?)
            || !same_stamp(stamp, read_stamp(&named).ok()?)
        {
            return None;
        }
        written.sha256 = Some(digest);
        Some(Self {
            stamp,
            written,
            sensitivity,
        })
    }

    /// Keep the editor's path in place for later recovery.
    pub fn stage(
        &self,
        directory: &cap_std::fs::Dir,
        payload: &Path,
        session: &Arc<Session>,
        cancel: &CancellationToken,
        progress: &mut impl FnMut(u64),
    ) -> Result<Option<StagedInput>, ArchiveError> {
        cancel.check()?;
        let mut file = open_regular_at(directory, payload)?;
        let metadata = file.metadata()?;
        if !same_stamp(self.stamp, read_stamp(&file)?) {
            return Ok(None);
        }
        stage_checked_input(session, self.sensitivity, &metadata, |output| {
            let Some(digest) = read_version(&mut file, metadata.len(), output, cancel, progress)?
            else {
                return Ok(false);
            };
            let named = open_regular_at(directory, payload)?;
            Ok(
                self.written.sha256.as_deref() == Some(hex(&digest).as_str())
                    && same_stamp(self.stamp, read_stamp(&file)?)
                    && same_stamp(self.stamp, read_stamp(&named)?),
            )
        })
    }
}

fn stage_checked_input(
    session: &Arc<Session>,
    sensitivity: Sensitivity,
    metadata: &std::fs::Metadata,
    write: impl FnOnce(&mut SpaceChecked<File>) -> Result<bool, ArchiveError>,
) -> Result<Option<StagedInput>, ArchiveError> {
    let folder = session.private_folder("editor-edit", sensitivity)?;
    check_needed(volume_space(folder.dir()), metadata.len())?;
    let name = "contents";
    let mut output = SpaceChecked::new(folder.dir().create(name)?.into_std());
    if !write(&mut output)? {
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

pub(in crate::archive::temporary) fn open_regular_at(
    root: &cap_std::fs::Dir,
    relative: &Path,
) -> io::Result<File> {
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

fn fingerprint_part(
    file: &mut File,
    size: u64,
    mut reading: Box<FingerprintRead>,
    cancel: &CancellationToken,
) -> Result<Option<Fingerprint>, ArchiveError> {
    let remaining = size - reading.offset;
    let chunk = remaining.min(MAX_PROBE_BYTES);
    let last = chunk == remaining;
    if reading.offset != 0 {
        file.seek(SeekFrom::Start(reading.offset))?;
    }
    if !read_span(
        file,
        chunk,
        last,
        &mut io::sink(),
        &mut reading.hash,
        cancel,
        &mut |_| {},
    )? {
        return Ok(None);
    }
    if last {
        Ok(Some(Fingerprint::checked(reading.hash.finalize().into())))
    } else {
        reading.offset += chunk;
        Ok(Some(Fingerprint::Reading(reading)))
    }
}

pub(super) fn fingerprint_original(
    file: &mut File,
    cancel: &CancellationToken,
) -> Result<[u8; 32], ArchiveError> {
    cancel.check()?;
    let stamp = read_stamp(file)?;
    let digest = read_version(file, stamp.size(), &mut io::sink(), cancel, &mut |_| {})?;
    cancel.check()?;
    let unchanged = same_stamp(stamp, read_stamp(file)?);
    digest
        .filter(|_| unchanged)
        .ok_or(ArchiveError::SourceChanged)
}

fn read_version(
    file: &mut File,
    expected_size: u64,
    output: &mut impl Write,
    cancel: &CancellationToken,
    progress: &mut impl FnMut(u64),
) -> Result<Option<[u8; 32]>, ArchiveError> {
    let mut digest = Sha256::new();
    let complete = read_span(
        file,
        expected_size,
        true,
        output,
        &mut digest,
        cancel,
        progress,
    )?;
    Ok(complete.then(|| digest.finalize().into()))
}

fn read_span(
    file: &mut File,
    expected_size: u64,
    ends_file: bool,
    output: &mut impl Write,
    digest: &mut Sha256,
    cancel: &CancellationToken,
    progress: &mut impl FnMut(u64),
) -> Result<bool, ArchiveError> {
    // At the end of the last span, read one more byte to detect growth.
    let extra = u64::from(ends_file);
    let limit = expected_size
        .checked_add(extra)
        .ok_or_else(|| ArchiveError::Io("the editor's file size cannot be represented".into()))?;
    let mut reader = file.take(limit);
    let mut buffer = vec![0; HASH_BUFFER_SIZE];
    loop {
        cancel.check()?;
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                if ends_file && reader.limit() == 0 {
                    return Ok(false);
                }
                digest.update(&buffer[..read]);
                output.write_all(&buffer[..read])?;
                progress(limit - reader.limit());
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(reader.limit() == extra)
}
