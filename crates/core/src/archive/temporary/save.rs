//! Saves in progress, and what a save that was interrupted left (#39).
//!
//! A save writes the new archive into a private stage folder beside the
//! archive, `.arcforge-save-<32 hex digits>`, reads it back, and only then
//! gives it the archive's name (`provider::rewrite`). The stage has to be on
//! the archive's volume, so it cannot be in the recovery root. In the App
//! Sandbox, which grants the archive and not its folder, the stage is in the
//! folder macOS gives for replacing that file (`folder`). The save records
//! it in its session folder instead, as `save-<n>.json`:
//!
//! - `writing` once the stage exists: the archive's path and the stage's
//!   name, its folder when that is not the archive's, and its identity;
//! - `verified` once the stage has been read back and checked: the staged
//!   files, the names they are published under and their identities;
//! - `retained` when the stage could not be published and stays for
//!   recovery;
//! - `discarding` when a checked stage is being removed: the save failed,
//!   was canceled, or finished and is removing the stage's own names.
//!
//! The record goes once the stage is gone. A session that ended with a
//! record left is found by the next startup scan, which looks at the stage:
//!
//! - no stage, or not the folder the save made, or a staged file that is
//!   not the one the save checked: the record is forgotten, and nothing
//!   beside the archive is touched;
//! - a `writing` stage was never checked, so nothing was published from it
//!   and its archive was never touched: its files are partial output;
//! - every staged file has its published name, by identity: the save
//!   finished, and only the stage's own names of those files are removed,
//!   while the published names keep the data;
//! - a `discarding` stage with a staged file in neither place: the save
//!   failed and was removing its stage, and its archive was never touched.
//!   In a checked stage a file in neither place was published and then
//!   moved away, as a volume published by rename on a volume without hard
//!   links can be: the rest are the only copies and are offered;
//! - otherwise the stage holds a checked archive that is not in place. It
//!   is offered: Recover moves it to a folder the user chooses, Discard
//!   deletes it. ArcForge never finishes such a publication itself; the
//!   archive the save would have replaced is the one on disk.
//!
//! Removal works through a handle to the stage folder, opened without
//! following a link and checked to be the folder the save made, and removes
//! only the files in it, never what is below a folder in it.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cap_fs_ext::{DirExt as _, FollowSymlinks, OpenOptionsFollowExt as _};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use serde::{Deserialize, Serialize};

use super::super::folder;
#[cfg(target_os = "macos")]
use super::super::inputs::InputStamp;
use super::copy::{Naming, candidate_name};
use super::scan::{ScanLimits, read_bounded};
use super::session::Session;
use super::{RECORD_FORMAT, now_ms, private};

const SAVE_PREFIX: &str = "save-";
const SAVE_SUFFIX: &str = ".json";
const STAGE_PREFIX: &str = ".arcforge-save-";

/// Whether `name` is a save record's name in a session folder.
pub(super) fn record_name(name: &str) -> bool {
    name.strip_prefix(SAVE_PREFIX)
        .and_then(|rest| rest.strip_suffix(SAVE_SUFFIX))
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `name` is the name of a save's stage folder.
fn stage_name(name: &str) -> bool {
    name.strip_prefix(STAGE_PREFIX).is_some_and(|id| {
        id.len() == 32
            && id
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Whether `name` is one plain file name.
fn plain(name: &Path) -> bool {
    let mut components = name.components();
    matches!(
        (components.next(), components.next()),
        (Some(std::path::Component::Normal(_)), None)
    )
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SaveState {
    /// The stage is being written; nothing was checked or published.
    Writing,
    /// The stage was read back and checked; publication may have begun.
    Verified,
    /// The stage could not be published and is kept for recovery.
    Retained,
    /// The stage is being removed: what is not published is not kept.
    Discarding,
}

/// A staged file, the name it is published under and its identity.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct StagedName {
    /// Its name in the stage, in the settings file's reversible form.
    pub staged: serde_json::Value,
    /// Its name in the archive's folder.
    pub published: serde_json::Value,
    /// The file's identity, which a rename into place keeps.
    pub identity: String,
}

/// `save-<n>.json`: a save in progress. It names the archive the user chose
/// and the stage beside it, never an entry, and holds no password.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct SaveRecord {
    pub format: u32,
    /// The archive being written, in the settings file's reversible
    /// platform-tagged form.
    pub target: serde_json::Value,
    /// The stage folder's name in the archive's folder, or in
    /// `stage_folder`.
    pub stage: String,
    /// The folder that holds the stage, in the form of `target`, when that
    /// is not the archive's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_folder: Option<serde_json::Value>,
    /// The stage folder's identity when it was made.
    pub stage_identity: String,
    pub state: SaveState,
    #[serde(default)]
    pub files: Vec<StagedName>,
    /// Milliseconds since the Unix epoch.
    pub created: u64,
}

/// A save in progress, recorded in its session folder until its stage is
/// gone. Dropping it removes the record, unless the stage was kept for
/// recovery with [`Self::retain`].
pub struct SaveJournal {
    session: Arc<Session>,
    stage: PathBuf,
    name: String,
    record: SaveRecord,
    keep: bool,
}

impl fmt::Debug for SaveJournal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SaveJournal")
            .field("name", &self.name)
            .field("stage", &self.record.stage)
            .field("state", &self.record.state)
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Record a save whose stage folder `stage` (`.arcforge-save-` and 32
    /// lowercase hexadecimal digits) was just made beside `target`, the
    /// archive the save writes. Record the checked stage with
    /// [`SaveJournal::verified`].
    pub fn journal_save(self: &Arc<Self>, target: &Path, stage: &str) -> io::Result<SaveJournal> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "the archive has no folder");
        let stage = target.parent().ok_or_else(invalid)?.join(stage);
        let dir = open_stage(&stage)?;
        self.journal_save_in(target, &stage, &dir)
    }

    /// [`Self::journal_save`] for the stage folder `dir` at `stage`, which
    /// the save holds open.
    pub(in crate::archive) fn journal_save_in(
        self: &Arc<Self>,
        target: &Path,
        stage: &Path,
        dir: &Dir,
    ) -> io::Result<SaveJournal> {
        let name = stage.file_name().and_then(OsStr::to_str);
        let (Some(name), Some(folder), Some(_), Some(beside)) = (
            name.filter(|name| stage_name(name)),
            stage.parent(),
            target.file_name(),
            target.parent(),
        ) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a save's stage folder",
            ));
        };
        let journal = SaveJournal {
            session: Arc::clone(self),
            stage: stage.to_path_buf(),
            name: format!("{SAVE_PREFIX}{}{SAVE_SUFFIX}", self.next_number()),
            record: SaveRecord {
                format: RECORD_FORMAT,
                target: crate::settings::encode_native_path(target),
                stage: name.to_owned(),
                stage_folder: (folder != beside)
                    .then(|| crate::settings::encode_native_path(folder)),
                stage_identity: dir_identity(dir)?,
                state: SaveState::Writing,
                files: Vec::new(),
                created: now_ms(),
            },
            keep: false,
        };
        journal.write()?;
        Ok(journal)
    }
}

impl SaveJournal {
    fn write(&self) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(&self.record).map_err(io::Error::other)?;
        self.session.write_record(&self.name, &bytes)
    }

    /// The stage has been read back and checked. `files` are the staged
    /// files, by their names in the stage, each with the name it is
    /// published under in the archive's folder. Both are plain file names.
    pub fn verified(&mut self, files: &[(&Path, &Path)]) -> io::Result<()> {
        let dir = open_stage(&self.stage)?;
        if dir_identity(&dir)? != self.record.stage_identity {
            return Err(io::Error::other("the stage folder was replaced"));
        }
        self.verified_in(&dir, files)
    }

    /// [`Self::verified`] for the stage folder `dir` the save holds open.
    pub(in crate::archive) fn verified_in(
        &mut self,
        dir: &Dir,
        files: &[(&Path, &Path)],
    ) -> io::Result<()> {
        let mut named = Vec::with_capacity(files.len());
        for (staged, published) in files {
            if !plain(staged) || !plain(published) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a staged file's name is not a plain file name",
                ));
            }
            named.push(StagedName {
                staged: crate::settings::encode_native_path(staged),
                published: crate::settings::encode_native_path(published),
                identity: file_identity(&open_regular(dir, staged.as_os_str())?)?,
            });
        }
        if self.record.state != SaveState::Writing && self.record.files == named {
            return Ok(());
        }
        let previous = (
            self.record.state,
            std::mem::replace(&mut self.record.files, named),
        );
        if self.record.state == SaveState::Writing {
            self.record.state = SaveState::Verified;
        }
        let written = self.write();
        if written.is_err() {
            (self.record.state, self.record.files) = previous;
        }
        written
    }

    /// The stage could not be published: it stays beside the archive, and
    /// this record stays in the session folder, so the next start offers
    /// it even when this process ends normally.
    /// Record that a checked stage is being removed, before its files go:
    /// a later scan that finds one of them in neither place then knows the
    /// removal was under way, and not that a published file was moved.
    /// When the record cannot be written, the scan offers what is left.
    pub(in crate::archive) fn discarding(&mut self) -> io::Result<()> {
        if self.record.state != SaveState::Verified {
            return Ok(());
        }
        self.record.state = SaveState::Discarding;
        let written = self.write();
        if written.is_err() {
            self.record.state = SaveState::Verified;
        }
        written
    }

    pub fn retain(&mut self) -> io::Result<()> {
        self.keep = true;
        if self.record.state == SaveState::Retained {
            return Ok(());
        }
        let previous = std::mem::replace(&mut self.record.state, SaveState::Retained);
        let written = self.write();
        if written.is_err() {
            self.record.state = previous;
        }
        written
    }

    /// Leave the record as it is, as a process that ends now would.
    #[cfg(test)]
    pub(in crate::archive) fn abandon(&mut self) {
        self.keep = true;
    }
}

impl Drop for SaveJournal {
    fn drop(&mut self) {
        if !self.keep {
            let _ = self.session.remove_record(&self.name);
        }
    }
}

/// Open the stage folder at `stage` without following a link at its end.
fn open_stage(stage: &Path) -> io::Result<Dir> {
    let (Some(folder), Some(name)) = (stage.parent(), stage.file_name()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a save's stage folder",
        ));
    };
    Dir::open_ambient_dir(folder, ambient_authority())?.open_dir_nofollow(name)
}

/// A file's identity, as a record keeps it: its file number on macOS and
/// Linux, where the device number of a removable volume changes from one
/// mount to the next, and its volume and file ID on Windows. Every file
/// compared is in the archive's folder or the stage beside it, on one
/// volume.
pub(in crate::archive) fn file_identity(file: &File) -> io::Result<String> {
    #[cfg(unix)]
    {
        Ok(std_identity(&file.metadata()?))
    }
    #[cfg(windows)]
    {
        let (volume, number) = arcforge_platform_fs::input_file_identity(file)?.parts();
        Ok(format!("{volume:x}:{}", super::hex(&number)))
    }
}

/// A file's inode number, and its birth time where the file system keeps
/// one. The number alone names another file once this one is gone: ext4
/// gives a folder made again under the stage's name the number of the
/// stage just removed, and a scan would then empty that folder as its own.
/// The birth time tells them apart (statx on Linux, `st_birthtime` on
/// macOS and the BSDs).
#[cfg(unix)]
fn unix_identity((device, inode): (u64, u64), born: Option<std::time::SystemTime>) -> String {
    match born.and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()) {
        // The number is made up anew for the next one that looks.
        Some(born) if crate::archive::stamp::makes_up_identities(device) => {
            format!("born:{}.{:09}", born.as_secs(), born.subsec_nanos())
        }
        Some(born) => format!(
            "ino:{inode}:born:{}.{:09}",
            born.as_secs(),
            born.subsec_nanos()
        ),
        None => format!("ino:{inode}"),
    }
}

#[cfg(unix)]
fn std_identity(metadata: &std::fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt as _;
    unix_identity((metadata.dev(), metadata.ino()), metadata.created().ok())
}

/// A folder's identity, as [`file_identity`].
pub(crate) fn dir_identity(dir: &Dir) -> io::Result<String> {
    #[cfg(unix)]
    {
        Ok(std_identity(&dir.try_clone()?.into_std_file().metadata()?))
    }
    #[cfg(windows)]
    {
        file_identity(&dir.try_clone()?.into_std_file())
    }
}

/// A staged file as its record describes it.
#[derive(Clone, Debug)]
struct StagedFile {
    staged: OsString,
    published: OsString,
    identity: String,
}

/// A save's stage folder as its record describes it.
#[derive(Clone, Debug)]
struct StageRef {
    /// The archive's folder.
    folder: PathBuf,
    /// The folder that holds the stage when that is another one.
    home: Option<PathBuf>,
    name: String,
    identity: String,
    files: Vec<StagedFile>,
    #[cfg(target_os = "macos")]
    offer: Option<Box<SaveOffer>>,
}

#[cfg(target_os = "macos")]
mod offer;
#[cfg(target_os = "macos")]
pub(super) use offer::Placed;
#[cfg(target_os = "macos")]
use offer::SaveOffer;

/// A stage and the folders around it, open.
struct OpenStage {
    /// The archive's folder.
    parent: Dir,
    /// The folder that holds the stage when that is another one.
    home: Option<Dir>,
    dir: Dir,
}

impl StageRef {
    /// Open the archive's folder and the stage: `None` when either is gone,
    /// or when the stage is a link, belongs to another user or is not the
    /// folder the save made.
    fn open(&self) -> io::Result<Option<OpenStage>> {
        let found = |result: io::Result<Dir>| match result {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            result => result.map(Some),
        };
        let Some(parent) = found(folder::open(&self.folder))? else {
            return Ok(None);
        };
        let home = match &self.home {
            Some(home) => match found(Dir::open_ambient_dir(home, ambient_authority()))? {
                Some(home) => Some(home),
                None => return Ok(None),
            },
            None => None,
        };
        let holder = home.as_ref().unwrap_or(&parent);
        let metadata = match holder.symlink_metadata(&self.name) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        if private::is_link(&metadata) || !metadata.is_dir() {
            return Ok(None);
        }
        let dir = holder.open_dir_nofollow(&self.name)?;
        if !private::owned(&dir)? || dir_identity(&dir)? != self.identity {
            return Ok(None);
        }
        Ok(Some(OpenStage { parent, home, dir }))
    }

    /// The regular files and links in the stage, by name: `Err` when it
    /// holds more than `limit` entries.
    fn files_in(dir: &Dir, limit: usize) -> io::Result<Vec<OsString>> {
        let mut names = Vec::new();
        for (index, entry) in dir.entries()?.enumerate() {
            if index >= limit {
                return Err(io::Error::other("the stage folder holds too many entries"));
            }
            let name = entry?.file_name();
            let metadata = dir.symlink_metadata(&name)?;
            if metadata.is_file() || private::is_link(&metadata) {
                names.push(name);
            }
        }
        Ok(names)
    }

    /// Remove the stage: its files and links, never anything below a folder
    /// in it, then the folder itself. With `published`, every staged file
    /// left must still have its published name, which keeps its data; one
    /// that lost it is the only copy, and the stage is kept.
    fn remove(&self, published: bool, limit: usize) -> io::Result<()> {
        let Some(OpenStage { parent, home, dir }) = self.open()? else {
            #[cfg(target_os = "macos")]
            if self.offer.is_some() {
                return Err(offer::changed());
            }
            return Ok(());
        };
        let names = Self::files_in(&dir, limit.saturating_add(self.files.len()))?;
        #[cfg(target_os = "macos")]
        if let Some(offer) = &self.offer {
            offer.check(self, &parent, &dir, &names)?;
        }
        if published {
            for file in &self.files {
                match open_regular(&dir, &file.staged) {
                    Ok(held) => {
                        let identity = file_identity(&held)?;
                        if published_length(&parent, &file.published, &identity).is_none() {
                            return Err(io::Error::other(
                                "a file ArcForge saved is no longer under its name, so its stage is kept",
                            ));
                        }
                    }
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                    Err(_) => {}
                }
            }
        }
        #[cfg(target_os = "macos")]
        let recorded: std::collections::BTreeMap<_, _> = self
            .files
            .iter()
            .map(|part| (&part.staged, &part.identity))
            .collect();
        for name in names {
            #[cfg(target_os = "macos")]
            if !recorded.is_empty() {
                // A set can take time to remove. Check this name again
                // immediately before unlinking, including on later cleanup.
                let id = recorded.get(&name).ok_or_else(offer::changed)?;
                let held = holds(&dir, &name, id).ok_or_else(offer::changed)?;
                if let Some(offer) = &self.offer {
                    offer.check_staged(&name, &held)?;
                }
            }
            match dir.remove_file_or_symlink(&name) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        drop(dir);
        match home.as_ref().unwrap_or(&parent).remove_dir(&self.name) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        if let Some(home) = &self.home {
            // macOS made it for this save alone; it goes once it is empty.
            let _ = std::fs::remove_dir(home);
        }
        Ok(())
    }
}

/// Open the regular file `name` of `dir` without following a link.
fn open_regular(dir: &Dir, name: &OsStr) -> io::Result<File> {
    let metadata = dir.symlink_metadata(name)?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a regular file",
        ));
    }
    Ok(dir
        .open_with(
            name,
            OpenOptions::new().read(true).follow(FollowSymlinks::No),
        )?
        .into_std())
}

/// The file `name` in `folder`, open, when it is the file with `identity`.
fn holds(folder: &Dir, name: &OsStr, identity: &str) -> Option<File> {
    let file = open_regular(folder, name).ok()?;
    (file_identity(&file).ok()? == identity).then_some(file)
}

/// The identity and the length of the regular file `name` in the archive's
/// folder.
fn file_beside(folder: &Dir, name: &OsStr) -> Option<(String, u64)> {
    #[cfg(unix)]
    {
        // A name shows its file's identity without opening it, which the
        // App Sandbox refuses after a restart.
        use cap_std::fs::MetadataExt as _;
        let metadata = folder.symlink_metadata(name).ok()?;
        let born = metadata
            .created()
            .ok()
            .map(cap_std::time::SystemTime::into_std);
        metadata.is_file().then(|| {
            (
                unix_identity((metadata.dev(), metadata.ino()), born),
                metadata.len(),
            )
        })
    }
    #[cfg(not(unix))]
    {
        let file = open_regular(folder, name).ok()?;
        Some((file_identity(&file).ok()?, file.metadata().ok()?.len()))
    }
}

/// The length of the file `name` in the archive's folder when it is the file
/// with `identity`, which the save then put there.
fn published_length(folder: &Dir, name: &OsStr, identity: &str) -> Option<u64> {
    file_beside(folder, name)
        .filter(|(found, _)| found == identity)
        .map(|(_, length)| length)
}

/// A checked archive an interrupted save left beside the archive it was
/// writing, not in place. Recovering it gives it a new name; the archive on
/// disk is not changed.
#[derive(Clone, Debug)]
pub struct FoundSave {
    /// The archive the save was writing.
    pub target: PathBuf,
    /// A file other than the save's is at that path: the archive the save
    /// would have replaced, which it did not change.
    pub target_present: bool,
    /// The save could not publish it and reported that, rather than
    /// ending unexpectedly.
    pub retained: bool,
    /// The files it has: more than one for a volume set.
    pub files: usize,
    /// A file of it was published and is no longer there, as a volume the
    /// user moved; the others are recovered without it.
    pub incomplete: bool,
    /// The bytes they take.
    pub size: u64,
    stage: StageRef,
    pub(super) record: String,
}

impl FoundSave {
    /// How a message refers to this save.
    pub(super) fn describe(&self) -> String {
        format!(
            "the archive ArcForge was saving as “{}”",
            self.target
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
        )
    }

    /// Move the checked archive into `folder` under the archive's name, or
    /// with " (recovered)" added where that name is taken; a volume set
    /// goes into a new folder named after the archive, with " (recovered)"
    /// added. A volume already published stays where it is, and a copy of
    /// it joins the others. Nothing in `folder` is replaced. Returns where
    /// it now is, and whether the rest of the stage was removed.
    pub(super) fn recover_into(&self, folder: &Path, limit: usize) -> io::Result<(PathBuf, bool)> {
        let gone = || {
            io::Error::new(
                io::ErrorKind::NotFound,
                "it is no longer where ArcForge left it",
            )
        };
        let Some(OpenStage { parent, dir, .. }) = self.stage.open()? else {
            return Err(gone());
        };
        // Where each file is now: in the stage, or published.
        let mut sources = Vec::with_capacity(self.stage.files.len());
        for file in &self.stage.files {
            if holds(&dir, &file.staged, &file.identity).is_some() {
                sources.push((&dir, &file.staged, true, &file.published));
            } else if published_length(&parent, &file.published, &file.identity).is_some() {
                sources.push((&parent, &file.published, false, &file.published));
            } else if !self.incomplete {
                return Err(gone());
            }
        }
        let destination = Dir::open_ambient_dir(folder, ambient_authority())?;
        #[cfg(target_os = "macos")]
        let (moved, stage) = self.stage.recover_offer(
            &parent,
            &dir,
            limit,
            (&destination, folder),
            self.target.file_stem().unwrap_or(OsStr::new("archive")),
            &sources,
        )?;
        #[cfg(not(target_os = "macos"))]
        let stage = &self.stage;
        #[cfg(not(target_os = "macos"))]
        let moved = match sources.as_slice() {
            [] => return Err(gone()),
            [(source, name, owned, published)] => {
                place(source, name, *owned, (&destination, folder), published)?
            }
            files => {
                let stem = self.target.file_stem().unwrap_or(OsStr::new("archive"));
                let (set, path) = new_folder(&destination, folder, stem)?;
                for (source, name, owned, published) in files {
                    place(source, name, *owned, (&set, &path), published)?;
                }
                path
            }
        };
        drop(dir);
        Ok((moved, stage.remove(false, limit).is_ok()))
    }

    /// Delete the checked archive and its stage.
    pub(super) fn discard(&self, limit: usize) -> io::Result<()> {
        self.stage.remove(false, limit)
    }
}

/// A recorded save that left nothing to keep, and what of its stage is
/// left to remove.
#[derive(Debug)]
pub(super) struct Settled {
    pub record: String,
    stage: Option<StageRef>,
    /// The staged files are all published: each is removed only while its
    /// published name still names it.
    published: bool,
}

impl Settled {
    /// Remove what is left of the stage.
    pub(super) fn clean(&self, limit: usize) -> io::Result<()> {
        self.stage
            .as_ref()
            .map_or(Ok(()), |stage| stage.remove(self.published, limit))
    }
}

/// What the scan made of a save record.
#[derive(Debug)]
pub(super) enum Finding {
    Settled(Settled),
    Kept(FoundSave),
    /// The archive's folder cannot be opened now, as on a drive that is not
    /// connected: the record is kept, by this name, for a later scan.
    Absent(String),
}

/// Look at what the save recorded as `record` in the session folder `dir`
/// left. `Err` when it could not be examined, such as a folder that cannot
/// be read now: the session is then left as it is.
pub(super) fn examine(dir: &Dir, record: &str, limits: &ScanLimits) -> Result<Finding, ()> {
    let settled = |stage: Option<StageRef>, published: bool| {
        Ok(Finding::Settled(Settled {
            record: record.to_owned(),
            stage,
            published,
        }))
    };
    let bytes = read_bounded(dir, Path::new(record), limits.save_record_bytes).map_err(|_| ())?;
    let Ok(saved) = serde_json::from_slice::<SaveRecord>(&bytes) else {
        // Unreadable: nothing beside the archive is touched for it.
        return settled(None, false);
    };
    if saved.format != RECORD_FORMAT {
        // Another version's record: left for that version.
        return Err(());
    }
    let decode = |value: &serde_json::Value| {
        crate::settings::decode_native_path(value)
            .filter(|name| plain(name))
            .map(PathBuf::into_os_string)
    };
    let files: Option<Vec<StagedFile>> = saved
        .files
        .iter()
        .map(|file| {
            Some(StagedFile {
                staged: decode(&file.staged)?,
                published: decode(&file.published)?,
                identity: file.identity.clone(),
            })
        })
        .collect();
    let target = crate::settings::decode_native_path(&saved.target);
    let (Some(target), Some(files)) = (target, files) else {
        return settled(None, false);
    };
    let (Some(folder), Some(leaf)) = (target.parent(), target.file_name()) else {
        return settled(None, false);
    };
    if !stage_name(&saved.stage) {
        return settled(None, false);
    }
    // A folder that cannot be opened is not a stage that is gone: the drive
    // may be disconnected, and the checked archive may be the only copy of
    // the user's edits.
    if folder::open(folder).is_err() {
        return Ok(Finding::Absent(record.to_owned()));
    }
    let home = match &saved.stage_folder {
        Some(home) => match crate::settings::decode_native_path(home) {
            Some(home) => Some(home),
            None => return settled(None, false),
        },
        None => None,
    };
    let stage = StageRef {
        folder: folder.to_path_buf(),
        home,
        name: saved.stage.clone(),
        identity: saved.stage_identity.clone(),
        files,
        #[cfg(target_os = "macos")]
        offer: None,
    };
    let Some(OpenStage {
        parent,
        dir: stage_dir,
        ..
    }) = stage.open().map_err(|_| ())?
    else {
        return settled(None, false);
    };
    // A stage holds the files its record lists, however many parts a set
    // or a split has, and the scan's own allowance for anything else.
    let present = StageRef::files_in(&stage_dir, limits.entries.saturating_add(stage.files.len()))
        .map_err(|_| ())?;
    if present.is_empty() {
        // The files were renamed into place, moved or removed: only the
        // folder is left.
        return settled(Some(stage), true);
    }
    if saved.state == SaveState::Writing {
        // Never checked, so never published: partial output.
        return settled(Some(stage), false);
    }
    if stage.files.is_empty() {
        // A checked stage whose files are unknown: left alone.
        return settled(None, false);
    }
    let (mut unpublished, mut lost, mut count, mut size) = (0_usize, false, 0_usize, 0_u64);
    #[cfg(target_os = "macos")]
    let mut offer = SaveOffer::default();
    for file in &stage.files {
        let length = |held: &File| held.metadata().map_or(0, |metadata| metadata.len());
        match open_regular(&stage_dir, &file.staged) {
            Ok(held) => {
                if file_identity(&held).map_err(|_| ())? != file.identity {
                    // Not the file the save checked: left alone.
                    return settled(None, false);
                }
                if published_length(&parent, &file.published, &file.identity).is_none() {
                    unpublished += 1;
                }
                #[cfg(target_os = "macos")]
                offer
                    .staged
                    .insert(file.staged.clone(), offer::stamp(&held).map_err(|_| ())?);
                count += 1;
                size = size.saturating_add(length(&held));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match published_length(&parent, &file.published, &file.identity) {
                    // Renamed into place.
                    Some(length) => {
                        #[cfg(target_os = "macos")]
                        offer.published.insert(
                            file.published.clone(),
                            offer::stamp(
                                &holds(&parent, &file.published, &file.identity).ok_or(())?,
                            )
                            .map_err(|_| ())?,
                        );
                        count += 1;
                        size = size.saturating_add(length);
                    }
                    None => lost = true,
                }
            }
            Err(_) => return Err(()),
        }
    }
    if unpublished == 0 {
        return settled(Some(stage), true);
    }
    if lost && saved.state == SaveState::Discarding {
        // A file is in neither place: the stage of a save that failed and
        // was being removed, whose archive was not touched.
        return settled(Some(stage), false);
    }
    let target_present = file_beside(&parent, leaf).is_some_and(|(identity, length)| {
        length > 0 && !stage.files.iter().any(|staged| staged.identity == identity)
    });
    #[cfg(target_os = "macos")]
    let stage = StageRef {
        offer: Some(Box::new(offer)),
        ..stage
    };
    Ok(Finding::Kept(FoundSave {
        target,
        target_present,
        retained: saved.state == SaveState::Retained,
        files: count,
        incomplete: lost,
        size,
        stage,
        record: record.to_owned(),
    }))
}

/// Give the regular file `name` of `source` the name `wanted` in the
/// destination folder, or a free variant of it, never replacing a file
/// there. A hard link does it on the same volume; across volumes its bytes
/// go into a file created only if its name is free. With `owned`, the
/// source is the stage's, and its name there is removed once the file is
/// in place.
#[cfg(not(target_os = "macos"))]
fn place(
    source: &Dir,
    name: &OsStr,
    owned: bool,
    (destination, destination_path): (&Dir, &Path),
    wanted: &OsStr,
) -> io::Result<PathBuf> {
    for attempt in 0..100 {
        let candidate = candidate_name(wanted, attempt, Naming::Recovered);
        let placed = match source.hard_link(name, destination, &candidate) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => copy_new(source, name, destination, &candidate),
            Ok(()) => Ok(()),
        };
        match placed {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
            Ok(()) => {
                if owned {
                    let _ = source.remove_file(name);
                }
                return Ok(destination_path.join(candidate));
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "every free name for the archive is taken",
    ))
}

#[cfg(not(target_os = "macos"))]
fn copy_new(source: &Dir, name: &OsStr, destination: &Dir, candidate: &OsStr) -> io::Result<()> {
    let mut input = open_regular(source, name)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    let mut output = destination.open_with(candidate, &options)?.into_std();
    let copied = io::copy(&mut input, &mut output).and_then(|_| crate::durable::sync_all(&output));
    if let Err(error) = copied {
        drop(output);
        let _ = destination.remove_file(candidate);
        return Err(error);
    }
    Ok(())
}

/// Create `<stem> (recovered)` in `destination`, or a numbered variant
/// where that is taken, and open it.
fn new_folder(destination: &Dir, path: &Path, stem: &OsStr) -> io::Result<(Dir, PathBuf)> {
    for attempt in 1..100 {
        let mut name = stem.to_owned();
        name.push(if attempt == 1 {
            " (recovered)".to_owned()
        } else {
            format!(" (recovered {attempt})")
        });
        match destination.create_dir(&name) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
            Ok(()) => return Ok((destination.open_dir_nofollow(&name)?, path.join(name))),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "every free name for the folder is taken",
    ))
}

/// The session a save records itself in: this process's. Tests record a
/// save only in a session they choose with [`journal_into`].
pub(in crate::archive) fn journal_session() -> Option<Arc<Session>> {
    #[cfg(not(test))]
    {
        super::process_session().ok()
    }
    #[cfg(test)]
    {
        JOURNAL.with(|session| session.borrow().clone())
    }
}

/// A folder made again under a removed folder's name is another folder,
/// even where the file system gives it the same inode number (#39).
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[test]
fn a_folder_made_again_under_the_same_name_has_another_identity() {
    let root = std::env::temp_dir().join(format!("arcforge-identity-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let parent = Dir::open_ambient_dir(&root, ambient_authority()).unwrap();
    parent.create_dir("stage").unwrap();
    let first = dir_identity(&parent.open_dir("stage").unwrap()).unwrap();
    assert!(first.contains(":born:"), "{first}");
    parent.remove_dir("stage").unwrap();
    parent.create_dir("stage").unwrap();
    let again = dir_identity(&parent.open_dir("stage").unwrap()).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
    assert_ne!(first, again);
}

#[cfg(test)]
thread_local! {
    static JOURNAL: std::cell::RefCell<Option<Arc<Session>>> =
        const { std::cell::RefCell::new(None) };
}

/// Record the saves of this thread in `session` until the guard drops.
#[cfg(test)]
pub(in crate::archive) fn journal_into(session: &Arc<Session>) -> JournalGuard {
    JOURNAL.with(|slot| *slot.borrow_mut() = Some(Arc::clone(session)));
    JournalGuard
}

#[cfg(test)]
pub(in crate::archive) struct JournalGuard;

#[cfg(test)]
impl Drop for JournalGuard {
    fn drop(&mut self) {
        JOURNAL.with(|slot| *slot.borrow_mut() = None);
    }
}

/// Deterministic crash points in a save, for tests: at the armed step the
/// save stops with an error, and from then on nothing it made is cleaned
/// up, as when its process is killed there. The test then ends the session,
/// which releases its lock as the system would, and scans from a new one.
#[cfg(test)]
pub(in crate::archive) mod crash {
    use std::cell::Cell;

    use crate::archive::ArchiveError;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub(in crate::archive) enum Step {
        /// The stage is written and read back, not yet recorded as checked.
        Written,
        /// The stage is recorded as checked; nothing is published.
        Verified,
        /// An empty placeholder holds the archive's name; the stage file is
        /// not yet renamed over it.
        Placeholder,
        /// A staged file has its published name: linked, renamed, renamed
        /// over its placeholder or over the archive it replaces.
        Placed,
        /// The publication finished; the stage is not yet removed.
        Finished,
    }

    thread_local! {
        static AT: Cell<Option<Step>> = const { Cell::new(None) };
        static CRASHED: Cell<bool> = const { Cell::new(false) };
        static PAUSE: Cell<Option<Step>> = const { Cell::new(None) };
    }

    /// Stop at `step` on this thread, once, and say so on standard output
    /// with a line starting with `PAUSED`, for a parent process that kills
    /// this one there.
    pub(in crate::archive) fn pause_at(step: Step) {
        PAUSE.with(|pause| pause.set(Some(step)));
    }

    /// Crash at `step` on this thread, once.
    pub(in crate::archive) fn at(step: Step) -> Guard {
        AT.with(|at| at.set(Some(step)));
        CRASHED.with(|crashed| crashed.set(false));
        Guard
    }

    pub(in crate::archive) struct Guard;

    impl Guard {
        /// Whether the armed step was reached.
        pub(in crate::archive) fn crashed(&self) -> bool {
            crashed()
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            AT.with(|at| at.set(None));
            CRASHED.with(|crashed| crashed.set(false));
        }
    }

    /// Stop here when a test armed `step`.
    pub(in crate::archive) fn point(step: Step) -> Result<(), ArchiveError> {
        if PAUSE.with(Cell::get) == Some(step) {
            use std::io::Write as _;
            PAUSE.with(|pause| pause.set(None));
            println!("PAUSED {step:?}");
            let _ = std::io::stdout().flush();
            std::thread::sleep(std::time::Duration::from_secs(120));
        }
        if AT.with(Cell::get) == Some(step) {
            AT.with(|at| at.set(None));
            CRASHED.with(|crashed| crashed.set(true));
            return Err(ArchiveError::Io(format!("simulated crash at {step:?}")));
        }
        Ok(())
    }

    /// Whether this thread's save crashed: nothing is cleaned up.
    pub(in crate::archive) fn crashed() -> bool {
        CRASHED.with(Cell::get)
    }
}
