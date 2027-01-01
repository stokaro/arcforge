//! Archive items handed to other windows and applications through files
//! (#55).
//!
//! Cut or Copy in an archive window names the items on the clipboard and
//! creates a transfer folder for them in the session. Nothing is extracted
//! until something needs the files: another application, after the window
//! lost focus, or another ArcForge window that asks for them. The items are
//! then extracted below `items/` and listed in `ready.json`, and the window
//! can put their paths on the clipboard.
//!
//! ```text
//! work-<n>/          purpose "transfer"
//!   work.json        whether it may hold decrypted data
//!   transfer.json    the transfer's ID, the hash of the clipboard text that
//!                    names it, whether it was cut, and the archive's file
//!                    name; never an entry's name
//!   live             a cut whose source can still remove its items
//!   wanted           another window asked for the files
//!   ready.json       the extracted items, by path below items/
//!   names.json       the names in the archive of those that have another
//!                    one below items/, because the disk cannot hold it
//!   failed.json      why they could not be extracted
//!   moved.json       written by the window that saved the items, with the
//!                    paths it saved
//!   items/           the extracted items, with their archive paths as far
//!                    as the disk can hold them
//! ```
//!
//! Another window that pastes the items does not read them in place: it
//! first copies them into its own session. Closing the source window or
//! editing a file on the clipboard cannot change a pending paste. For a
//! cut, the target records what it saved in `moved.json`. Only then does
//! the source stage the removal of those items as an ordinary edit.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use cap_fs_ext::DirExt as _;
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::copy::Sensitivity;
use super::folder::{FOLDER_PREFIX, FOLDER_RECORD, FolderRecord, PrivateFolder};
use super::session::{LOCK_FILE, SESSION_PREFIX, Session, write_atomic};
use super::{RECORD_FORMAT, hex, private};
use crate::archive::free_space::{SpaceChecked, check_needed, volume_space};
use crate::archive::inputs::InputStamp;
use crate::archive::{
    ArchiveError, CancellationToken, ChangedName, InputNames, NameProblem, StagedInput,
};

/// The purpose word of a transfer folder.
const PURPOSE: &str = "transfer";
const TICKET: &str = "transfer.json";
const LIVE: &str = "live";
const WANTED: &str = "wanted";
const READY: &str = "ready.json";
const NAMES: &str = "names.json";
const FAILED: &str = "failed.json";
const MOVED: &str = "moved.json";
const ITEMS: &str = "items";
/// The largest record a transfer reads.
const RECORD_LIMIT: u64 = 4 << 20;
/// The largest record of names. With more names, the items keep those they
/// have on the disk.
const NAMES_LIMIT: u64 = 64 << 20;
/// The most sessions and folders a search by clipboard text looks at.
const SEARCH_LIMIT: usize = 4096;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct TicketRecord {
    format: u32,
    /// Random, in hex.
    id: String,
    /// SHA-256 of the clipboard text that names the items, in hex.
    key: String,
    cut: bool,
    /// The archive's file name, for messages.
    archive: String,
    /// Milliseconds since the Unix epoch: of two transfers named by the
    /// same text, the newer one is meant.
    created: u64,
}

#[derive(Deserialize, Serialize)]
struct ReadyRecord {
    format: u32,
    /// Paths below `items/`, with `/` between names.
    items: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct NamesRecord {
    format: u32,
    /// Paths below `items/`, each with the name of that item in the archive.
    names: Vec<(String, String)>,
}

#[derive(Deserialize, Serialize)]
struct FailedRecord {
    format: u32,
    reason: String,
}

#[derive(Deserialize, Serialize)]
struct MovedRecord {
    format: u32,
    #[cfg(target_os = "macos")]
    #[serde(default)]
    transfer: String,
    #[cfg(target_os = "macos")]
    #[serde(default)]
    observed: Option<String>,
    archive: String,
    paths: Vec<String>,
}

/// The key that finds a transfer from the clipboard text that names it.
/// Line endings do not count: the clipboard may change them.
pub fn clipboard_key(text: &str) -> String {
    hex(&Sha256::digest(text.replace("\r\n", "\n").as_bytes()))
}

/// Items cut or copied in this process, in a transfer folder of its
/// session. The folder is removed when the value drops.
#[derive(Debug)]
pub struct Outgoing {
    folder: PrivateFolder,
    record: TicketRecord,
    #[cfg(target_os = "macos")]
    published: std::sync::Mutex<Option<CutItems>>,
}

/// Keep the identities of clipboard files in the source process. A change
/// before Paste can otherwise turn the recipient's successful Save into
/// permission to delete a different set of bytes. Both passes run on workers.
#[cfg(target_os = "macos")]
#[derive(Clone, Debug)]
struct CutItems<T = InputStamp> {
    stamps: std::collections::BTreeMap<PathBuf, T>,
    bytes: u64,
}

#[cfg(target_os = "macos")]
impl<T> Default for CutItems<T> {
    fn default() -> Self {
        Self {
            stamps: Default::default(),
            bytes: 0,
        }
    }
}

#[cfg(target_os = "macos")]
impl CutItems {
    fn capture(folder: &Dir) -> Option<Self> {
        let items = folder.open_dir_nofollow(ITEMS).ok()?;
        let mut files = Self::default();
        let mut pending = vec![PathBuf::new()];
        // A very large inventory still permits a copy, never a partial move.
        while let Some(parent) = pending.pop() {
            let dir = if parent.as_os_str().is_empty() {
                items.try_clone().ok()?
            } else {
                items.open_dir_nofollow(&parent).ok()?
            };
            for entry in dir.entries().ok()? {
                let name = entry.ok()?.file_name();
                let path = parent.join(&name);
                let metadata = dir.symlink_metadata(&name).ok()?;
                if metadata.is_dir() {
                    pending.push(path.clone());
                }
                files.remember(path, InputStamp::from_stat(&metadata))?;
            }
        }
        Some(files)
    }

    // Hash only the paths Save actually committed. The source observed
    // these files before publication and the recipient while copying.
    // Reopening their names at Save could see restored originals instead.
    fn receipt(&self, saved: &[String]) -> Option<String> {
        let mut digest = Sha256::new();
        for item in saved {
            let stamp = self.stamps.get(&relative_path(item)?)?;
            let (volume, number) = stamp.review_identity();
            let (seconds, nanos) = stamp.review_change_time()?;
            if number == [0; 16] {
                return None;
            }
            digest.update((item.len() as u64).to_le_bytes());
            digest.update(item.as_bytes());
            digest.update(volume.to_le_bytes());
            digest.update(number);
            digest.update(stamp.size().to_le_bytes());
            digest.update(seconds.to_le_bytes());
            digest.update(nanos.to_le_bytes());
        }
        Some(hex(&digest.finalize()))
    }
}

#[cfg(target_os = "macos")]
impl<T> CutItems<T> {
    fn remember(&mut self, path: PathBuf, stamp: T) -> Option<()> {
        let size = path.as_os_str().len() + std::mem::size_of::<(PathBuf, T)>();
        self.bytes = self.bytes.checked_add(size as u64)?;
        if self.bytes > NAMES_LIMIT {
            return None;
        }
        self.stamps.insert(path, stamp);
        Some(())
    }
}

#[cfg(target_os = "macos")]
#[derive(Debug)]
struct Received {
    stamp: InputStamp,
    digest: Option<[u8; 32]>,
}

/// What the target of a cut saved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Moved {
    /// The target archive's file name.
    pub archive: String,
    /// Paths below `items/` that the target saved; a folder's ends in `/`.
    pub paths: BTreeSet<String>,
}

impl Outgoing {
    /// Create the transfer folder of items named on the clipboard by text
    /// whose [`clipboard_key`] is `key`.
    pub fn create(
        session: &Arc<Session>,
        key: String,
        cut: bool,
        archive: &str,
        sensitivity: Sensitivity,
    ) -> io::Result<Self> {
        let folder = session.private_folder(PURPOSE, sensitivity)?;
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let record = TicketRecord {
            format: RECORD_FORMAT,
            id: hex(&random),
            key,
            cut,
            archive: archive.to_owned(),
            created: super::now_ms(),
        };
        if cut {
            folder
                .dir()
                .open_with(LIVE, OpenOptions::new().write(true).create_new(true))?;
        }
        write_record(folder.dir(), TICKET, &record)?;
        Ok(Self {
            folder,
            record,
            #[cfg(target_os = "macos")]
            published: std::sync::Mutex::default(),
        })
    }

    /// The folder the items are extracted into. It does not exist until
    /// the extraction creates it.
    pub fn items_path(&self) -> PathBuf {
        self.folder.path().join(ITEMS)
    }

    pub fn path(&self) -> &Path {
        self.folder.path()
    }

    pub fn cut(&self) -> bool {
        self.record.cut
    }

    pub fn sensitivity(&self) -> Sensitivity {
        self.folder.sensitivity()
    }

    /// Whether `text` is the clipboard text of these items.
    pub fn named_by(&self, text: &str) -> bool {
        clipboard_key(text) == self.record.key
    }

    /// Record the extracted items, by path below [`Self::items_path`], and
    /// return the native paths of those that exist, in order. `changed` are
    /// the names that the extraction had to change.
    pub fn publish(&self, items: &[String], changed: &[ChangedName]) -> io::Result<Vec<PathBuf>> {
        let root = self.items_path();
        let leaf = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
        // An archive holds one item with a name, so a number stays.
        let names: Vec<(String, String)> = changed
            .iter()
            .filter(|name| !matches!(name.problem, NameProblem::Taken | NameProblem::SameFolder))
            .map(|name| (name.written.clone(), leaf(&name.path)))
            .collect();
        if !names.is_empty() {
            let record = NamesRecord {
                format: RECORD_FORMAT,
                names,
            };
            write_record(self.folder.dir(), NAMES, &record)?;
        }
        let mut found = Vec::new();
        let mut listed = Vec::new();
        for item in items {
            let Some(relative) = relative_path(item) else {
                continue;
            };
            let path = root.join(relative);
            if fs::symlink_metadata(&path).is_ok() {
                found.push(path);
                listed.push(item.clone());
            }
        }
        #[cfg(target_os = "macos")]
        if self.cut() {
            let captured = CutItems::capture(self.folder.dir());
            if let Ok(mut published) = self.published.lock()
                && self.folder.dir().symlink_metadata(LIVE).is_ok()
            {
                *published = captured;
            }
        }
        write_record(
            self.folder.dir(),
            READY,
            &ReadyRecord {
                format: RECORD_FORMAT,
                items: listed,
            },
        )?;
        Ok(found)
    }

    /// Tell windows that wait for the items why they cannot have them.
    pub fn fail(&self, reason: &str) -> io::Result<()> {
        write_record(
            self.folder.dir(),
            FAILED,
            &FailedRecord {
                format: RECORD_FORMAT,
                reason: reason.to_owned(),
            },
        )
    }

    /// Whether another window asked for the files.
    pub fn wanted(&self) -> bool {
        self.folder.dir().symlink_metadata(WANTED).is_ok()
    }

    /// What the target of this cut saved, once it has.
    pub fn moved(&self) -> io::Result<Option<Moved>> {
        let bytes = match read_record(self.folder.dir(), MOVED) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let record: MovedRecord = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        if record.format != RECORD_FORMAT {
            return Ok(None);
        }
        let paths = record.paths;
        #[cfg(target_os = "macos")]
        let paths = {
            if record.transfer != self.record.id
                || self.folder.dir().symlink_metadata(LIVE).is_err()
            {
                return Ok(None);
            }
            let expected = self
                .published
                .lock()
                .ok()
                .and_then(|items| items.as_ref()?.receipt(&paths));
            if expected.is_some() && expected == record.observed {
                paths
            } else {
                Vec::new()
            }
        };
        Ok(Some(Moved {
            archive: record.archive,
            paths: paths.into_iter().collect(),
        }))
    }

    /// The cut can no longer remove its items: a target that saves them
    /// later only copies them.
    pub fn withdraw(&self) {
        let _ = self.folder.dir().remove_file(LIVE);
        #[cfg(target_os = "macos")]
        if let Ok(mut published) = self.published.lock() {
            *published = None;
        }
    }

    /// The items are being extracted again: forget why they could not be
    /// before, such as a password that was missing then.
    pub fn retry(&self) {
        let _ = self.folder.dir().remove_file(FAILED);
    }
}

/// A transfer of another window, or of this one, found from a pasted path
/// or from the clipboard text.
#[derive(Clone, Debug)]
pub struct Ticket {
    /// Its transfer folder.
    origin: PathBuf,
    record: TicketRecord,
    /// Its session is this process's.
    own: bool,
    #[cfg(target_os = "macos")]
    observed: Option<Arc<CutItems>>,
}

/// How far the items of a [`Ticket`] are.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TicketState {
    /// Not extracted yet.
    Pending,
    /// Extracted: the native paths of the items.
    Ready(Vec<PathBuf>),
    /// They could not be extracted, for this reason.
    Failed(String),
    /// The folder is gone, or its process ended.
    Gone,
}

impl Ticket {
    /// One Save can commit multiple pastes from a single Cut. Use the
    /// observations of each paste that contributed files to this Save.
    #[cfg(target_os = "macos")]
    pub fn include_paste(&mut self, other: &Self, saved: &BTreeSet<String>) {
        let Some(mut observed) = self.observed.take() else {
            return;
        };
        let Some(additional) = &other.observed else {
            return;
        };
        if self.record.id != other.record.id {
            return;
        }
        let items = Arc::make_mut(&mut observed);
        for item in saved {
            let Some(path) = relative_path(item) else {
                return;
            };
            let Some(stamp) = additional.stamps.get(&path) else {
                return;
            };
            if let Some(previous) = items.stamps.get(&path) {
                if !stamp.untouched_since(*previous) {
                    return;
                }
            } else if items.remember(path, *stamp).is_none() {
                return;
            }
        }
        self.observed = Some(observed);
    }

    /// The transfer named on the clipboard by text with this
    /// [`clipboard_key`], in a running session of this user.
    pub fn find_by_key(session: &Arc<Session>, key: &str) -> Option<Self> {
        let root = session.root_dir();
        let mut seen = 0_usize;
        let mut newest: Option<Self> = None;
        for entry in root.entries().ok()? {
            seen += 1;
            if seen > SEARCH_LIMIT {
                return newest;
            }
            let Ok(entry) = entry else { continue };
            let name = entry.file_name();
            let Some(name) = name
                .to_str()
                .filter(|name| name.starts_with(SESSION_PREFIX))
            else {
                continue;
            };
            let Ok(session_dir) = root.open_dir_nofollow(name) else {
                continue;
            };
            if !private::owned(&session_dir).unwrap_or(false) {
                continue;
            }
            let own = name == session.name();
            let Ok(folders) = session_dir.entries() else {
                continue;
            };
            for folder in folders {
                seen += 1;
                if seen > SEARCH_LIMIT {
                    return newest;
                }
                let Ok(folder) = folder else { continue };
                let folder_name = folder.file_name();
                let Some(folder_name) = folder_name
                    .to_str()
                    .filter(|folder_name| folder_name.starts_with(FOLDER_PREFIX))
                else {
                    continue;
                };
                let Ok(dir) = session_dir.open_dir_nofollow(folder_name) else {
                    continue;
                };
                let Some(record) = read_ticket(&dir) else {
                    continue;
                };
                if record.key == key
                    && newest
                        .as_ref()
                        .is_none_or(|newest| newest.record.created <= record.created)
                    && (own || session_running(&session_dir))
                {
                    newest = Some(Self {
                        origin: session.root().join(name).join(folder_name),
                        record,
                        own,
                        #[cfg(target_os = "macos")]
                        observed: None,
                    });
                }
            }
        }
        newest
    }

    /// The transfer that `path`, a file or folder ArcForge extracted for
    /// one, belongs to, and the path below its `items/`.
    pub fn of_path(session: &Arc<Session>, path: &Path) -> Option<(Self, String)> {
        let relative = below_root(session.root(), path)?;
        let mut components = relative.components();
        let Some(Component::Normal(session_name)) = components.next() else {
            return None;
        };
        let Some(Component::Normal(folder_name)) = components.next() else {
            return None;
        };
        let Some(Component::Normal(items)) = components.next() else {
            return None;
        };
        let session_name = session_name.to_str()?;
        let folder_name = folder_name.to_str()?;
        if !session_name.starts_with(SESSION_PREFIX)
            || !folder_name.starts_with(FOLDER_PREFIX)
            || items != ITEMS
        {
            return None;
        }
        let item = slash_path(components.as_path())?;
        if item.is_empty() {
            return None;
        }
        let session_dir = session.root_dir().open_dir_nofollow(session_name).ok()?;
        if !private::owned(&session_dir).unwrap_or(false) {
            return None;
        }
        let dir = session_dir.open_dir_nofollow(folder_name).ok()?;
        let record = read_ticket(&dir)?;
        Some((
            Self {
                origin: session.root().join(session_name).join(folder_name),
                record,
                own: session_name == session.name(),
                #[cfg(target_os = "macos")]
                observed: None,
            },
            item,
        ))
    }

    pub fn cut(&self) -> bool {
        self.record.cut
    }

    /// The source archive's file name.
    pub fn archive(&self) -> &str {
        &self.record.archive
    }

    /// Its transfer folder, which tells two tickets of one transfer apart
    /// from others.
    pub fn folder(&self) -> &Path {
        &self.origin
    }

    /// Its session is this process's.
    pub fn own(&self) -> bool {
        self.own
    }

    fn open(&self) -> Option<Dir> {
        Dir::open_ambient_dir(&self.origin, ambient_authority())
            .ok()
            .filter(|dir| read_ticket(dir).is_some_and(|record| record.id == self.record.id))
    }

    fn running(&self) -> bool {
        self.own
            || self
                .origin
                .parent()
                .and_then(|session| Dir::open_ambient_dir(session, ambient_authority()).ok())
                .is_some_and(|session| session_running(&session))
    }

    /// Whether the source still removes the items once the target saved
    /// them.
    pub fn live(&self) -> bool {
        self.record.cut
            && self.running()
            && self
                .open()
                .is_some_and(|dir| dir.symlink_metadata(LIVE).is_ok())
    }

    /// The names in the archive of the items that have others on the disk,
    /// by path below `items/`.
    fn names(&self) -> Vec<(String, String)> {
        self.open()
            .and_then(|dir| read_record_within(&dir, NAMES, NAMES_LIMIT).ok())
            .and_then(|bytes| serde_json::from_slice::<NamesRecord>(&bytes).ok())
            .filter(|record| record.format == RECORD_FORMAT)
            .map(|record| record.names)
            .unwrap_or_default()
    }

    /// Ask the source window to extract the items.
    pub fn request(&self) -> io::Result<()> {
        let dir = self
            .open()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        match dir.open_with(WANTED, OpenOptions::new().write(true).create_new(true)) {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn state(&self) -> TicketState {
        let Some(dir) = self.open() else {
            return TicketState::Gone;
        };
        if let Ok(bytes) = read_record(&dir, READY)
            && let Ok(record) = serde_json::from_slice::<ReadyRecord>(&bytes)
            && record.format == RECORD_FORMAT
        {
            let root = self.origin.join(ITEMS);
            return TicketState::Ready(
                record
                    .items
                    .iter()
                    .filter_map(|item| relative_path(item))
                    .map(|relative| root.join(relative))
                    .collect(),
            );
        }
        if let Ok(bytes) = read_record(&dir, FAILED)
            && let Ok(record) = serde_json::from_slice::<FailedRecord>(&bytes)
        {
            return TicketState::Failed(record.reason);
        }
        if self.running() {
            TicketState::Pending
        } else {
            TicketState::Gone
        }
    }

    /// Wait until the items are extracted, asking the source for them.
    pub fn wait_ready(&self, cancel: &CancellationToken) -> Result<Vec<PathBuf>, ArchiveError> {
        let mut asked = false;
        loop {
            match self.state() {
                TicketState::Ready(paths) => return Ok(paths),
                TicketState::Failed(reason) => return Err(ArchiveError::Io(reason)),
                TicketState::Gone => {
                    return Err(ArchiveError::Io(format!(
                        "“{}” is no longer open in ArcForge",
                        self.record.archive
                    )));
                }
                TicketState::Pending => {}
            }
            if !asked {
                self.request()?;
                asked = true;
            }
            if cancel.is_cancelled() {
                return Err(ArchiveError::Cancelled);
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// Tell the source of a cut that `archive` saved `paths`, below its
    /// `items/`. Returns whether the source still takes them.
    pub fn report_moved(&self, archive: &str, paths: &BTreeSet<String>) -> io::Result<bool> {
        if !self.live() {
            return Ok(false);
        }
        let dir = self
            .open()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let paths: Vec<_> = paths.iter().cloned().collect();
        write_record(
            &dir,
            MOVED,
            &MovedRecord {
                format: RECORD_FORMAT,
                #[cfg(target_os = "macos")]
                transfer: self.record.id.clone(),
                #[cfg(target_os = "macos")]
                observed: self
                    .observed
                    .as_ref()
                    .and_then(|items| items.receipt(&paths)),
                archive: archive.to_owned(),
                paths,
            },
        )?;
        Ok(true)
    }
}

/// Items copied into a transfer folder of this session.
#[derive(Debug)]
pub struct Imported {
    /// Keep it while staged inputs read from it.
    pub folder: Arc<PrivateFolder>,
    /// The inputs to plan, in the order given: the copies of the transfer
    /// items and every other source as it was.
    pub sources: Vec<PathBuf>,
    /// The names that some of the copies have in the archive they come from.
    pub names: InputNames,
    pub tickets: Vec<ImportedTicket>,
    #[cfg(target_os = "macos")]
    copies: CutItems<Received>,
}

#[cfg(target_os = "macos")]
impl Imported {
    /// Bind Add's observation to the files just written. Save then checks
    /// these same private inputs against the review before reading them.
    pub fn bind_plan(&self, plan: &mut crate::archive::InputPlan) -> Result<(), ArchiveError> {
        self.check_copies(plan.items.iter_mut().filter_map(|item| item.pasted_input()))
    }

    fn check_copies<'a>(
        &self,
        inputs: impl IntoIterator<Item = &'a mut StagedInput>,
    ) -> Result<(), ArchiveError> {
        for input in inputs {
            if input.directory || !input.source.starts_with(self.folder.path()) {
                continue;
            }
            if let Some(copy) = self.copies.stamps.get(&input.source) {
                if input.stamp.untouched_since(copy.stamp) {
                    input.pasted_sha256 = copy.digest.map(Box::new);
                    continue;
                }
            } else if !self.tickets.iter().any(|transfer| {
                transfer.ticket.observed.is_some() && input.source.starts_with(&transfer.root)
            }) {
                continue;
            }
            return Err(ArchiveError::InputUnavailable {
                path: input.source.to_string_lossy().into_owned(),
                reason: "changed during Paste. Copy the original again".into(),
            });
        }
        Ok(())
    }
}

/// One transfer whose items were imported.
#[derive(Debug)]
pub struct ImportedTicket {
    pub ticket: Ticket,
    /// The folder its items were imported into, which mirrors its
    /// `items/`.
    root: PathBuf,
    /// A cut whose source still removes the items once they are saved.
    pub moving: bool,
}

impl ImportedTicket {
    /// Of `saved`, the sources a save wrote, the paths below the source's
    /// `items/` of those imported for this transfer. A folder's ends in
    /// `/`.
    pub fn saved<'a>(&self, saved: impl IntoIterator<Item = (&'a Path, bool)>) -> BTreeSet<String> {
        saved
            .into_iter()
            .filter_map(|(source, directory)| {
                let mut path = slash_path(source.strip_prefix(&self.root).ok()?)?;
                if path.is_empty() {
                    return None;
                }
                if directory {
                    path.push('/');
                }
                Some(path)
            })
            .collect()
    }
}

/// Copy items from ArcForge transfers into a new folder owned by `session`.
/// Returns `None` when none of the sources belong to a transfer.
pub fn import(
    session: &Arc<Session>,
    sources: &[PathBuf],
    cancel: &CancellationToken,
) -> Result<Option<Imported>, ArchiveError> {
    let found: Vec<Option<(Ticket, String)>> = sources
        .iter()
        .map(|source| Ticket::of_path(session, source))
        .collect();
    if found.iter().all(Option::is_none) {
        return Ok(None);
    }
    let sensitive = found.iter().flatten().any(|(ticket, _)| {
        ticket
            .open()
            .and_then(|dir| read_record(&dir, FOLDER_RECORD).ok())
            .and_then(|bytes| serde_json::from_slice::<FolderRecord>(&bytes).ok())
            .is_none_or(|record| record.sensitive)
    });
    let folder = session.private_folder(
        PURPOSE,
        if sensitive {
            Sensitivity::Sensitive
        } else {
            Sensitivity::Ordinary
        },
    )?;
    let mut tickets: Vec<ImportedTicket> = Vec::new();
    #[cfg(target_os = "macos")]
    let mut copies = CutItems::default();
    let mut names = InputNames::new();
    let mut imported = Vec::with_capacity(sources.len());
    for (source, found) in sources.iter().zip(found) {
        let Some((ticket, item)) = found else {
            imported.push(source.clone());
            continue;
        };
        let index = match tickets
            .iter()
            .position(|known| known.ticket.record.id == ticket.record.id)
        {
            Some(index) => index,
            None => {
                let root = folder.path().join(tickets.len().to_string());
                fs::create_dir(&root)?;
                let moving = ticket.live();
                for (written, name) in ticket.names() {
                    if let Some(relative) = relative_path(&written) {
                        names.insert(root.join(relative), name);
                    }
                }
                #[cfg(target_os = "macos")]
                let ticket = Ticket {
                    observed: moving.then(Arc::default),
                    ..ticket
                };
                tickets.push(ImportedTicket {
                    ticket,
                    root,
                    moving,
                });
                tickets.len() - 1
            }
        };
        let relative = relative_path(&item).ok_or_else(|| {
            ArchiveError::InvalidArchive("a pasted item has an unsafe path".into())
        })?;
        let target = tickets[index].root.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        copy_tree(
            source,
            &target,
            cancel,
            #[cfg(target_os = "macos")]
            &mut tickets[index],
            #[cfg(target_os = "macos")]
            &mut copies,
        )?;
        imported.push(target);
    }
    Ok(Some(Imported {
        folder: Arc::new(folder),
        sources: imported,
        names,
        tickets,
        #[cfg(target_os = "macos")]
        copies,
    }))
}

/// Copy `source` to `target`, which does not exist, without following
/// links: a link is created again as a link.
fn copy_tree(
    source: &Path,
    target: &Path,
    cancel: &CancellationToken,
    #[cfg(target_os = "macos")] transfer: &mut ImportedTicket,
    #[cfg(target_os = "macos")] copies: &mut CutItems<Received>,
) -> Result<(), ArchiveError> {
    let mut pending = vec![(source.to_path_buf(), target.to_path_buf())];
    while let Some((from, to)) = pending.pop() {
        cancel.check()?;
        let (metadata, stamp) = InputStamp::read_path(&from)?;
        #[cfg(target_os = "macos")]
        if let Some(items) = transfer.ticket.observed.as_mut()
            && to
                .strip_prefix(&transfer.root)
                .ok()
                .and_then(|path| Arc::make_mut(items).remember(path.to_owned(), stamp))
                .is_none()
        {
            transfer.ticket.observed = None;
        }
        let kind = metadata.file_type();
        if kind.is_symlink() {
            copy_link(&from, &to)?;
            #[cfg(target_os = "macos")]
            if transfer.ticket.observed.is_some()
                && copies
                    .remember(
                        to.clone(),
                        Received {
                            stamp: InputStamp::read_path(&to)?.1,
                            digest: None,
                        },
                    )
                    .is_none()
            {
                transfer.ticket.observed = None;
            }
        } else if kind.is_dir() {
            fs::create_dir(&to)?;
            for entry in fs::read_dir(&from)? {
                cancel.check()?;
                let entry = entry?;
                pending.push((entry.path(), to.join(entry.file_name())));
            }
        } else if kind.is_file() {
            let input = StagedInput::new(from, &metadata, &jiff::tz::TimeZone::UTC, stamp);
            let file = fs::File::create_new(&to)?;
            check_needed(volume_space(&file), input.size)?;
            let mut output = SpaceChecked::new(file);
            // Hash the source bytes as they pass through Paste. A writer
            // could change the beginning of the private file before its
            // first observed stamp. Save checks the actual stream again.
            #[cfg(target_os = "macos")]
            let mut digest = transfer.ticket.observed.as_ref().map(|_| Sha256::new());
            copy_contents(&input, cancel, |chunk| {
                #[cfg(target_os = "macos")]
                if let Some(digest) = digest.as_mut() {
                    digest.update(chunk);
                }
                output.write_all(chunk)
            })?;
            let file = output.finish()?;
            file.set_modified(metadata.modified()?.into_std())?;
            file.set_permissions(metadata.permissions().into_std(&file)?)?;
            #[cfg(target_os = "macos")]
            if let Some(digest) = digest {
                let metadata = cap_std::fs::Metadata::from_just_metadata(file.metadata()?);
                let copied = InputStamp::from_file(&file, &metadata)?;
                if copies
                    .remember(
                        to,
                        Received {
                            stamp: copied,
                            digest: Some(digest.finalize().into()),
                        },
                    )
                    .is_none()
                {
                    transfer.ticket.observed = None;
                }
            }
        } else {
            return Err(ArchiveError::InputUnavailable {
                path: from.to_string_lossy().into_owned(),
                reason: "cannot be pasted into an archive".into(),
            });
        }
    }
    cancel.check()
}

/// Give the paste independent bytes. A hard link shares the change time:
/// a second paste or closing the source could interrupt an unrelated Save.
/// Check the open file as Save does, then check that the clipboard path
/// still names that file before accepting an item from a Cut.
fn copy_contents(
    input: &StagedInput,
    cancel: &CancellationToken,
    sink: impl FnMut(&[u8]) -> io::Result<()>,
) -> Result<(), ArchiveError> {
    crate::archive::provider::copy_verified(input, cancel, sink)?;
    let (_, current) = InputStamp::read_path(&input.source)?;
    if !current.untouched_since(input.stamp) {
        return Err(ArchiveError::InputUnavailable {
            path: input.source.to_string_lossy().into_owned(),
            reason: "changed during Paste".into(),
        });
    }
    Ok(())
}

#[cfg(unix)]
fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(from)?, to)
}

#[cfg(windows)]
fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
    let target = fs::read_link(from)?;
    if fs::metadata(from).is_ok_and(|metadata| metadata.is_dir()) {
        std::os::windows::fs::symlink_dir(target, to)
    } else {
        std::os::windows::fs::symlink_file(target, to)
    }
}

/// Whether the session whose folder is `dir` still runs: its process holds
/// its lock.
fn session_running(dir: &Dir) -> bool {
    let Ok(lock) = dir
        .open_with(LOCK_FILE, OpenOptions::new().read(true))
        .map(cap_std::fs::File::into_std)
    else {
        return false;
    };
    // A lock this process can take belongs to a session whose process
    // ended; dropping the file releases it again.
    lock.try_lock().is_err()
}

fn read_ticket(dir: &Dir) -> Option<TicketRecord> {
    let bytes = read_record(dir, TICKET).ok()?;
    serde_json::from_slice::<TicketRecord>(&bytes)
        .ok()
        .filter(|record| record.format == RECORD_FORMAT)
}

fn read_record(dir: &Dir, name: &str) -> io::Result<Vec<u8>> {
    read_record_within(dir, name, RECORD_LIMIT)
}

fn read_record_within(dir: &Dir, name: &str, limit: u64) -> io::Result<Vec<u8>> {
    let metadata = dir.symlink_metadata(name)?;
    if !metadata.is_file() || private::is_link(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the record is not a file",
        ));
    }
    let mut bytes = Vec::new();
    dir.open(name)?
        .into_std()
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the record is too large",
        ));
    }
    Ok(bytes)
}

fn write_record(dir: &Dir, name: &str, record: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(record).map_err(io::Error::other)?;
    write_atomic(dir, name, &bytes)
}

/// `path` below the recovery `root`, under the root's resolved path or the
/// system temporary folder's own spelling of it.
fn below_root<'a>(root: &Path, path: &'a Path) -> Option<&'a Path> {
    super::session::root_spellings(root).find_map(|root| path.strip_prefix(root).ok())
}

/// `path`, relative, with `/` between its names. `None` for a name that
/// is not Unicode or a component that is not a name.
fn slash_path(path: &Path) -> Option<String> {
    let mut names = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => names.push(name.to_str()?),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(names.join("/"))
}

/// A recorded path below `items/` as a native relative path, refusing
/// anything that would leave the folder.
fn relative_path(item: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for name in item.split('/').filter(|name| !name.is_empty()) {
        if name == "."
            || name == ".."
            || name.contains('\0')
            || (cfg!(windows) && name.contains(['\\', ':']))
        {
            return None;
        }
        path.push(name);
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod tests;
