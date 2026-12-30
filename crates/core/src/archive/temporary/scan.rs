//! The startup scan for sessions of this user that ended without cleaning
//! up, and what to do with the work they left.

use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::fs::{Dir, OpenOptions};

use super::copy::{
    CopyRecord, CopyState, DRAG_COPY_GRACE_MS, DraggedSourceFile, LiveRecovery, Naming,
    PAYLOAD_DIR, RECORD_FILE, RecoveredEditorVersion, SavedRecovery, Sensitivity, Written, compare,
    completion_binding, dragged_source_files, dragged_source_unchanged, open_regular_at, place_new,
};
#[cfg(target_os = "macos")]
use super::copy::{RemoveFailure, macos};
use super::folder::{FOLDER_PREFIX, HANDED_OFF};
use super::save::{self, Finding, FoundSave, Settled};
use super::session::{
    APPLICATION, COPY_PREFIX, LOCK_FILE, MARKER_FILE, Marker, SESSION_PREFIX, Session, write_atomic,
};
use super::{RECORD_FORMAT, now_ms, private};
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveSnapshot, CancellationToken, EntryId, EntryKind,
    StagedInput,
};

/// Bounds of one scan. A session the scan cannot examine completely within
/// them is left untouched and offered again next time.
#[derive(Clone, Debug)]
pub struct ScanLimits {
    /// Abandoned sessions examined.
    pub sessions: usize,
    /// Entries read from one folder.
    pub entries: usize,
    /// Copies examined in one session.
    pub copies: usize,
    /// Folder levels searched below a copy's payload folder.
    pub depth: usize,
    /// The size of a marker or a copy's record.
    pub record_bytes: u64,
    /// The size of a save's record, which lists every file of the stage: a
    /// volume set or a split of many parts lists one per part.
    pub save_record_bytes: u64,
    /// Bytes read to compare copies with their recorded SHA-256.
    pub hash_bytes: u64,
    pub time: Duration,
    /// How long a spool folder of an earlier build must have been
    /// unchanged before it counts as stale. Those folders have no lock, so
    /// a running process cannot be told apart from one that ended.
    pub spool_age: Duration,
}

impl Default for ScanLimits {
    fn default() -> Self {
        Self {
            sessions: 64,
            entries: 4096,
            copies: 256,
            depth: 72,
            record_bytes: 64 * 1024,
            save_record_bytes: 64 * 1024 * 1024,
            hash_bytes: 1024 * 1024 * 1024,
            time: Duration::from_secs(10),
            spool_age: Duration::from_secs(24 * 60 * 60),
        }
    }
}

/// What the scan found in the recovery root.
#[derive(Debug, Default)]
pub struct RecoveryScan {
    /// Abandoned sessions with work to recover or discard. This process
    /// holds their locks until each is recovered, discarded or dropped.
    pub sessions: Vec<AbandonedSession>,
    /// Abandoned sessions that held nothing to keep, and were removed.
    pub cleared: usize,
    /// Sessions of running processes, left alone.
    pub active: usize,
    /// Folders of another user, or whose marker names another user.
    pub foreign: usize,
    /// Entries that are not session folders of this application.
    pub unrelated: usize,
    /// Links, never followed.
    pub links: usize,
    /// Spool folders an earlier build left beside the recovery root.
    pub spools: Option<StaleSpools>,
    /// A limit stopped the scan; what it did not examine is untouched.
    pub incomplete: bool,
    /// Failures to remove what was not needed. They name no file of an
    /// encrypted archive.
    pub problems: Vec<String>,
}

/// How a found copy compares with what its session wrote.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FoundState {
    /// Changed after it was written: work that exists nowhere else.
    Changed,
    /// It could not be compared completely, so it may have changed.
    Unverified,
    /// As written, but its archive is gone, so it is the only copy left.
    Unchanged,
}

/// A copy an abandoned session left that is worth keeping.
#[derive(Clone)]
pub struct FoundCopy {
    /// From an encrypted archive; its name is never shown.
    pub sensitive: bool,
    /// The archive it was read from, when the record names one.
    pub source: Option<PathBuf>,
    pub source_missing: bool,
    /// The entry's name, for an ordinary copy only.
    pub name: Option<String>,
    pub entry: Option<EntryId>,
    pub generation: Option<u64>,
    pub state: FoundState,
    pub size: u64,
    directory: String,
    /// The payload's path in the copy folder.
    payload: PathBuf,
    related_payloads: Vec<PathBuf>,
    dragged: bool,
    #[cfg(target_os = "macos")]
    offered: Vec<(PathBuf, Written)>,
    editor_update: Option<Box<EditorUpdate>>,
}

#[derive(Clone)]
struct EditorUpdate {
    revision: String,
    source_files: Vec<DraggedSourceFile>,
    original_digest: String,
    version: Option<RecoveredEditorVersion>,
}

/// A private recovery record the verified archive writer can acknowledge.
#[derive(Clone)]
pub(in crate::archive) struct RecoverySaveMarker(Arc<RecoverySave>);

struct RecoverySave {
    directory: Dir,
    owner: RecoveryOwner,
    source: PathBuf,
    revision: String,
    entry: EntryId,
    binding: String,
    written: Written,
}

enum RecoveryOwner {
    Live {
        session: Arc<Session>,
        saved: Arc<Mutex<Option<LiveRecovery>>>,
    },
    Abandoned {
        _lock: Arc<std::fs::File>,
    },
}

impl std::fmt::Debug for RecoverySaveMarker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RecoverySaveMarker")
            .finish_non_exhaustive()
    }
}

impl PartialEq for RecoverySaveMarker {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for RecoverySaveMarker {}

impl RecoverySaveMarker {
    pub(super) fn live(
        session: &Arc<Session>,
        payload: &Path,
        record: &CopyRecord,
        written: Written,
        saved: &Arc<Mutex<Option<LiveRecovery>>>,
    ) -> Result<Self, ArchiveError> {
        let Some(std::path::Component::Normal(copy)) = payload.components().next() else {
            return Err(ArchiveError::SourceChanged);
        };
        let source = crate::settings::decode_native_path(&record.source)
            .ok_or(ArchiveError::SourceChanged)?;
        let binding = record
            .completion_binding
            .clone()
            .ok_or(ArchiveError::SourceChanged)?;
        Ok(Self(Arc::new(RecoverySave {
            directory: session.dir()?.open_dir_nofollow(copy)?,
            owner: RecoveryOwner::Live {
                session: Arc::clone(session),
                saved: Arc::clone(saved),
            },
            source,
            revision: record.revision.clone(),
            entry: record.entry,
            binding,
            written,
        })))
    }

    pub(in crate::archive) fn acknowledge_all<'a>(
        markers: impl Iterator<Item = &'a Self>,
        saved: &ArchiveSnapshot,
    ) -> bool {
        let mut selected = markers
            .filter(|marker| saved.path() == marker.0.source)
            .peekable();
        if selected.peek().is_none() {
            return true;
        }
        let Some(source_files) = dragged_source_files(saved) else {
            return false;
        };
        let mut all_saved = true;
        for marker in selected {
            if marker.acknowledge(&source_files).is_err() {
                all_saved = false;
            }
        }
        all_saved
    }

    fn acknowledge(&self, source_files: &[DraggedSourceFile]) -> Result<(), ArchiveError> {
        let pending = &self.0;
        let live = match &pending.owner {
            RecoveryOwner::Live { session, saved } => {
                session.dir()?;
                Some(saved.lock().unwrap_or_else(PoisonError::into_inner))
            }
            RecoveryOwner::Abandoned { .. } => None,
        };
        let bound = ScanLimits::default().record_bytes;
        let file = open_regular_at(&pending.directory, Path::new(RECORD_FILE))?;
        let bytes = read_bounded_file(file, bound)?;
        let mut record: CopyRecord = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if record.format != RECORD_FORMAT
            || record.entry != pending.entry
            || record.revision != pending.revision
            || record.dragged_out_at.is_none()
            || record.completion_binding.as_ref() != Some(&pending.binding)
            || crate::settings::decode_native_path(&record.source).as_deref()
                != Some(pending.source.as_path())
        {
            return Err(ArchiveError::SourceChanged);
        }
        let saved = SavedRecovery {
            written: pending.written.clone(),
            source_files: source_files.to_vec(),
        };
        let at = now_ms();
        record.saved_recovery = Some(saved.clone());
        record.dragged_out_at = Some(at);
        let bytes = serde_json::to_vec_pretty(&record).map_err(io::Error::other)?;
        if bytes.len() as u64 > bound {
            return Err(io::Error::other("the recovery record is too large").into());
        }
        write_atomic(&pending.directory, RECORD_FILE, &bytes)?;
        if let Some(mut live) = live {
            *live = Some(LiveRecovery { saved, at });
        }
        Ok(())
    }
}

/// A recovered editor input and the original archive it may replace in.
#[derive(Clone, Debug)]
pub struct RecoveredEditorEdit {
    pub entry: EntryId,
    pub input: StagedInput,
    source: PathBuf,
    revision: String,
    source_files: Vec<DraggedSourceFile>,
}

impl RecoveredEditorEdit {
    /// Reject a changed source, including a byte-identical file that
    /// replaced the archive between staging and installation of the edit.
    pub fn check_archive(&self, snapshot: &ArchiveSnapshot) -> Result<(), ArchiveError> {
        if snapshot.path() != self.source
            || snapshot.metadata_revision != self.revision
            || !dragged_source_unchanged(&self.source_files)
        {
            return Err(ArchiveError::SourceChanged);
        }
        snapshot.check_backing()
    }
}

/// A session whose process has ended, locked by this process while the
/// user decides. Dropping it unlocks it and changes nothing.
#[derive(Debug)]
pub struct AbandonedSession {
    root: Dir,
    root_path: PathBuf,
    name: String,
    dir: Option<Dir>,
    lock: Option<Arc<std::fs::File>>,
    pub pid: u32,
    /// When it started, in milliseconds since the Unix epoch.
    pub started: u64,
    pub copies: Vec<FoundCopy>,
    /// Checked archives of saves that did not finish, left beside the
    /// archives they were writing.
    pub saves: Vec<FoundSave>,
    /// Private folders of other components, such as spools. They hold no
    /// work of the user and are deleted, never recovered.
    pub work_folders: usize,
    /// Saves that left nothing to keep, with what of their stages is left.
    settled: Vec<Settled>,
    /// Records kept when everything else goes, because their stage could
    /// not be removed.
    kept_records: Vec<String>,
    /// Copies and trees that another application may still be using.
    grace_copies: Vec<String>,
    /// The most entries read from one folder.
    entries: usize,
}

/// The outcome of [`AbandonedSession::recover_into`].
#[derive(Debug, Default)]
pub struct Recovered {
    /// Where each recovered file now is.
    pub moved: Vec<PathBuf>,
    /// What could not be moved, naming no file of an encrypted archive.
    pub failed: Vec<String>,
    /// The session folder was removed: everything in it was recovered.
    pub removed: bool,
}

enum Examined {
    // Boxed: a session with its saves is far larger than the other cases.
    Abandoned(Box<AbandonedSession>),
    Active,
    Foreign,
    Unrelated,
    /// More than the limits allow: left untouched.
    Unexamined,
}

impl Session {
    /// Look for sessions of this user that ended without cleaning up.
    /// Running sessions, other users' folders, entries that are not
    /// ArcForge session folders and links are never touched. An abandoned
    /// session that holds nothing to keep (copies that are unchanged and
    /// whose archives still exist) is removed; the others are returned
    /// locked for the user to decide. Blocking.
    pub fn scan(&self, limits: &ScanLimits, cancel: &CancellationToken) -> RecoveryScan {
        let mut scan = RecoveryScan::default();
        let deadline = Instant::now().checked_add(limits.time);
        let expired = || cancel.is_cancelled() || deadline.is_some_and(|end| Instant::now() >= end);
        let user = match private::current_user() {
            Ok(user) => user,
            Err(error) => {
                scan.problems
                    .push(format!("the current user is unknown: {error}"));
                scan.incomplete = true;
                return scan;
            }
        };
        let entries = match self.root_dir().entries() {
            Ok(entries) => entries,
            Err(error) => {
                scan.problems
                    .push(format!("the temporary folder could not be read: {error}"));
                scan.incomplete = true;
                return scan;
            }
        };
        let mut hash_budget = limits.hash_bytes;
        for (index, entry) in entries.enumerate() {
            if index >= limits.entries || expired() {
                scan.incomplete = true;
                break;
            }
            let Ok(entry) = entry else {
                scan.incomplete = true;
                continue;
            };
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else {
                scan.unrelated += 1;
                continue;
            };
            if name == self.name() {
                continue;
            }
            let Some(id) = session_id(name) else {
                scan.unrelated += 1;
                continue;
            };
            match self.root_dir().symlink_metadata(name) {
                Ok(metadata) if private::is_link(&metadata) => {
                    scan.links += 1;
                    continue;
                }
                Ok(metadata) if !metadata.is_dir() => {
                    scan.unrelated += 1;
                    continue;
                }
                Ok(_) => {}
                Err(_) => {
                    scan.incomplete = true;
                    continue;
                }
            }
            if scan.sessions.len() >= limits.sessions {
                scan.incomplete = true;
                break;
            }
            match examine(self, name, id, &user, limits, &mut hash_budget, &expired) {
                Examined::Abandoned(session) if session.holds_nothing() => {
                    match session.discard_session() {
                        Ok(true) => scan.cleared += 1,
                        Ok(false) => {}
                        Err(problem) => scan.problems.push(problem),
                    }
                }
                Examined::Abandoned(session) => scan.sessions.push(*session),
                Examined::Active => scan.active += 1,
                Examined::Foreign => scan.foreign += 1,
                Examined::Unrelated => scan.unrelated += 1,
                Examined::Unexamined => scan.incomplete = true,
            }
        }
        if !scan.incomplete {
            stale_spools(self.root(), limits, &expired, &mut scan);
        }
        // Fingerprinting an update is optional. Classify every ordinary
        // recovery offer before spending the remaining scan budget on it.
        for session in &mut scan.sessions {
            if expired() {
                break;
            }
            session.verify_editor_updates(&mut hash_budget, &expired);
        }
        scan
    }
}

impl Session {
    /// Remove the sessions of this user that ended and left only private
    /// folders of other components, such as extraction stages or spools.
    /// A session with a copy worth keeping stays for the desktop's recovery
    /// offer: copies are not compared with their records here, so any copy
    /// that might have changed counts. Running sessions and sessions the
    /// desktop is asking about are locked and left alone. Returns how many
    /// were removed. Blocking, within a short scan.
    pub fn clear_abandoned_work(&self) -> usize {
        let limits = ScanLimits {
            hash_bytes: 0,
            time: Duration::from_secs(2),
            ..ScanLimits::default()
        };
        let scan = self.scan(&limits, &CancellationToken::new());
        let mut cleared = scan.cleared;
        for session in scan.sessions {
            // Dropping the others unlocks them and changes nothing.
            if session.copies.is_empty()
                && session.saves.is_empty()
                && matches!(session.discard_session(), Ok(true))
            {
                cleared += 1;
            }
        }
        cleared
    }
}

/// The ID in a session folder's name: 32 lowercase hexadecimal digits.
pub(super) fn session_id(name: &str) -> Option<&str> {
    let id = name.strip_prefix(SESSION_PREFIX)?;
    (id.len() == 32
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
    .then_some(id)
}

/// Read a small file of `dir` through a handle that does not follow a link.
pub(super) fn read_bounded(dir: &Dir, name: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = dir.open_with(
        name,
        OpenOptions::new().read(true).follow(FollowSymlinks::No),
    )?;
    read_bounded_file(file.into_std(), limit)
}

fn read_bounded_file(file: std::fs::File, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the record is too large",
        ));
    }
    Ok(bytes)
}

fn examine(
    session: &Session,
    name: &str,
    id: &str,
    user: &str,
    limits: &ScanLimits,
    hash_budget: &mut u64,
    expired: &dyn Fn() -> bool,
) -> Examined {
    let root = session.root_dir();
    let Ok(dir) = root.open_dir_nofollow(name) else {
        return Examined::Unrelated;
    };
    match private::owned(&dir) {
        Ok(true) => {}
        Ok(false) => return Examined::Foreign,
        Err(_) => return Examined::Unrelated,
    }
    let Ok(bytes) = read_bounded(&dir, Path::new(MARKER_FILE), limits.record_bytes) else {
        return Examined::Unrelated;
    };
    let Ok(marker) = serde_json::from_slice::<Marker>(&bytes) else {
        return Examined::Unrelated;
    };
    if marker.format != RECORD_FORMAT || marker.application != APPLICATION || marker.session != id {
        return Examined::Unrelated;
    }
    if marker.user != user {
        return Examined::Foreign;
    }
    // A session locks its file before it writes the marker and keeps it
    // locked until its process ends, so a lock this scan can take belongs
    // to a session whose process is gone, whatever its process ID now
    // names.
    let Ok(lock) = dir
        .open_with(
            LOCK_FILE,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        )
        .map(cap_std::fs::File::into_std)
    else {
        return Examined::Unrelated;
    };
    if lock.try_lock().is_err() {
        // Locked by its running process, or a file system without locks,
        // where a running session cannot be told apart.
        return Examined::Active;
    }
    let Ok(entries) = dir.entries() else {
        return Examined::Unexamined;
    };
    let mut copies = Vec::new();
    let mut saves = Vec::new();
    let mut settled = Vec::new();
    let mut absent = Vec::new();
    let mut work_folders = 0;
    let mut grace_copies = Vec::new();
    let mut expired_drag_copies = Vec::new();
    for (index, entry) in entries.enumerate() {
        if index >= limits.entries
            || copies.len() + saves.len() + grace_copies.len() + expired_drag_copies.len()
                >= limits.copies
            || expired()
        {
            return Examined::Unexamined;
        }
        let Ok(entry) = entry else {
            return Examined::Unexamined;
        };
        let file_name = entry.file_name();
        if let Some(name) = file_name.to_str().filter(|name| save::record_name(name)) {
            match dir.symlink_metadata(name) {
                Ok(metadata) if metadata.is_file() && !private::is_link(&metadata) => {}
                // Anything else is removed with the session.
                Ok(_) => continue,
                Err(_) => return Examined::Unexamined,
            }
            match save::examine(&dir, name, limits) {
                Ok(Finding::Kept(found)) => saves.push(found),
                Ok(Finding::Settled(save)) => settled.push(save),
                // Kept for a later scan; the rest of the session is
                // examined and offered as usual.
                Ok(Finding::Absent(record)) => absent.push(record),
                Err(()) => return Examined::Unexamined,
            }
            continue;
        }
        if let Some(name) = file_name
            .to_str()
            .filter(|name| name.starts_with(FOLDER_PREFIX))
        {
            match dir.symlink_metadata(name) {
                Ok(metadata) if metadata.is_dir() && !private::is_link(&metadata) => {
                    let Ok(folder) = dir.open_dir_nofollow(name) else {
                        return Examined::Unexamined;
                    };
                    match folder.symlink_metadata(HANDED_OFF) {
                        // Treat even an unreadable marker as a reason to keep
                        // a tree that another application may still use.
                        Ok(_) => grace_copies.push(name.to_owned()),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => work_folders += 1,
                        Err(_) => return Examined::Unexamined,
                    }
                }
                Ok(_) => {}
                Err(_) => return Examined::Unexamined,
            }
            continue;
        }
        let Some(directory) = file_name
            .to_str()
            .filter(|name| name.starts_with(COPY_PREFIX))
        else {
            continue;
        };
        match dir.symlink_metadata(directory) {
            Ok(metadata) if metadata.is_dir() && !private::is_link(&metadata) => {}
            // A link or a stray file is removed with the session.
            Ok(_) => continue,
            Err(_) => return Examined::Unexamined,
        }
        match found_copy(&dir, name, directory, limits, hash_budget, expired) {
            Ok(CopyFinding::Recover(found)) => copies.push(found),
            Ok(CopyFinding::Grace) => grace_copies.push(directory.to_owned()),
            Ok(CopyFinding::ExpiredDrag) => expired_drag_copies.push(directory.to_owned()),
            Ok(CopyFinding::Remove) => {}
            Err(()) => return Examined::Unexamined,
        }
    }
    // A recovery decision can be delayed while an editor continues writing.
    // Clean expired copies only in the automatic scan, not from an old alert.
    if !copies.is_empty() || !saves.is_empty() || work_folders > 0 {
        grace_copies.extend(expired_drag_copies);
    }
    let Ok(root) = root.try_clone() else {
        return Examined::Unexamined;
    };
    Examined::Abandoned(Box::new(AbandonedSession {
        root,
        root_path: session.root().to_path_buf(),
        name: name.to_owned(),
        dir: Some(dir),
        lock: Some(Arc::new(lock)),
        pid: marker.pid,
        started: marker.started,
        copies,
        saves,
        work_folders,
        settled,
        kept_records: absent,
        grace_copies,
        entries: limits.entries,
    }))
}

enum CopyFinding {
    Recover(FoundCopy),
    Grace,
    ExpiredDrag,
    Remove,
}

/// The copy in `directory` of a session folder, if it is worth keeping.
/// `Err` when it could not be examined.
fn found_copy(
    dir: &Dir,
    session_name: &str,
    directory: &str,
    limits: &ScanLimits,
    hash_budget: &mut u64,
    expired: &dyn Fn() -> bool,
) -> Result<CopyFinding, ()> {
    let folder = dir.open_dir_nofollow(directory).map_err(|_| ())?;
    let record = match read_bounded(&folder, Path::new(RECORD_FILE), limits.record_bytes) {
        // A copy gets its record before it is handed to any application,
        // so a copy without one was never opened: it is partial output.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(CopyFinding::Remove),
        Err(_) => None,
        Ok(bytes) => serde_json::from_slice::<CopyRecord>(&bytes)
            .ok()
            .filter(|record| record.format == RECORD_FORMAT),
    };
    let binding = record.as_ref().and_then(|record| {
        record.dragged_out_at?;
        record.completion_binding.as_deref()
    });
    let has_binding = binding.is_some();
    let prefix = Path::new(session_name).join(directory);
    let PayloadFiles { recorded, other } = find_payload(
        &folder,
        limits,
        expired,
        binding.map(|binding| (prefix.as_path(), binding)),
    )?;
    let matched = recorded.is_some();
    // Include even the unmodified original if the editor saved a new name
    // beside it. Only the new name may appear in the recovery question.
    #[cfg(target_os = "macos")]
    let offered = if record.as_ref().is_some_and(|r| r.dragged_out_at.is_some()) {
        recorded
            .iter()
            .chain(&other)
            .map(|path| {
                let version = macos::version(&folder, path).map_err(|_| ())?;
                Ok((path.clone(), version))
            })
            .collect::<Result<Vec<_>, ()>>()?
    } else {
        Vec::new()
    };
    let mut other = other.into_iter();
    let Some(mut payload) = recorded.or_else(|| other.next()) else {
        // Nothing was written, or the other application removed it.
        return Ok(CopyFinding::Remove);
    };
    let Some(record) = record else {
        // A record of another format, or one that cannot be read: its file
        // may be work, and is treated as private.
        let size = folder
            .symlink_metadata(&payload)
            .map_or(0, |metadata| metadata.len());
        return Ok(CopyFinding::Recover(FoundCopy {
            sensitive: true,
            source: None,
            source_missing: false,
            name: None,
            entry: None,
            generation: None,
            state: FoundState::Unverified,
            size,
            directory: directory.to_owned(),
            payload,
            related_payloads: Vec::new(),
            dragged: false,
            #[cfg(target_os = "macos")]
            offered: Vec::new(),
            editor_update: None,
        }));
    };
    let (written, source_files) = match &record.saved_recovery {
        Some(saved) => (&saved.written, saved.source_files.as_slice()),
        None => (
            &record.written,
            record.dragged_source.as_deref().unwrap_or_default(),
        ),
    };
    let hash = written.sha256.is_some() && written.size <= *hash_budget;
    if hash {
        *hash_budget -= written.size;
    }
    let source = crate::settings::decode_native_path(&record.source);
    let source_missing = source.as_ref().is_some_and(|source| {
        matches!(std::fs::symlink_metadata(source), Err(error) if error.kind() == io::ErrorKind::NotFound)
    });
    let within_drag_grace = source.is_some()
        && !source_missing
        && record
            .dragged_out_at
            .is_some_and(|time| now_ms().saturating_sub(time) < DRAG_COPY_GRACE_MS);
    let state = if !matched {
        // Another file left beside the editor's path may be worth keeping,
        // but there is no evidence that it is the archive member's edit.
        FoundState::Unverified
    } else {
        match compare(&folder, &payload, written, hash.then_some(expired)) {
            Ok(CopyState::Missing) => match other.next() {
                Some(file) => {
                    payload = file;
                    FoundState::Unverified
                }
                None => return Ok(CopyFinding::Remove),
            },
            Ok(CopyState::Modified) => FoundState::Changed,
            Ok(CopyState::Unmodified) if within_drag_grace => return Ok(CopyFinding::Grace),
            Ok(CopyState::Unmodified) if !hash => FoundState::Unverified,
            Ok(CopyState::Unmodified) if source_missing || source.is_none() => {
                FoundState::Unchanged
            }
            Ok(CopyState::Unmodified) if record.dragged_out_at.is_some() => {
                if let Some(file) = other.next() {
                    payload = file;
                } else if dragged_source_unchanged(source_files) {
                    #[cfg(target_os = "macos")]
                    if expired() || macos::inspect(&folder, &payload, Instant::now()).is_err() {
                        return Ok(CopyFinding::Grace);
                    }
                    return Ok(CopyFinding::ExpiredDrag);
                }
                FoundState::Unverified
            }
            // An ordinary editor copy can use the existing cleanup rules.
            Ok(CopyState::Unmodified) => return Ok(CopyFinding::Remove),
            Err(_) => FoundState::Unverified,
        }
    };
    let size = folder
        .symlink_metadata(&payload)
        .map_or(written.size, |metadata| metadata.len());
    let editor_update = match (state, source.as_deref(), has_binding) {
        (FoundState::Changed, Some(source), true) => {
            EditorUpdate::candidate(source, &record).map(Box::new)
        }
        _ => None,
    };
    Ok(CopyFinding::Recover(FoundCopy {
        sensitive: record.sensitive,
        source,
        source_missing,
        name: if record.sensitive { None } else { record.name },
        entry: Some(record.entry),
        generation: Some(record.generation),
        state,
        size,
        directory: directory.to_owned(),
        payload,
        related_payloads: other.collect(),
        #[cfg(target_os = "macos")]
        offered,
        dragged: record.dragged_out_at.is_some(),
        editor_update,
    }))
}

impl EditorUpdate {
    fn candidate(source: &Path, record: &CopyRecord) -> Option<Self> {
        if record.saved_recovery.is_some() {
            return None;
        }
        let source_files = record.dragged_source.as_ref()?;
        if !source_files
            .iter()
            .any(|file| crate::settings::decode_native_path(&file.path).as_deref() == Some(source))
        {
            return None;
        }
        Some(Self {
            revision: record.revision.clone(),
            source_files: source_files.clone(),
            original_digest: record.written.sha256.clone()?,
            version: None,
        })
    }
}

#[derive(Default)]
struct PayloadFiles {
    recorded: Option<PathBuf>,
    other: Vec<PathBuf>,
}

/// Find the recorded payload path without following links. A file left
/// beside it can outlive grace cleanup and still be recovered as a file.
fn find_payload(
    folder: &Dir,
    limits: &ScanLimits,
    expired: &dyn Fn() -> bool,
    binding: Option<(&Path, &str)>,
) -> Result<PayloadFiles, ()> {
    let mut found = PayloadFiles::default();
    let Ok(start) = folder.open_dir_nofollow(PAYLOAD_DIR) else {
        return Ok(found);
    };
    let mut stack = vec![(start, PathBuf::from(PAYLOAD_DIR), 0_usize)];
    let mut read = 0_usize;
    while let Some((dir, path, depth)) = stack.pop() {
        for entry in dir.entries().map_err(|_| ())? {
            read += 1;
            if read > limits.entries || expired() {
                return Err(());
            }
            let entry = entry.map_err(|_| ())?;
            let name = entry.file_name();
            let metadata = dir.symlink_metadata(&name).map_err(|_| ())?;
            if private::is_link(&metadata) {
                continue;
            }
            if metadata.is_file() {
                let file = path.join(&name);
                if binding.is_none_or(|(prefix, digest)| {
                    completion_binding(&prefix.join(&file)) == digest
                }) {
                    found.recorded = Some(file);
                    if binding.is_none() {
                        return Ok(found);
                    }
                } else {
                    found.other.push(file);
                }
            }
            if metadata.is_dir() {
                if depth >= limits.depth {
                    return Err(());
                }
                let child = dir.open_dir_nofollow(&name).map_err(|_| ())?;
                stack.push((child, path.join(&name), depth + 1));
            }
        }
    }
    Ok(found)
}

// Recheck the file count as well as the versions. A new Save As file
// beside an unchanged path must not be deleted with the old folder.
#[cfg(target_os = "macos")]
pub(super) fn check_payload_count(
    folder: &Dir,
    payload: &Path,
    count: usize,
    started: Instant,
) -> Result<(), RemoveFailure> {
    let limits = ScanLimits::default();
    let binding = completion_binding(payload);
    let found = find_payload(
        folder,
        &limits,
        &|| started.elapsed() >= limits.time,
        Some((Path::new(""), &binding)),
    );
    if matches!(found, Ok(files) if files.recorded.is_some() && files.other.len() + 1 == count) {
        Ok(())
    } else {
        Err(RemoveFailure::Failed(
            "The files in the working folder changed or could not be checked. Review them again."
                .into(),
        ))
    }
}

impl std::fmt::Debug for FoundCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = f.debug_struct("FoundCopy");
        debug
            .field("sensitive", &self.sensitive)
            .field("source", &self.source)
            .field("source_missing", &self.source_missing)
            .field("name", &self.name)
            .field("entry", &self.entry)
            .field("generation", &self.generation)
            .field("state", &self.state)
            .field("size", &self.size)
            .field("directory", &self.directory);
        // The payload's path holds the entry's name.
        if !self.sensitive {
            debug.field("payload", &self.payload);
        }
        debug.finish()
    }
}

impl FoundCopy {
    // Saving a group can take long enough for an editor to change or
    // reopen a pending sibling. Check the entire group after copying,
    // then check each pair of names before releasing the working file.
    #[cfg(target_os = "macos")]
    fn recover_dragged(
        &self,
        dir: &Dir,
        folder: &Path,
        recovered: &mut Recovered,
    ) -> io::Result<()> {
        let source = dir.open_dir_nofollow(&self.directory)?;
        let destination = Dir::open_ambient_dir(folder, cap_std::ambient_authority())?;
        let mut placed = Vec::new();
        let check = (|| {
            let versions = self
                .offered
                .iter()
                .map(|(p, v)| (p, v))
                .collect::<std::collections::BTreeMap<_, _>>();
            for path in std::iter::once(&self.payload).chain(&self.related_payloads) {
                let expected = *versions
                    .get(path)
                    .ok_or_else(|| io::Error::other("missing file version"))?;
                let receipt = save::Placed::editor_copy(&source, path, expected, &destination)?;
                placed.push((path, expected, receipt));
            }
            if placed
                .iter()
                .any(|(_, _, receipt)| !receipt.present(&destination))
            {
                return Err(io::Error::other("a recovered file changed during the copy"));
            }
            Ok(())
        })();
        if let Err(problem) = check {
            for (_, _, receipt) in placed {
                if receipt.present(&destination) {
                    let _ = destination.remove_file(receipt.name);
                }
            }
            return Err(problem);
        }
        recovered.moved.extend(
            placed
                .iter()
                .map(|(_, _, receipt)| folder.join(&receipt.name)),
        );
        for (path, expected, receipt) in placed {
            // An editor can open a sibling without locking or changing it.
            // Each release has its own deadline after the potentially slow
            // copy. A previous group lookup cannot authorize an unlink.
            macos::recheck(&source, path, expected, Instant::now())
                .map_err(|_| io::Error::other("the working file is busy or has changed"))?;
            if !receipt.present(&destination) {
                return Err(io::Error::other("a recovered file changed during the copy"));
            }
            macos::check_version(&source, path, expected)?;
            source.remove_file(path)?;
            #[cfg(test)]
            if let Some(after) = AFTER_RECOVER.take() {
                after(&source, path);
            }
        }
        Ok(())
    }

    // Another Save As may arrive during a long recovery. Remove only
    // empty parents of the files we moved, deepest first. Leave copy.json
    // intact if anything remains, so the next scan can offer it.
    #[cfg(target_os = "macos")]
    fn finish_drag_recovery(&self, dir: &Dir) -> io::Result<()> {
        let folder = dir.open_dir_nofollow(&self.directory)?;
        let mut parents = std::collections::BTreeSet::new();
        for path in std::iter::once(&self.payload).chain(&self.related_payloads) {
            for parent in path.ancestors().skip(1) {
                if parent.as_os_str().is_empty() || !parents.insert(parent) {
                    break;
                }
            }
        }
        for parent in parents.into_iter().rev() {
            folder.remove_dir(parent)?;
        }
        Ok(())
    }

    // The session lock excludes another recovery scan, but the original
    // editor may still be writing after the user chose Quit Anyway.
    #[cfg(target_os = "macos")]
    fn check_handoff(&self, dir: &Dir, started: Instant) -> Result<(), String> {
        if !self.dragged {
            return Ok(());
        }
        let folder = dir
            .open_dir_nofollow(&self.directory)
            .map_err(|_| "the temporary copy is unavailable")?;
        let explain = |reason| match reason {
            RemoveFailure::Locked => "another app still has the file open".to_string(),
            RemoveFailure::Failed(message) => message,
        };
        macos::recheck_all(&folder, &self.offered, started).map_err(explain)?;
        check_payload_count(&folder, &self.payload, self.offered.len(), started).map_err(explain)
    }

    /// A dragged copy can remain in another app after a normal quit.
    pub fn was_dragged_out(&self) -> bool {
        self.dragged
    }

    /// The original archive to reopen before offering an in-archive update.
    /// A later check must still match its revision and the recovery version.
    pub fn editor_update_source(&self) -> Option<&Path> {
        self.editor_update.as_ref()?.version.as_ref()?;
        self.source.as_deref()
    }

    /// How a recovery prompt refers to this copy: its name for an ordinary
    /// copy, never for one from an encrypted archive.
    pub fn file_name(&self) -> Option<&std::ffi::OsStr> {
        if self.sensitive {
            None
        } else {
            self.payload.file_name()
        }
    }

    fn describe(&self) -> String {
        let archive = self
            .source
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(
                || "an unknown archive".to_owned(),
                |name| format!("“{}”", name.to_string_lossy()),
            );
        match (&self.name, self.sensitive) {
            (Some(name), false) => format!("“{name}” from {archive}"),
            _ => format!("a decrypted file from {archive}"),
        }
    }
}

impl AbandonedSession {
    fn verify_editor_updates(&mut self, hash_budget: &mut u64, expired: &dyn Fn() -> bool) {
        let Some(directory) = &self.dir else {
            return;
        };
        for copy in &mut self.copies {
            if expired() {
                break;
            }
            let Some(update) = &mut copy.editor_update else {
                continue;
            };
            if copy.size > *hash_budget || !dragged_source_unchanged(&update.source_files) {
                continue;
            }
            let Ok(folder) = directory.open_dir_nofollow(&copy.directory) else {
                continue;
            };
            let sensitivity = if copy.sensitive {
                Sensitivity::Sensitive
            } else {
                Sensitivity::Ordinary
            };
            update.version = RecoveredEditorVersion::observe(
                &folder,
                &copy.payload,
                &update.original_digest,
                sensitivity,
                hash_budget,
                expired,
            );
        }
    }

    /// Hide an already staged copy from this recovery decision and leave
    /// its whole folder in place. Save is a separate user action.
    pub fn leave_staged_copy(&mut self, index: usize) {
        if index < self.copies.len() {
            let copy = self.copies.remove(index);
            self.grace_copies.push(copy.directory);
        }
    }

    /// Keep a failed update available only as a file for this decision.
    pub fn refuse_editor_update(&mut self, index: usize) {
        if let Some(copy) = self.copies.get_mut(index) {
            copy.editor_update = None;
        }
    }

    /// Freeze the changed copy for the exact entry in the reopened archive.
    /// An archive or editor save made after scanning invalidates the update.
    /// Neither the source archive nor the editor's copy is written or removed.
    pub fn stage_editor_update(
        &self,
        index: usize,
        snapshot: &ArchiveSnapshot,
        session: &Arc<Session>,
        cancel: &CancellationToken,
        progress: &mut impl FnMut(u64),
    ) -> Result<Option<RecoveredEditorEdit>, ArchiveError> {
        cancel.check()?;
        let Some(copy) = self.copies.get(index) else {
            return Ok(None);
        };
        let (Some(update), Some(entry), Some(directory), Some(lock)) =
            (&copy.editor_update, copy.entry, &self.dir, &self.lock)
        else {
            return Ok(None);
        };
        let Some(version) = &update.version else {
            return Ok(None);
        };
        if copy.source.as_deref() != Some(snapshot.path())
            || snapshot.metadata_revision != update.revision
            || snapshot
                .entry(entry)
                .is_none_or(|entry| entry.kind != EntryKind::File)
            || !dragged_source_unchanged(&update.source_files)
        {
            return Err(ArchiveError::SourceChanged);
        }
        snapshot.require(ArchiveCapability::AddFiles)?;
        snapshot.check_backing()?;
        let directory = directory.open_dir_nofollow(&copy.directory)?;
        let staged = version.stage(&directory, &copy.payload, session, cancel, progress)?;
        cancel.check()?;
        snapshot.check_backing()?;
        if !dragged_source_unchanged(&update.source_files) {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(staged.map(|input| {
            let source = snapshot.path().to_owned();
            let marker = RecoverySaveMarker(Arc::new(RecoverySave {
                directory,
                owner: RecoveryOwner::Abandoned {
                    _lock: Arc::clone(lock),
                },
                source: source.clone(),
                revision: update.revision.clone(),
                entry,
                binding: completion_binding(
                    &Path::new(&self.name)
                        .join(&copy.directory)
                        .join(&copy.payload),
                ),
                written: version.written.clone(),
            }));
            RecoveredEditorEdit {
                entry,
                input: input.with_recovery_save_marker(marker),
                source,
                revision: update.revision.clone(),
                source_files: update.source_files.clone(),
            }
        }))
    }

    /// The session folder's name, which holds no file name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Nothing in it is worth keeping or asking about.
    fn holds_nothing(&self) -> bool {
        self.copies.is_empty() && self.saves.is_empty() && self.work_folders == 0
    }

    /// Delete the session's recoverable work and unused files, preserving
    /// unchanged dragged-out copies during their grace period. Removal works
    /// through handles opened inside the recovery root and never follows a
    /// link, so it cannot reach anything outside the session's folder. The
    /// stage a save left beside its archive goes first, through a handle to
    /// that folder, and only its files: a checked archive that is not in
    /// place, partial output, and the stage's own names of published files,
    /// each only while its published name still names it. A save's record
    /// goes only once its stage is gone. The marker goes last, so a failed
    /// removal is found again next time.
    pub fn discard(self) -> Result<(), String> {
        self.discard_session().map(|_| ())
    }

    fn discard_session(mut self) -> Result<bool, String> {
        let Some(dir) = self.dir.take() else {
            return Ok(false);
        };
        let mut failed = 0_usize;
        let mut reason = None;
        let mut kept = std::mem::take(&mut self.kept_records);
        kept.append(&mut self.grace_copies);
        let cleaned = self
            .settled
            .iter()
            .map(|save| (&save.record, save.clean(self.entries)))
            .chain(
                self.saves
                    .iter()
                    .map(|save| (&save.record, save.discard(self.entries))),
            );
        for (record, result) in cleaned {
            if let Err(error) = result {
                failed += 1;
                reason.get_or_insert_with(|| {
                    if private::locked(&error) {
                        "another app has a file open".to_owned()
                    } else {
                        error.to_string()
                    }
                });
                kept.push(record.clone());
            }
        }
        #[cfg(target_os = "macos")]
        let started = Instant::now();
        let entries = dir
            .entries()
            .map_err(|error| format!("an abandoned session folder could not be read: {error}"))?;
        for entry in entries {
            let entry = entry
                .map_err(|error| format!("an abandoned session item could not be read: {error}"))?;
            let name = entry.file_name();
            if name == LOCK_FILE
                || name == MARKER_FILE
                || kept.iter().any(|record| name == record.as_str())
            {
                continue;
            }
            #[cfg(target_os = "macos")]
            if let Some(copy) = self
                .copies
                .iter()
                .find(|copy| name == copy.directory.as_str())
                && let Err(problem) = copy.check_handoff(&dir, started)
            {
                failed += 1;
                reason.get_or_insert(problem);
                continue;
            }
            let result = match dir.symlink_metadata(&name) {
                Ok(metadata) if metadata.is_dir() && !private::is_link(&metadata) => {
                    dir.remove_dir_all(&name)
                }
                Ok(_) => dir.remove_file_or_symlink(&name),
                Err(error) => Err(error),
            };
            if let Err(error) = result {
                failed += 1;
                reason.get_or_insert_with(|| {
                    if private::locked(&error) {
                        "another app has a file open".to_owned()
                    } else {
                        error.to_string()
                    }
                });
            }
        }
        if failed > 0 {
            return Err(format!(
                "{failed} item(s) of an abandoned session could not be removed: {}",
                reason.unwrap_or_default()
            ));
        }
        if !kept.is_empty() {
            // The marker stays with the files kept for a later scan.
            return Ok(false);
        }
        let _ = dir.remove_file(MARKER_FILE);
        drop(dir);
        drop(self.lock.take());
        self.root
            .remove_dir_all(&self.name)
            .map(|()| true)
            .map_err(|error| format!("an abandoned session folder could not be removed: {error}"))
    }

    /// Move every copy worth keeping into `folder`, under its own name, or
    /// with " (recovered)" added where that name is taken; nothing in
    /// `folder` is replaced. The checked archive of a save that did not
    /// finish goes there under the name of the archive it was writing, and
    /// a volume set into a new folder named after it; the archive on disk
    /// is not changed. When everything was moved, the session's folder is
    /// removed.
    pub fn recover_into(mut self, folder: &Path) -> Recovered {
        let mut recovered = Recovered::default();
        let Some(dir) = self.dir.as_ref() else {
            return recovered;
        };
        let session_path = self.root_path.join(&self.name);
        for copy in &self.copies {
            #[cfg(target_os = "macos")]
            if let Err(problem) = copy.check_handoff(dir, Instant::now()) {
                recovered
                    .failed
                    .push(format!("{} could not be moved: {problem}", copy.describe()));
                continue;
            }
            #[cfg(target_os = "macos")]
            if copy.dragged {
                if let Err(problem) = copy.recover_dragged(dir, folder, &mut recovered) {
                    recovered
                        .failed
                        .push(format!("{} could not be moved: {problem}", copy.describe()));
                }
                continue;
            }
            for payload in std::iter::once(&copy.payload).chain(&copy.related_payloads) {
                match recover_one(dir, &session_path, copy, payload, folder) {
                    Ok(path) => recovered.moved.push(path),
                    Err(error) => recovered
                        .failed
                        .push(format!("{} could not be moved: {error}", copy.describe())),
                }
            }
        }
        let mut unmoved = Vec::new();
        for save in std::mem::take(&mut self.saves) {
            match save.recover_into(folder, self.entries) {
                Ok((path, cleaned)) => {
                    recovered.moved.push(path);
                    // What is left of a stage that could not be removed
                    // is looked at again next time.
                    if !cleaned {
                        self.kept_records.push(save.record.clone());
                    }
                }
                Err(error) => {
                    recovered
                        .failed
                        .push(format!("{} could not be moved: {error}", save.describe()));
                    unmoved.push(save);
                }
            }
        }
        self.saves = unmoved;
        #[cfg(target_os = "macos")]
        if recovered.failed.is_empty() {
            for copy in self.copies.iter().filter(|copy| copy.dragged) {
                if copy.offered.len() > 1 + copy.related_payloads.len() {
                    // The unchanged original was not among the files to
                    // move. Leave it for a fresh scan of its current version.
                    self.grace_copies.push(copy.directory.clone());
                } else if copy.finish_drag_recovery(dir).is_err() {
                    recovered.failed.push(format!(
                        "{} was recovered, but the working folder could not be cleared. Review it again.",
                        copy.describe()
                    ));
                }
            }
        }
        if recovered.failed.is_empty() {
            self.copies.clear();
            match self.discard_session() {
                Ok(removed) => recovered.removed = removed,
                Err(problem) => recovered.failed.push(problem),
            }
        }
        recovered
    }
}

#[cfg(all(test, target_os = "macos"))]
thread_local! {
    pub(super) static AFTER_RECOVER: std::cell::Cell<Option<AfterMove>> = const { std::cell::Cell::new(None) };
}

#[cfg(all(test, target_os = "macos"))]
type AfterMove = fn(&Dir, &Path);

fn recover_one(
    dir: &Dir,
    session_path: &Path,
    copy: &FoundCopy,
    payload: &Path,
    folder: &Path,
) -> io::Result<PathBuf> {
    let copy_folder = dir.open_dir_nofollow(&copy.directory)?;
    let metadata = copy_folder.symlink_metadata(payload)?;
    if private::is_link(&metadata) || !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "it is no longer a regular file",
        ));
    }
    let source = session_path.join(&copy.directory).join(payload);
    place_new(&copy_folder, payload, &source, folder, Naming::Recovered)
}

const SPOOL_PREFIX: &str = "arcforge-spool-";

/// Spool folders that builds before the session folder wrote beside the
/// recovery root, `arcforge-spool-<24 hex digits>`, each with the private
/// copy of an archive opened inside another archive. They may hold
/// decrypted data and their file names may come from an encrypted
/// archive, so they are counted and never named.
#[derive(Debug)]
pub struct StaleSpools {
    parent: Dir,
    folders: Vec<String>,
    bytes: u64,
}

impl StaleSpools {
    pub fn len(&self) -> usize {
        self.folders.len()
    }

    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
    }

    /// The bytes their files take.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Delete the folders. Each is opened again without following a link
    /// and checked to belong to this user; only its regular files and then
    /// the empty folder are removed. Returns what could not be removed.
    pub fn discard(self) -> Vec<String> {
        let mut failed = Vec::new();
        for name in &self.folders {
            if let Err(error) = discard_spool(&self.parent, name) {
                failed.push(format!("a spool folder could not be removed: {error}"));
            }
        }
        failed
    }
}

fn discard_spool(parent: &Dir, name: &str) -> io::Result<()> {
    let folder = parent.open_dir_nofollow(name)?;
    if !private::owned(&folder)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "it now belongs to another user",
        ));
    }
    for entry in folder.entries()? {
        let entry = entry?;
        let file_name = entry.file_name();
        let metadata = folder.symlink_metadata(&file_name)?;
        if private::is_link(&metadata) || !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "it now holds something other than files",
            ));
        }
        folder.remove_file(&file_name)?;
    }
    drop(folder);
    parent.remove_dir(name)
}

fn spool_name(name: &str) -> bool {
    name.strip_prefix(SPOOL_PREFIX).is_some_and(|id| {
        id.len() == 24
            && id
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Find stale spool folders beside `root`: plain folders of this user, with
/// only a few regular files and nothing else, unchanged for
/// [`ScanLimits::spool_age`]. A link, another user's folder and anything
/// else is left alone.
fn stale_spools(
    root: &Path,
    limits: &ScanLimits,
    expired: &dyn Fn() -> bool,
    scan: &mut RecoveryScan,
) {
    const FILES: usize = 16;
    let Some(parent_path) = root.parent() else {
        return;
    };
    let Ok(parent) = Dir::open_ambient_dir(parent_path, cap_std::ambient_authority()) else {
        return;
    };
    let Ok(entries) = parent.entries() else {
        return;
    };
    let now = std::time::SystemTime::now();
    let mut folders = Vec::new();
    let mut bytes = 0_u64;
    for (index, entry) in entries.enumerate() {
        if index >= limits.entries || expired() {
            scan.incomplete = true;
            break;
        }
        let Ok(entry) = entry else {
            continue;
        };
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str().filter(|name| spool_name(name)) else {
            continue;
        };
        match parent.symlink_metadata(name) {
            Ok(metadata) if private::is_link(&metadata) => {
                scan.links += 1;
                continue;
            }
            Ok(metadata) if metadata.is_dir() => {}
            _ => {
                scan.unrelated += 1;
                continue;
            }
        }
        let Ok(folder) = parent.open_dir_nofollow(name) else {
            scan.unrelated += 1;
            continue;
        };
        match private::owned(&folder) {
            Ok(true) => {}
            Ok(false) => {
                scan.foreign += 1;
                continue;
            }
            Err(_) => {
                scan.unrelated += 1;
                continue;
            }
        }
        let Some((newest, size)) = spool_contents(&folder, FILES) else {
            scan.unrelated += 1;
            continue;
        };
        if now
            .duration_since(newest)
            .is_ok_and(|age| age >= limits.spool_age)
        {
            folders.push(name.to_owned());
            bytes = bytes.saturating_add(size);
        } else {
            // Possibly in use by a running build without a session lock.
            scan.active += 1;
        }
    }
    if !folders.is_empty() {
        scan.spools = Some(StaleSpools {
            parent,
            folders,
            bytes,
        });
    }
}

/// The newest modification time of a spool folder and its files, and their
/// size; `None` when it holds anything but up to `limit` regular files.
fn spool_contents(folder: &Dir, limit: usize) -> Option<(std::time::SystemTime, u64)> {
    let mut newest = folder.dir_metadata().ok()?.modified().ok()?.into_std();
    let mut size = 0_u64;
    for (index, entry) in folder.entries().ok()?.enumerate() {
        if index >= limit {
            return None;
        }
        let entry = entry.ok()?;
        let metadata = folder.symlink_metadata(entry.file_name()).ok()?;
        if private::is_link(&metadata) || !metadata.is_file() {
            return None;
        }
        newest = newest.max(metadata.modified().ok()?.into_std());
        size = size.saturating_add(metadata.len());
    }
    Some((newest, size))
}
