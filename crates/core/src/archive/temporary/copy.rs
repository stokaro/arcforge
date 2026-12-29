//! A temporary copy of one archive entry, for another application.

use std::fmt;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::fs::{Dir, OpenOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::session::{COPY_PREFIX, Reserved, Session, write_atomic};
use super::{RECORD_FORMAT, hex, now_ms, private};
use crate::archive::destination::DestinationParent;
use crate::archive::extraction::plan_with_apple_double;
use crate::archive::folder::{ReplacementFolder, has_files_only, not_granted};
use crate::archive::provider::{CarriedMark, copy_download_mark};
use crate::archive::source_files::SourceFiles;
use crate::archive::{
    AppleDoubleChoice, ArchiveCapability, ArchiveError, ArchiveSnapshot, CancellationToken,
    DecoderMemory, DownloadMark, DownloadMarkOutcome, EntryId, EntryKind, ExtractionLimits,
    ExtractionOptions, ExtractionSelection, ExtractionStatus, OutputAccess, SkipReason,
    extract_archive_with,
};

mod editor;
#[cfg(target_os = "macos")]
pub(super) mod macos;
pub use editor::{EditorCopy, EditorVersion, record_editor_save};
pub(super) use editor::{RecoveredEditorVersion, completion_binding, open_regular_at};

pub(super) const RECORD_FILE: &str = "copy.json";
pub(super) const PAYLOAD_DIR: &str = "entry";
const RELEASE_CHECK_TIME: Duration = Duration::from_secs(10);
pub(super) const DRAG_COPY_GRACE_MS: u64 = 24 * 60 * 60 * 1_000;

/// The document a copy was made from, as the host numbers it. A host
/// releases a document's sensitive copies when that document closes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CopyOrigin {
    /// The host's number for the open document; it changes when another
    /// document opens, not on reinterpretation or Revert.
    pub document: u64,
    /// The document generation the copy was read at.
    pub generation: u64,
}

/// How an extracted copy is prepared before it is handed to a receiver.
#[derive(Clone, Copy, Default)]
pub struct CopyOptions {
    pub origin: CopyOrigin,
    /// A receiver copies the staged file, so it gets the time and the
    /// permissions that an extraction gives it.
    pub preserve_metadata: bool,
    /// A deadline shared by the entries of a speculative copy. Explicit
    /// user requests retain their usual extraction limits.
    pub prepare_until: Option<Instant>,
    /// What the archive's decoders may take, such as the memory that the
    /// user agreed to for the open archive; the usual limit when `None`.
    pub decoder_memory: Option<DecoderMemory>,
}

impl CopyOptions {
    /// Planning and extracting can both read the source. Recompute the
    /// remaining time for each pass so a batch has one deadline.
    pub(super) fn limits(
        self,
        snapshot: &ArchiveSnapshot,
        entry: EntryId,
    ) -> Result<ExtractionLimits, ArchiveError> {
        let Some(deadline) = self.prepare_until else {
            let mut limits = ExtractionLimits::default();
            if let Some(memory) = self.decoder_memory {
                limits.stream.decoder_memory = memory;
            }
            return Ok(limits);
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(ArchiveError::LimitExceeded(
                "Background copy time limit reached".into(),
            ));
        }
        let file = snapshot
            .entry(entry)
            .ok_or(ArchiveError::EntryNotFound(entry))?;
        let (Some(size), Some(packed)) = (file.recorded_size(), file.recorded_packed_size()) else {
            return Err(ArchiveError::Unsupported(
                "The background copy has no recorded sizes".into(),
            ));
        };
        // Include room for metadata checks and source verification. A
        // provider that needs more can still run on an explicit request.
        let max_read_bytes = packed.checked_add(1024 * 1024).ok_or_else(|| {
            ArchiveError::LimitExceeded("Background copy read limit exceeded".into())
        })?;
        Ok(ExtractionLimits {
            stream: crate::archive::StreamLimits {
                max_entry_bytes: size,
                max_total_bytes: size,
                max_read_bytes,
                operation_timeout: remaining,
                decoder_memory: self
                    .decoder_memory
                    .unwrap_or(crate::archive::StreamLimits::default().decoder_memory),
                ..crate::archive::StreamLimits::default()
            },
            ..ExtractionLimits::default()
        })
    }
}

/// Whether a copy holds decrypted data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sensitivity {
    Ordinary,
    /// An entry of an encrypted archive: its content was encrypted, or the
    /// archive's names and list of entries were.
    Sensitive,
}

/// How a copy compares with what ArcForge wrote.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CopyState {
    Unmodified,
    /// Its size, modification time, file identity or SHA-256 differs, or
    /// something else took its place.
    Modified,
    /// The file is gone; the other application moved or deleted it.
    Missing,
}

/// The state of the payload when it was written.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Written {
    pub size: u64,
    /// Nanoseconds since the Unix epoch.
    pub modified: Option<u64>,
    /// The volume and file number, which change when an editor saves by
    /// replacing the file.
    pub identity: Option<String>,
    /// Also records in-place writes when the editor restores mtime.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_time: Option<(i64, i64)>,
    /// Older records may have no fingerprint for a large copy.
    pub sha256: Option<String>,
}

/// `copy.json`: what recovery needs to know about one copy. It names the
/// archive, the entry by its ID and the generation, never a password, and
/// the entry's name only for an ordinary copy.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct CopyRecord {
    pub format: u32,
    pub sensitive: bool,
    /// The archive's native path, in the settings file's reversible
    /// platform-tagged form.
    pub source: serde_json::Value,
    /// The archive's metadata revision when the copy was made.
    pub revision: String,
    pub entry: EntryId,
    /// The entry's display name, for an ordinary copy only.
    pub name: Option<String>,
    pub document: u64,
    pub generation: u64,
    /// Milliseconds since the Unix epoch.
    pub created: u64,
    pub written: Written,
    /// Binds an editor save notice to this exact private payload path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_binding: Option<String>,
    /// Time at which another application was given a dragged-out file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dragged_out_at: Option<u64>,
    /// The original physical archive files, for safe cleanup after the drag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dragged_source: Option<Vec<DraggedSourceFile>>,
    /// The version that a completed recovery Save wrote to the archive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_recovery: Option<SavedRecovery>,
    /// Left on disk for recovery or while another application may use it.
    #[serde(default)]
    pub retained: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct DraggedSourceFile {
    pub path: serde_json::Value,
    pub stamp: Written,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct SavedRecovery {
    pub written: Written,
    pub source_files: Vec<DraggedSourceFile>,
}

pub(super) struct LiveRecovery {
    pub saved: SavedRecovery,
    pub at: u64,
}

/// Why a copy was not removed or moved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RemoveFailure {
    /// Another application still holds the file.
    Locked,
    Failed(String),
}

impl RemoveFailure {
    fn of(error: &io::Error) -> Self {
        if private::locked(error) {
            Self::Locked
        } else {
            Self::Failed(error.to_string())
        }
    }
}

/// A copy that was not removed; it is still owned and can be tried again.
#[derive(Debug)]
pub struct Unremoved {
    pub copy: TemporaryCopy,
    pub reason: RemoveFailure,
}

/// A copy that was not moved to where the user chose; it is still owned.
#[derive(Debug)]
pub struct Unkept {
    pub copy: TemporaryCopy,
    pub reason: RemoveFailure,
}

/// The outcome of [`TemporaryCopy::release`].
#[derive(Debug)]
pub enum Released {
    /// Unmodified, or already gone; the folder is removed.
    Removed,
    /// A dragged-out file that another application may still be using.
    Retained,
    /// Changed since it was written: ask before deleting it.
    Changed(TemporaryCopy),
    /// Unmodified, but its archive is no longer on disk, so this is the
    /// only copy left: ask before deleting it.
    SourceMissing(TemporaryCopy),
    Unremoved(Unremoved),
}

/// A file ArcForge wrote for another application, in its session's private
/// folder. Release it with [`Self::release`], [`Self::remove`],
/// [`Self::keep_at`] or [`Self::retain`]. Dropped without a decision, an
/// copy shared with an editor is retained for the next session's recovery
/// scan. A copy that never left ArcForge can be removed if unchanged.
pub struct TemporaryCopy {
    // The verified Save updates this alongside the durable record. Release
    // must compare against that saved version and preserve its record.
    live_recovery: Arc<Mutex<Option<LiveRecovery>>>,
    session: Arc<Session>,
    directory: String,
    details: Box<Details>,
    open: bool,
    handed_off: bool,
}

struct Details {
    #[cfg(target_os = "macos")]
    offered: Option<Written>,
    /// The payload's path in the copy folder: `entry/<archive path>`.
    relative: PathBuf,
    path: PathBuf,
    source: PathBuf,
    /// The files that the archive is read from.
    source_files: SourceFiles,
    can_replace: bool,
    record: CopyRecord,
    download_mark: Option<DownloadMark>,
    /// The archive has a mark that this volume did not keep.
    lost_download_mark: bool,
}

impl fmt::Debug for TemporaryCopy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("TemporaryCopy");
        debug
            .field("directory", &self.directory)
            .field("sensitive", &self.details.record.sensitive);
        if !self.details.record.sensitive {
            debug.field("path", &self.details.path);
        }
        debug.finish_non_exhaustive()
    }
}

/// The options a copy of `entry` is extracted with, and its archive path.
fn plan_copy(
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    copy_options: CopyOptions,
    cancel: &CancellationToken,
) -> Result<(ExtractionOptions, PathBuf), ArchiveError> {
    let selection = ExtractionSelection::ExactEntries(vec![entry]);
    // An AppleDouble file opened in another app is that file, its exact
    // bytes, whatever extraction would do with the metadata it holds.
    let options = ExtractionOptions {
        apple_double: if snapshot.apple_double_member(entry).is_some() {
            AppleDoubleChoice::Keep
        } else {
            AppleDoubleChoice::default()
        },
        // What a receiver copies elsewhere is as if it had been extracted
        // there. A file that is opened from here is for this user.
        access: if copy_options.preserve_metadata {
            OutputAccess::Held
        } else {
            OutputAccess::Private
        },
        new_times: !copy_options.preserve_metadata,
        ..ExtractionOptions::default()
    };
    let plan = plan_with_apple_double(
        snapshot,
        &selection,
        options.apple_double,
        &copy_options.limits(snapshot, entry)?,
        cancel,
    )?;
    let not_a_file =
        || ArchiveError::Unsupported("only regular files can be opened in another app".into());
    let [planned] = plan.entries.as_slice() else {
        return Err(match plan.skipped.first().map(|output| output.reason) {
            Some(SkipReason::UnsafePath) => ArchiveError::UnsafeEntryPath {
                entry_id: entry,
                reason: "it leads out of the folder of the copy or is too long".into(),
            },
            Some(SkipReason::SpecialFile | SkipReason::UnknownType) => not_a_file(),
            _ => ArchiveError::EntryNotFound(entry),
        });
    };
    if planned.kind != EntryKind::File {
        return Err(not_a_file());
    }
    Ok((options, PathBuf::from(&planned.path)))
}

impl Session {
    /// Extract the regular file `entry` of `snapshot` into a new copy
    /// folder of this session. `check` sees the entry's archive path before
    /// anything is written and can refuse it. A copy of an encrypted entry,
    /// or of any entry when the archive's names are encrypted, is
    /// sensitive. A failed or canceled extraction leaves nothing behind;
    /// where the partial folder cannot be removed, the error says so and the
    /// session tries again when it ends.
    pub fn copy_entry(
        self: &Arc<Self>,
        snapshot: &ArchiveSnapshot,
        entry: EntryId,
        origin: CopyOrigin,
        cancel: &CancellationToken,
        check: impl FnOnce(&Path) -> Result<(), ArchiveError>,
    ) -> Result<(TemporaryCopy, DownloadMarkOutcome), ArchiveError> {
        self.copy_entry_in(
            self.reserve(),
            snapshot,
            entry,
            CopyOptions {
                origin,
                ..CopyOptions::default()
            },
            cancel,
            check,
        )
    }

    /// Where [`Session::copy_entry_in`] puts `entry` for `reserved`,
    /// found without writing anything. `check` sees the archive path as
    /// in [`Session::copy_entry`].
    pub fn planned_copy(
        &self,
        reserved: &Reserved,
        snapshot: &ArchiveSnapshot,
        entry: EntryId,
        copy_options: CopyOptions,
        cancel: &CancellationToken,
        check: impl FnOnce(&Path) -> Result<(), ArchiveError>,
    ) -> Result<PathBuf, ArchiveError> {
        let (_, archive_path) = plan_copy(snapshot, entry, copy_options, cancel)?;
        check(&archive_path)?;
        Ok(self
            .path()
            .join(format!("{COPY_PREFIX}{}", reserved.0))
            .join(PAYLOAD_DIR)
            .join(archive_path))
    }

    /// [`Session::copy_entry`] at the path a reservation named.
    pub fn copy_entry_in(
        self: &Arc<Self>,
        reserved: Reserved,
        snapshot: &ArchiveSnapshot,
        entry: EntryId,
        copy_options: CopyOptions,
        cancel: &CancellationToken,
        check: impl FnOnce(&Path) -> Result<(), ArchiveError>,
    ) -> Result<(TemporaryCopy, DownloadMarkOutcome), ArchiveError> {
        let selection = ExtractionSelection::ExactEntries(vec![entry]);
        let (options, archive_path) = plan_copy(snapshot, entry, copy_options, cancel)?;
        check(&archive_path)?;
        let listed = snapshot
            .entry(entry)
            .ok_or(ArchiveError::EntryNotFound(entry))?;
        // What an archive inside an encrypted one holds was decrypted to
        // be read, however plain its own files are.
        let sensitive =
            listed.encrypted || snapshot.names_encrypted() || snapshot.inside_encrypted_layer();
        let name = (!sensitive).then(|| listed.name.display.clone());

        let limits = copy_options.limits(snapshot, entry)?;
        let directory = format!("{COPY_PREFIX}{}", reserved.0);
        let (parent, folder) = self.create_folder(&directory)?;
        let destination = self.path().join(&directory).join(PAYLOAD_DIR);
        let outcome = extract_archive_with(
            snapshot,
            &selection,
            &destination,
            &options,
            &limits,
            cancel,
            &mut |_| {},
        );
        let failure = match outcome {
            Err(error) => Some(error),
            // The copy is one file. If it is damaged, there is none.
            Ok(report) if report.damage.is_some() => report.damage.map(|error| *error),
            Ok(report) => match report.status {
                ExtractionStatus::Completed => {
                    let relative = Path::new(PAYLOAD_DIR).join(&archive_path);
                    match self.record(
                        &folder,
                        &directory,
                        &relative,
                        snapshot,
                        entry,
                        sensitive,
                        name,
                        copy_options.origin,
                        cancel,
                    ) {
                        Ok((record, download_mark)) => {
                            self.hold(record.written.size);
                            drop(folder);
                            return Ok((
                                TemporaryCopy {
                                    live_recovery: Arc::default(),
                                    session: Arc::clone(self),
                                    details: Box::new(Details {
                                        #[cfg(target_os = "macos")]
                                        offered: None,
                                        path: self.path().join(&directory).join(&relative),
                                        relative,
                                        source: snapshot.path().to_path_buf(),
                                        source_files: SourceFiles::of(snapshot),
                                        can_replace: snapshot
                                            .require(ArchiveCapability::AddFiles)
                                            .is_ok(),
                                        record,
                                        download_mark,
                                        lost_download_mark: report.download_mark
                                            == DownloadMarkOutcome::NotStored,
                                    }),
                                    directory,
                                    open: true,
                                    handed_off: false,
                                },
                                report.download_mark,
                            ));
                        }
                        Err(error) => Some(error),
                    }
                }
                ExtractionStatus::Cancelled => Some(ArchiveError::Cancelled),
                ExtractionStatus::Failed => Some(
                    report
                        .error
                        .unwrap_or_else(|| ArchiveError::Io("temporary extraction failed".into())),
                ),
            },
        };
        drop(folder);
        let error =
            failure.unwrap_or_else(|| ArchiveError::Io("temporary extraction failed".into()));
        match parent.remove_dir_all(&directory) {
            Ok(()) => Err(error),
            Err(cleanup) => {
                self.leave(directory);
                Err(ArchiveError::Io(format!(
                    "{error}. The partial temporary copy could not be removed ({cleanup}); ArcForge removes it when it quits"
                )))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        &self,
        folder: &Dir,
        directory: &str,
        relative: &Path,
        snapshot: &ArchiveSnapshot,
        entry: EntryId,
        sensitive: bool,
        name: Option<String>,
        origin: CopyOrigin,
        cancel: &CancellationToken,
    ) -> Result<(CopyRecord, Option<DownloadMark>), ArchiveError> {
        let mut payload = editor::open_regular_at(folder, relative)?;
        let mut written = observed_file(&payload)?;
        let digest = editor::fingerprint_original(&mut payload, cancel)?;
        if observed_file(&payload)? != written {
            return Err(ArchiveError::SourceChanged);
        }
        written.sha256 = Some(hex(&digest));
        let download_mark =
            DownloadMark::read(&payload, &self.path().join(directory).join(relative))?;
        let session = self.path().file_name().expect("a session directory name");
        let completion_binding =
            editor::completion_binding(&Path::new(session).join(directory).join(relative));
        let record = CopyRecord {
            format: RECORD_FORMAT,
            sensitive,
            source: crate::settings::encode_native_path(snapshot.path()),
            revision: snapshot.metadata_revision.clone(),
            entry,
            name,
            document: origin.document,
            generation: origin.generation,
            created: now_ms(),
            written,
            completion_binding: Some(completion_binding),
            dragged_out_at: None,
            dragged_source: None,
            saved_recovery: None,
            retained: false,
        };
        let bytes = serde_json::to_vec_pretty(&record).map_err(io::Error::other)?;
        write_atomic(folder, RECORD_FILE, &bytes)?;
        Ok((record, download_mark))
    }
}

/// The state of the regular file at `relative` in `dir`, read through one
/// handle that does not follow a final link.
pub(super) fn observe(dir: &Dir, relative: &Path) -> io::Result<Written> {
    let file = dir
        .open_with(
            relative,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        )?
        .into_std();
    observed_file(&file)
}

pub(super) fn dragged_source_files(snapshot: &ArchiveSnapshot) -> Option<Vec<DraggedSourceFile>> {
    // Implicit cleanup needs stamps for every original file. An archive
    // inside another one cannot supply that list from its leaf snapshot.
    if snapshot
        .location
        .as_ref()
        .is_some_and(|location| location.is_nested())
    {
        return None;
    }
    let origin = snapshot.origin.as_ref().map(|origin| &origin.source);
    let volumes = snapshot.session.volume_files();
    let mut paths = std::collections::BTreeSet::from([snapshot.path().to_owned()]);
    if let Some(origin) = origin {
        paths.extend(origin.set_files());
    }
    paths.extend(volumes.iter().cloned());
    let stamps = paths
        .into_iter()
        .map(|path| {
            let stamp = archive_stamp(&path).ok()?;
            stamp.identity.as_ref()?;
            stamp.modified?;
            Some(DraggedSourceFile {
                path: crate::settings::encode_native_path(&path),
                stamp,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    if let Some(origin) = origin {
        origin.check_unchanged().ok()?;
    }
    if origin.is_none() || !volumes.is_empty() {
        // A provider returned by Save is already bound to the published
        // archive. Check that binding even though it has no open origin.
        snapshot
            .session
            .verify_metadata(
                &crate::archive::ArchiveLimits::user_started(),
                &CancellationToken::new(),
            )
            .ok()?;
    }
    dragged_source_unchanged(&stamps).then_some(stamps)
}

fn archive_stamp(path: &Path) -> io::Result<Written> {
    let file = crate::archive::source::open_for_reading(path, false)?;
    observed_file(&file)
}

pub(super) fn dragged_source_unchanged(files: &[DraggedSourceFile]) -> bool {
    !files.is_empty()
        && files.iter().all(|file| {
            crate::settings::decode_native_path(&file.path)
                .and_then(|path| archive_stamp(&path).ok())
                .is_some_and(|current| current == file.stamp)
        })
}

fn observed_file(file: &std::fs::File) -> io::Result<Written> {
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the temporary copy is not a regular file",
        ));
    }
    Ok(Written {
        size: metadata.len(),
        modified: modified_nanos(&metadata),
        identity: identity(file, &metadata),
        change_time: crate::archive::inputs::InputStamp::from_file(
            file,
            &cap_std::fs::Metadata::from_just_metadata(metadata),
        )
        .ok()
        .and_then(|stamp| stamp.change_time),
        sha256: None,
    })
}

fn modified_nanos(metadata: &std::fs::Metadata) -> Option<u64> {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|elapsed| u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX))
}

#[cfg(unix)]
fn identity(_file: &std::fs::File, metadata: &std::fs::Metadata) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    // Without a lasting one the size, the times and the digest have to do.
    (!crate::archive::stamp::makes_up_identities(metadata.dev()))
        .then(|| format!("{}:{}", metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
fn identity(file: &std::fs::File, _metadata: &std::fs::Metadata) -> Option<String> {
    let (volume, number) = arcforge_platform_fs::input_file_identity(file)
        .ok()?
        .parts();
    Some(format!("{volume:x}:{}", hex(&number)))
}

pub(super) fn sha256(
    file: &std::fs::File,
    size: u64,
    expired: &dyn Fn() -> bool,
) -> io::Result<Option<String>> {
    let limit = size
        .checked_add(1)
        .ok_or_else(|| io::Error::other("the temporary copy's size cannot be represented"))?;
    let mut reader = file.take(limit);
    let mut digest = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        if expired() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "ArcForge could not finish checking the temporary copy in time",
            ));
        }
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => digest.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok((reader.limit() == 1).then(|| hex(&digest.finalize())))
}

/// Compare a payload's state now with the state written. `hash` reads the
/// file again when its size, modification time and identity agree. The hash
/// callback reports when the caller's verification time has expired.
pub(super) fn compare(
    dir: &Dir,
    relative: &Path,
    written: &Written,
    hash: Option<&dyn Fn() -> bool>,
) -> io::Result<CopyState> {
    match dir.symlink_metadata(relative) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(CopyState::Missing),
        Err(error) => return Err(error),
        Ok(metadata) if private::is_link(&metadata) || !metadata.is_file() => {
            return Ok(CopyState::Modified);
        }
        Ok(_) => {}
    }
    let now = observe(dir, relative)?;
    if now.size != written.size
        || now.modified != written.modified
        || (written.identity.is_some() && now.identity != written.identity)
    {
        return Ok(CopyState::Modified);
    }
    if let (Some(expired), Some(expected)) = (hash, &written.sha256) {
        let file = dir
            .open_with(
                relative,
                OpenOptions::new().read(true).follow(FollowSymlinks::No),
            )?
            .into_std();
        let actual = sha256(&file, now.size, expired)?;
        let latest = observe(dir, relative)?;
        if actual.as_deref() != Some(expected)
            || latest.size != now.size
            || latest.modified != now.modified
            || latest.identity != now.identity
            || latest.change_time != now.change_time
        {
            return Ok(CopyState::Modified);
        }
    } else if now.change_time != written.change_time
        || (written.change_time.is_none() && written.sha256.is_none())
    {
        return Ok(CopyState::Modified);
    }
    Ok(CopyState::Unmodified)
}

impl TemporaryCopy {
    /// Record that the system has opened or may have opened this copy.
    pub fn mark_handed_off(&mut self) {
        self.handed_off = true;
    }

    /// Persist the drag handoff before publishing the local path.
    /// The recovery scan leaves an unchanged copy in place during the grace period.
    pub fn mark_dragged_out(&mut self, snapshot: &ArchiveSnapshot) -> io::Result<()> {
        self.prepare_drag_handoff(snapshot)?;
        self.mark_handed_off();
        Ok(())
    }

    /// Give an offered path a durable recovery grace period before the
    /// receiver can use it. It remains removable on normal drop until a
    /// receiver takes ownership.
    pub fn prepare_drag_handoff(&mut self, snapshot: &ArchiveSnapshot) -> io::Result<()> {
        if snapshot.path() != self.source() || snapshot.metadata_revision != self.source_revision()
        {
            return Err(io::Error::other(
                "the dragged copy belongs to a different archive",
            ));
        }
        let previous_time = self.details.record.dragged_out_at.replace(now_ms());
        let previous_source = std::mem::replace(
            &mut self.details.record.dragged_source,
            dragged_source_files(snapshot),
        );
        if let Err(error) = self.write_record() {
            // A receiver may already have the path. In that case retaining
            // the file on drop also retries the drag record, including grace.
            if !self.handed_off {
                self.details.record.dragged_out_at = previous_time;
                self.details.record.dragged_source = previous_source;
            }
            return Err(error);
        }
        Ok(())
    }

    /// The file to hand to the other application.
    pub fn path(&self) -> &Path {
        &self.details.path
    }

    pub fn sensitivity(&self) -> Sensitivity {
        if self.details.record.sensitive {
            Sensitivity::Sensitive
        } else {
            Sensitivity::Ordinary
        }
    }

    pub fn origin(&self) -> CopyOrigin {
        CopyOrigin {
            document: self.details.record.document,
            generation: self.details.record.generation,
        }
    }

    /// The archive the copy was read from.
    pub fn source(&self) -> &Path {
        &self.details.source
    }

    /// The archive revision the entry identifier belongs to.
    pub fn source_revision(&self) -> &str {
        &self.details.record.revision
    }

    /// The entry's ID in the snapshot it was read from.
    pub fn entry(&self) -> EntryId {
        self.details.record.entry
    }

    /// Whether this is the copy of `entry` as `snapshot` has it.
    pub(in crate::archive) fn is_copy_of(
        &self,
        snapshot: &ArchiveSnapshot,
        entry: EntryId,
    ) -> bool {
        self.entry() == entry
            && self.source() == snapshot.path()
            && self.source_revision() == snapshot.metadata_revision
    }

    /// The download mark the copy carries, from its archive.
    pub(in crate::archive) fn download_mark(&self) -> Option<&DownloadMark> {
        self.details.download_mark.as_ref()
    }

    /// Whether the archive has a download mark that the copy does not
    /// carry, because its volume keeps none.
    pub(in crate::archive) fn lost_download_mark(&self) -> bool {
        self.details.lost_download_mark
    }

    /// Be the copy on a volume that keeps no marks.
    #[cfg(all(test, any(target_os = "macos", windows)))]
    pub(super) fn lose_download_mark(&mut self) {
        self.details.download_mark = None;
        self.details.lost_download_mark = true;
    }

    /// Write the copy's bytes to `output` and check that they are the ones
    /// that were extracted. Returns their count.
    pub(in crate::archive) fn copy_to(
        &self,
        output: &mut dyn io::Write,
    ) -> Result<u64, ArchiveError> {
        let mut file = editor::open_regular_at(&*self.session.dir()?, &self.payload())?;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 256 * 1024];
        let mut total = 0_u64;
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
            output.write_all(&buffer[..count])?;
            total += count as u64;
        }
        let written = &self.details.record.written;
        let digest = Some(hex(&hash.finalize()));
        if total != written.size || (written.sha256.is_some() && digest != written.sha256) {
            return Err(ArchiveError::Io(
                "the temporary copy changed after it was written".into(),
            ));
        }
        Ok(total)
    }

    /// The size when it was written.
    pub fn size(&self) -> u64 {
        self.details.record.written.size
    }

    /// Move the copy's ownership to another document number, for an
    /// archive that moved or was saved under another name.
    pub fn set_document(&mut self, document: u64) {
        self.details.record.document = document;
    }

    /// Whether the archive it was read from is still on disk.
    pub fn source_present(&self) -> bool {
        !matches!(
            std::fs::symlink_metadata(&self.details.source),
            Err(error) if error.kind() == io::ErrorKind::NotFound
        )
    }

    fn payload(&self) -> PathBuf {
        Path::new(&self.directory).join(&self.details.relative)
    }

    /// Compare the file with what was written: size, modification time,
    /// file identity and the SHA-256 when recorded. Blocking.
    pub fn state(&self) -> io::Result<CopyState> {
        self.state_until(&|| false)
    }

    fn state_until(&self, expired: &dyn Fn() -> bool) -> io::Result<CopyState> {
        let saved = self
            .live_recovery
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let written = saved.as_ref().map(|saved| saved.saved.written.clone());
        drop(saved);
        compare(
            &*self.session.dir()?,
            &self.payload(),
            written.as_ref().unwrap_or(&self.details.record.written),
            Some(expired),
        )
    }

    /// Retain an unchanged dragged-out copy or remove an ordinary one.
    /// Hand back a changed copy, or one whose archive is gone, for a decision. Copies released together share a
    /// start time so checking them cannot delay exit for ten seconds each.
    pub fn release(mut self, started: Instant) -> Released {
        match self.state_until(&|| started.elapsed() >= RELEASE_CHECK_TIME) {
            Ok(CopyState::Modified) => {
                #[cfg(target_os = "macos")]
                if let Err(reason) = self.offer_drag_edit(started) {
                    return Released::Unremoved(Unremoved { copy: self, reason });
                }
                Released::Changed(self)
            }
            Ok(CopyState::Unmodified) if !self.source_present() => {
                #[cfg(target_os = "macos")]
                if let Err(reason) = self.offer_drag_edit(started) {
                    return Released::Unremoved(Unremoved { copy: self, reason });
                }
                Released::SourceMissing(self)
            }
            Ok(CopyState::Unmodified) if self.details.record.dragged_out_at.is_some() => {
                match self.retain_files() {
                    Ok(()) => Released::Retained,
                    Err(error) => Released::Unremoved(Unremoved {
                        reason: RemoveFailure::of(&error),
                        copy: self,
                    }),
                }
            }
            Ok(_) => match self.remove() {
                Ok(()) => Released::Removed,
                Err(unremoved) => Released::Unremoved(unremoved),
            },
            Err(error) => Released::Unremoved(Unremoved {
                reason: RemoveFailure::of(&error),
                copy: self,
            }),
        }
    }

    /// Remove the copy whatever its state. Blocking.
    pub fn remove(mut self) -> Result<(), Unremoved> {
        match self.remove_files() {
            Ok(()) => Ok(()),
            Err(reason) => Err(Unremoved { copy: self, reason }),
        }
    }

    fn remove_files(&mut self) -> Result<(), RemoveFailure> {
        let dir = self
            .session
            .dir()
            .map_err(|error| RemoveFailure::of(&error))?;
        // The payload goes first: if another application holds it, the
        // record stays and the copy can still be recovered.
        match dir.remove_file_or_symlink(self.payload()) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(RemoveFailure::of(&error)),
        }
        if dir.remove_dir_all(&self.directory).is_err() {
            // Something the other application left beside the file, such
            // as an editor's lock file. The copy itself is gone.
            self.session.leave(self.directory.clone());
        }
        self.finish();
        Ok(())
    }

    fn finish(&mut self) {
        if self.open {
            self.open = false;
            self.session.release(self.details.record.written.size);
        }
    }

    /// Move the copy to `destination`, which the user chose in the save
    /// panel, replacing a file there, but none that the archive is read
    /// from. Across volumes the file is copied next to the destination,
    /// flushed and renamed into place. Blocking.
    pub fn keep_at(mut self, destination: &Path) -> Result<PathBuf, Unkept> {
        if let Err(error) = self.details.source_files.refuse_path(destination) {
            return Err(Unkept {
                reason: RemoveFailure::Failed(error.to_string()),
                copy: self,
            });
        }
        let moved = CarriedMark::at(&self.details.path).and_then(|mark| {
            match std::fs::rename(&self.details.path, destination) {
                Err(error) if private::cross_device(&error) => {
                    copy_into_place(&self.details.path, destination)
                }
                Ok(()) => {
                    // The file is where the user wants it. A mark that
                    // cannot be set again does not bring it back.
                    let _ = mark.restore_at(destination);
                    Ok(())
                }
                Err(error) => Err(error),
            }
        });
        match moved {
            Ok(()) => {
                self.remove_folder();
                self.finish();
                Ok(destination.to_path_buf())
            }
            Err(error) => Err(Unkept {
                reason: RemoveFailure::of(&error),
                copy: self,
            }),
        }
    }

    /// Move the copy into `folder` under its own name, or a numbered one
    /// such as `notes 2.txt` where that is taken. Nothing in `folder` is
    /// replaced. Blocking.
    pub fn keep_in(mut self, folder: &Path) -> Result<PathBuf, Unkept> {
        let placed = self
            .session
            .dir()
            .and_then(|dir| dir.open_dir_nofollow(&self.directory))
            .and_then(|copy_folder| {
                let relative = self.details.relative.clone();
                place_new(
                    &copy_folder,
                    &relative,
                    &self.details.path,
                    folder,
                    Naming::Numbered,
                )
            });
        match placed {
            Ok(path) => {
                self.remove_folder();
                self.finish();
                Ok(path)
            }
            Err(error) => Err(Unkept {
                reason: RemoveFailure::of(&error),
                copy: self,
            }),
        }
    }

    /// Leave the copy on disk for the next session's recovery scan.
    pub fn retain(mut self) -> io::Result<()> {
        self.retain_files()
    }

    /// Remove the copy's folder, or leave it for the end of the session.
    fn remove_folder(&self) {
        let removed = self
            .session
            .dir()
            .and_then(|dir| dir.remove_dir_all(&self.directory));
        if removed.is_err() {
            self.session.leave(self.directory.clone());
        }
    }

    // Explorer can report COPY while it still has a non-delete-sharing
    // reader. PreparedDrop drops these unclaimed offers on its cleanup
    // worker. A reader may also edit the file before closing it, so repeat
    // the complete comparison on every attempt and retain on uncertainty.
    #[cfg(windows)]
    fn release_explorer_offer(&mut self) {
        let started = Instant::now();
        for delay in std::iter::once(0).chain(super::TRANSFER_RETRY_MS) {
            if delay != 0 {
                std::thread::sleep(Duration::from_millis(delay));
            }
            match self.state_until(&|| started.elapsed() >= RELEASE_CHECK_TIME) {
                Ok(CopyState::Missing) => {}
                Ok(CopyState::Unmodified)
                    if self.details.record.dragged_source.as_deref().map_or_else(
                        || self.details.source.is_file(),
                        dragged_source_unchanged,
                    ) => {}
                Err(error) if private::locked(&error) => continue,
                _ => break,
            }
            match self.remove_files() {
                Ok(()) => return,
                Err(RemoveFailure::Locked) => continue,
                Err(RemoveFailure::Failed(_)) => break,
            }
        }
        if self.retain_files().is_err() {
            self.finish();
        }
    }

    fn retain_files(&mut self) -> io::Result<()> {
        let previous = std::mem::replace(&mut self.details.record.retained, true);
        if let Err(error) = self.write_record() {
            self.details.record.retained = previous;
            return Err(error);
        }
        self.finish();
        Ok(())
    }

    fn write_record(&self) -> io::Result<()> {
        let folder = self.session.dir()?.open_dir_nofollow(&self.directory)?;
        let saved = self
            .live_recovery
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let record = saved.as_ref().map(|saved| {
            let mut record = self.details.record.clone();
            record.saved_recovery = Some(saved.saved.clone());
            record.dragged_out_at = Some(saved.at);
            record
        });
        let bytes = serde_json::to_vec_pretty(record.as_ref().unwrap_or(&self.details.record))
            .map_err(io::Error::other)?;
        write_atomic(&folder, RECORD_FILE, &bytes)
    }
}

impl Drop for TemporaryCopy {
    fn drop(&mut self) {
        if !self.open {
            return;
        }
        #[cfg(windows)]
        if !self.handed_off && self.details.record.dragged_out_at.is_some() {
            self.release_explorer_offer();
            return;
        }
        // An editor can change bytes without changing the metadata. Drop
        // cannot check the whole file, so leave a handed-off copy for recovery.
        let removable =
            !self.handed_off
                && match self.session.dir().and_then(|dir| {
                    compare(&dir, &self.payload(), &self.details.record.written, None)
                }) {
                    Ok(CopyState::Missing) => true,
                    Ok(CopyState::Unmodified) => self.source_present(),
                    _ => false,
                };
        if removable {
            if self.remove_files().is_err() {
                self.session.leave(self.directory.clone());
                self.finish();
            }
        } else if self.retain_files().is_err() {
            self.finish();
        }
    }
}

/// Copy `source` beside `destination` under a temporary name, flush it and
/// rename it over `destination`, then remove `source`.
pub(in crate::archive) fn copy_into_place(source: &Path, destination: &Path) -> io::Result<()> {
    let parent = destination
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no folder to keep it in"))?;
    let mut random = [0_u8; 8];
    getrandom::fill(&mut random).map_err(io::Error::other)?;
    let name = format!(".arcforge-keep-{}", hex(&random));
    let mut temporary = parent.join(&name);
    let mut created = std::fs::File::create_new(&temporary);
    let elsewhere;
    if created.as_ref().is_err_and(not_granted) {
        elsewhere = DestinationParent::open_file(destination, "choose a file name")
            .and_then(|target| ReplacementFolder::new(&target))
            .map_err(io::Error::other)?;
        temporary = elsewhere.path().join(&name);
        created = std::fs::File::create_new(&temporary);
    }
    let copied = created.and_then(|mut output| {
        let mut input = std::fs::File::open(source)?;
        copy_download_mark(&input, source, &output, &temporary)?;
        io::copy(&mut input, &mut output)?;
        crate::durable::sync_all(&output)?;
        drop(output);
        let mark = CarriedMark::at(&temporary)?;
        std::fs::rename(&temporary, destination)?;
        let _ = mark.restore_at(destination);
        Ok(())
    });
    if let Err(error) = copied {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    // The file is in place; a source that cannot be removed now goes with
    // its folder, or when the session ends.
    let _ = std::fs::remove_file(source);
    Ok(())
}

/// How [`place_new`] names a file whose name is taken.
#[derive(Clone, Copy)]
pub(super) enum Naming {
    /// `notes (recovered).txt`, `notes (recovered 2).txt`.
    Recovered,
    /// `notes 2.txt`, `notes 3.txt`, as the platform file managers do.
    Numbered,
}

/// Move the regular file `relative` of `folder_dir`, whose path is
/// `source`, into `destination` without replacing anything there. A hard
/// link never replaces a file; across volumes the bytes go into a file
/// created only if its name is free. The source is removed once the file
/// is in place.
pub(super) fn place_new(
    folder_dir: &Dir,
    relative: &Path,
    source: &Path,
    destination: &Path,
    naming: Naming,
) -> io::Result<PathBuf> {
    let name = relative
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the file has no name"))?;
    for attempt in 0..100 {
        let target = destination.join(candidate_name(name, attempt, naming));
        // In the App Sandbox a link would keep the attribute that macOS puts
        // on every file of the container, so the file is copied.
        let placed = if has_files_only() {
            copy_exclusive(folder_dir, relative, source, &target)
        } else {
            match std::fs::hard_link(source, &target) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => copy_exclusive(folder_dir, relative, source, &target),
                Ok(()) => Ok(()),
            }
        };
        match placed {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
            Ok(()) => {
                // The file is in place. A source another app still holds
                // goes with its folder, or when the session ends.
                let _ = folder_dir.remove_file(relative);
                return Ok(target);
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "every free name for the file is taken",
    ))
}

/// Copy `relative` of `folder`, whose path is `source`, to the new file
/// `target`.
pub(super) fn copy_exclusive(
    folder: &Dir,
    relative: &Path,
    source: &Path,
    target: &Path,
) -> io::Result<()> {
    let mut input = folder
        .open_with(
            relative,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        )?
        .into_std();
    let mut output = std::fs::File::create_new(target)?;
    let copied = copy_download_mark(&input, source, &output, target)
        .and_then(|_| io::copy(&mut input, &mut output))
        .and_then(|_| crate::durable::sync_all(&output));
    if let Err(error) = copied {
        drop(output);
        let _ = std::fs::remove_file(target);
        return Err(error);
    }
    Ok(())
}

pub(super) fn candidate_name(
    name: &std::ffi::OsStr,
    attempt: usize,
    naming: Naming,
) -> std::ffi::OsString {
    if attempt == 0 {
        return name.to_owned();
    }
    let path = Path::new(name);
    let stem = path.file_stem().unwrap_or(name);
    let mut renamed = stem.to_owned();
    renamed.push(match (naming, attempt) {
        (Naming::Recovered, 1) => " (recovered)".to_owned(),
        (Naming::Recovered, _) => format!(" (recovered {attempt})"),
        (Naming::Numbered, _) => format!(" {}", attempt + 1),
    });
    if let Some(extension) = path.extension() {
        renamed.push(".");
        renamed.push(extension);
    }
    renamed
}
