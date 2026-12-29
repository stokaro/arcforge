//! Plan files and folders on disk for adding to an archive, and stage the
//! plan as edits. Native Add, drops and the CLI all use this plan, so they
//! share one set of rules for names, existing items and update modes.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use cap_fs_ext::DirExt;
use cap_std::ambient_authority;
use cap_std::fs::{Dir, Metadata};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Serialize, Serializer};
use unicode_normalization::UnicodeNormalization;

use super::clock::local_zone;
use super::editing::{effective_name, prefixes, rewrites_encrypted};
use super::extraction::{
    LinkRefusal, LinkTarget, portable_collision_key, validate_archive_path, validate_local_path,
    validate_portable_path,
};
#[cfg(unix)]
use super::network_times;
use super::placement::{TIME_PRECISION, disk_is_newer, unix_seconds};
use super::stamp::{Created, Facts, Identities, WriteCount, identities};
use super::zip_metadata::EntryTime;
use super::zip_metadata::policy::CREATE_POLICY;
use super::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveSnapshot, CancellationToken, EntryId,
    EntryKind, ExtractionLimits, InputFilter, ItemLimits, LeftOut, MetadataOperation,
    MetadataPolicy, MissingValue, ModifiedTime, NameState, NewFolders, PasswordChange, StoredItems,
    StoredNames, StreamLimits, ZipInputMetadata, ZipInputPermissions, ZipReplacementMetadata,
};

pub(super) mod live;
pub(super) mod naming;
pub(super) mod record;
mod sorted;
pub(super) mod tape;
mod wide;

pub use live::ChangedInputs;
use live::Live;
use naming::{Naming, Twins, raw_name, readable, stored_text};

/// The largest file a classic ZIP entry holds.
pub const MAX_CLASSIC_FILE_BYTES: u64 = u32::MAX as u64 - 1;

/// The permissions a new archive gives a symbolic link.
pub(super) const LINK_MODE: u32 = 0o777;

/// A file, folder or symbolic link on disk that the next save writes into
/// the archive.
///
/// Staging does not copy the file. The save opens it again by its path,
/// without following a link, and stops before publishing anything if the
/// file is gone, is another file now, or has a different size or
/// modification time than when it was staged, before or after it is read.
/// A link is read again without following it, and must still be a link
/// with the same target.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedInput {
    /// The native path, with the platform's own bytes.
    pub source: PathBuf,
    pub directory: bool,
    /// For a symbolic link, its target as the archive stores it, with `/`
    /// between its components, on macOS in NFC. The link is not followed.
    pub link: Option<String>,
    /// The size when it was staged; 0 for a folder.
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Unix permission bits for the archive entry, at most `0o777`.
    pub mode: u32,
    permissions: ZipInputPermissions,
    zone: TimeZone,
    pub(super) stamp: InputStamp,
    // Editor snapshots are private working files. The staged edit and its
    // undo history keep the directory alive even after the watch ends.
    private_folder: Option<InputFolder>,
    recovery_save: Option<super::temporary::RecoverySaveMarker>,
    // Ordinary adds and replacements do not need a binding. Share it
    // among the staged change, worker snapshots, and undo history.
    saved_child_parent: Option<Arc<SavedChildParent>>,
    /// Bytes read from a cut item before the private copy was closed.
    #[cfg(target_os = "macos")]
    pub(super) pasted_sha256: Option<Box<[u8; 32]>>,
    /// An input of a new archive may change until it is read. The log is
    /// shared by all inputs of the archive.
    pub(super) live: Option<Live>,
    /// The path in a new archive as bytes, when it is not UTF-8. A ZIP and a
    /// TAR store it, and other formats the readable path of the plan.
    pub(super) raw_path: Option<Arc<[u8]>>,
    /// The path in the new archive of an earlier entry that this is another
    /// name of. Only a TAR has such links; other formats store the file.
    pub(super) hard_link: Option<String>,
    /// A link that was read from an archive, so there is none on the disk.
    pub(super) converted_link: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SavedChildParent {
    snapshot: String,
    revision: String,
    entry: EntryId,
    sha256: [u8; 32],
}

#[derive(Clone, Debug)]
struct InputFolder(Arc<super::temporary::PrivateFolder>);

impl PartialEq for InputFolder {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for InputFolder {}

#[cfg(windows)]
type InputIdentity = (u64, [u8; 16]);
#[cfg(not(windows))]
type InputIdentity = (u64, u64);

/// The object and ordinary metadata captured during review.
#[derive(Clone, Copy, Debug)]
pub(super) struct InputStamp {
    len: u64,
    modified: Option<SystemTime>,
    identity: InputIdentity,
    folder: bool,
    created: Option<Created>,
    pub(super) change_time: Option<(i64, i64)>,
    /// How often the file was written, for a stamp of an open file on a
    /// volume that counts writes.
    pub(super) written: Option<WriteCount>,
}

// Ordinary Add/Create/Save compares the reviewed ZIP input. The change
// time separately binds an explicit CLI receipt across invocations and
// checks for a mutation during a single stream.
impl PartialEq for InputStamp {
    fn eq(&self, other: &Self) -> bool {
        if self.identity == other.identity {
            self.len == other.len && self.modified == other.modified
        } else {
            self.facts().may_be_touched(&other.facts())
        }
    }
}

impl Eq for InputStamp {}

impl InputStamp {
    fn new(metadata: &Metadata, identity: InputIdentity, change_time: Option<(i64, i64)>) -> Self {
        Self {
            len: metadata.len(),
            modified: modified_time(metadata),
            identity,
            folder: metadata.is_dir(),
            created: Created::of(metadata),
            change_time,
            written: None,
        }
    }

    fn facts(&self) -> Facts {
        Facts::new(self.identity.0, self.folder, self.len, self.modified)
            .with_times(self.created, self.change_time)
    }

    /// Whether the open file has the data it had at `earlier`. A change of
    /// its attributes alone, which macOS makes on its own, is none where the
    /// volume counts writes; elsewhere the change time has to be the same.
    pub(super) fn unwritten_since(&self, earlier: &Self) -> bool {
        self == earlier
            && WriteCount::unwritten(earlier.written, self.written)
                .unwrap_or_else(|| self.untouched_since(*earlier))
    }

    #[cfg(not(windows))]
    pub(super) fn from_stat(metadata: &Metadata) -> Self {
        #[cfg(unix)]
        let (identity, change_time) = {
            use cap_std::fs::MetadataExt;
            (
                (metadata.dev(), super::stamp::inode(metadata.ino())),
                Some((metadata.ctime(), metadata.ctime_nsec())),
            )
        };
        #[cfg(not(unix))]
        let (identity, change_time) = ((0, 0), None);
        Self::new(metadata, identity, change_time)
    }

    pub(super) fn from_file(file: &File, metadata: &Metadata) -> io::Result<Self> {
        #[cfg(windows)]
        return Ok(Self::new(
            metadata,
            arcforge_platform_fs::input_file_identity(file)?.parts(),
            arcforge_platform_fs::file_change_time(file)
                .ok()
                .map(|time| (time, 0)),
        ));
        #[cfg(not(windows))]
        {
            let mut stamp = Self::from_stat(metadata);
            stamp.written = WriteCount::of(file);
            Ok(stamp)
        }
    }

    pub(super) fn read_path(path: &Path) -> io::Result<(Metadata, Self)> {
        #[cfg(windows)]
        {
            let file = arcforge_platform_fs::open_input_metadata(path)?;
            Self::read_file(&file)
        }
        #[cfg(not(windows))]
        {
            let metadata = DiskLocation::Ambient.settled_metadata(path)?;
            let stamp = Self::from_stat(&metadata);
            Ok((metadata, stamp))
        }
    }

    #[cfg(windows)]
    fn read_file(file: &File) -> io::Result<(Metadata, Self)> {
        let metadata = file.metadata().map(Metadata::from_just_metadata)?;
        let stamp = Self::from_file(file, &metadata)?;
        Ok((metadata, stamp))
    }

    /// Whether this is the same file or folder, or cannot be told from it:
    /// see [`Facts`].
    pub(super) fn same_file(self, other: Self) -> bool {
        self.identity == other.identity || self.facts().may_be(&other.facts())
    }

    /// The same for one that ArcForge itself renamed or filled since.
    pub(super) fn same_touched_file(self, other: Self) -> bool {
        self.identity == other.identity || self.facts().may_be_touched(&other.facts())
    }

    /// The same for a file that ArcForge itself changed since.
    pub(super) fn same_changed_file(self, other: Self) -> bool {
        self.identity == other.identity || self.facts().may_be_changed(&other.facts())
    }

    /// Whether both have the same identity, so that nothing had to be
    /// compared to find out that it is the same file.
    pub(super) fn has_identity_of(self, other: Self) -> bool {
        self.identity == other.identity
    }

    /// Whether the system says that nothing was done to the file since
    /// `other` was taken. It does not remember the change time of a file on
    /// FAT that it forgot; the modification time is compared there.
    pub(super) fn untouched_since(self, other: Self) -> bool {
        self == other
            && if self.identity == other.identity {
                self.change_time == other.change_time
            } else {
                self.same_file(other)
            }
    }

    pub(super) fn size(self) -> u64 {
        self.len
    }

    pub(super) fn review_identity(self) -> (u64, [u8; 16]) {
        #[cfg(windows)]
        return self.identity;
        #[cfg(not(windows))]
        {
            // Another process may get another number for the same file.
            let number = match identities(self.identity.0) {
                Identities::Last => self.identity.1,
                _ => 0,
            };
            (self.identity.0, u128::from(number).to_le_bytes())
        }
    }

    /// The change time, unless the system makes that up as well.
    pub(super) fn review_change_time(self) -> Option<(i64, i64)> {
        self.change_time
            .filter(|_| identities(self.identity.0) != Identities::MadeUp)
    }
}

fn modified_time(metadata: &Metadata) -> Option<SystemTime> {
    metadata
        .modified()
        .ok()
        .map(cap_std::time::SystemTime::into_std)
}

/// Check the preliminary path observation against the opened input. On
/// Windows the identity comes entirely from the opened handle.
fn matches_observation(expected: &Metadata, actual: &Metadata, stamp: InputStamp) -> bool {
    #[cfg(not(windows))]
    if InputStamp::from_stat(expected) != stamp {
        return false;
    }
    expected.file_type() == actual.file_type()
        && expected.len() == stamp.len
        && modified_time(expected) == stamp.modified
        && ZipInputPermissions::capture(expected) == ZipInputPermissions::capture(actual)
}

impl StagedInput {
    /// Bytes ArcForge keeps in a private working file for this input.
    /// Ordinary inputs only keep a reference to a file the user owns.
    pub fn private_payload_bytes(&self) -> u64 {
        self.private_folder.as_ref().map_or(0, |_| self.size)
    }

    pub(super) fn modified_time(&self) -> ModifiedTime {
        staged_time(self.modified)
    }

    pub(super) fn new(
        source: PathBuf,
        metadata: &Metadata,
        zone: &TimeZone,
        stamp: InputStamp,
    ) -> Self {
        let directory = metadata.is_dir();
        let permissions = ZipInputPermissions::capture(metadata);
        Self {
            source,
            directory,
            link: None,
            size: if directory { 0 } else { metadata.len() },
            modified: modified_time(metadata),
            mode: permissions.stored_mode(directory),
            permissions,
            zone: zone.clone(),
            stamp,
            private_folder: None,
            recovery_save: None,
            saved_child_parent: None,
            #[cfg(target_os = "macos")]
            pasted_sha256: None,
            live: None,
            raw_path: None,
            hard_link: None,
            converted_link: false,
        }
    }

    /// The input as a reader takes it that refuses any change.
    pub(super) fn unchanging(&self) -> Self {
        Self {
            live: None,
            ..self.clone()
        }
    }

    /// A symbolic link to `target`, with the link's own time. Its mode is
    /// 0777, as Linux reports for every link: the system ignores a link's
    /// permissions, so the archive does not depend on how one reports them.
    fn symbolic_link(
        source: PathBuf,
        metadata: &Metadata,
        zone: &TimeZone,
        stamp: InputStamp,
        target: String,
    ) -> Self {
        Self {
            link: Some(target),
            size: 0,
            mode: LINK_MODE,
            ..Self::new(source, metadata, zone, stamp)
        }
    }

    /// A symbolic link to `target` that was read from another archive.
    pub(super) fn converted_link(self, target: String) -> Self {
        Self {
            link: Some(target),
            size: 0,
            mode: LINK_MODE,
            directory: false,
            converted_link: true,
            ..self
        }
    }

    pub(super) fn with_private_folder(mut self, folder: super::temporary::PrivateFolder) -> Self {
        self.private_folder = Some(InputFolder(Arc::new(folder)));
        self
    }

    pub(super) fn with_recovery_save_marker(
        mut self,
        marker: super::temporary::RecoverySaveMarker,
    ) -> Self {
        self.recovery_save = Some(marker);
        self
    }

    pub(super) fn acknowledge_recovered_editor_saves<'a>(
        inputs: impl Iterator<Item = &'a Self>,
        saved: &super::ArchiveSnapshot,
    ) -> bool {
        super::temporary::RecoverySaveMarker::acknowledge_all(
            inputs.filter_map(|input| input.recovery_save.as_ref()),
            saved,
        )
    }

    #[cfg(test)]
    pub(super) fn new_for_test(source: PathBuf) -> Self {
        let (metadata, stamp) = InputStamp::read_path(&source).unwrap();
        Self::new(source, &metadata, &TimeZone::UTC, stamp)
    }

    pub(super) fn verify_permissions(&self, metadata: &Metadata) -> Result<(), ArchiveError> {
        if ZipInputPermissions::capture(metadata) == self.permissions {
            Ok(())
        } else {
            Err(ArchiveError::InputUnavailable {
                path: self.source.to_string_lossy().into_owned(),
                reason: "has different permissions from the review. Review the input again".into(),
            })
        }
    }

    /// Confirm a file observed by a cross-process rewrite receipt. Directory
    /// identity and permissions are checked by the writer, which can itself
    /// create the private stage inside a reviewed directory.
    pub(super) fn verify_explicit_rewrite(&self) -> Result<(), ArchiveError> {
        let (metadata, stamp) = InputStamp::read_path(&self.source).map_err(|_| {
            ArchiveError::RewriteReviewChanged {
                stage_warnings: Vec::new(),
            }
        })?;
        self.verify_permissions(&metadata)?;
        if !metadata.is_file() || !stamp.untouched_since(self.stamp) {
            return Err(ArchiveError::RewriteReviewChanged {
                stage_warnings: Vec::new(),
            });
        }
        Ok(())
    }

    pub(super) fn from_saved_child(
        source: PathBuf,
        parent: &super::ArchiveSnapshot,
        entry: EntryId,
        sha256: [u8; 32],
    ) -> Result<Self, ArchiveError> {
        let file = super::source::open_for_reading(&source, false)?;
        let metadata = file.metadata().map(Metadata::from_just_metadata)?;
        let stamp = InputStamp::from_file(&file, &metadata)?;
        if !metadata.is_file() || stamp.change_time.is_none() {
            return Err(ArchiveError::InputUnavailable {
                path: source.to_string_lossy().into_owned(),
                reason: "cannot track changes to the saved child".into(),
            });
        }
        let mut input = Self::new(source, &metadata, &TimeZone::UTC, stamp);
        input.saved_child_parent = Some(Arc::new(SavedChildParent {
            snapshot: parent.id.clone(),
            revision: parent.metadata_revision.clone(),
            entry,
            sha256,
        }));
        Ok(input)
    }

    pub(super) fn is_saved_child(&self) -> bool {
        self.saved_child_parent.is_some()
    }

    pub(super) fn expected_sha256(&self) -> Option<&[u8; 32]> {
        #[cfg(target_os = "macos")]
        if let Some(digest) = &self.pasted_sha256 {
            return Some(digest);
        }
        self.saved_child_parent.as_ref().map(|proof| &proof.sha256)
    }

    pub(super) fn matches_reviewed_file(&self, stamp: InputStamp) -> bool {
        // A private Mac snapshot (including a pasted file) must still be
        // the copy that was reviewed even if its mtime was restored.
        #[cfg(target_os = "macos")]
        if self.private_folder.is_some() {
            return stamp.unwritten_since(&self.stamp);
        }
        self.stamp == stamp && (!self.is_saved_child() || stamp.unwritten_since(&self.stamp))
    }

    pub(super) fn check_replacement_target(
        &self,
        parent: &super::ArchiveSnapshot,
        entry: EntryId,
    ) -> Result<(), ArchiveError> {
        if let Some(target) = &self.saved_child_parent
            && (target.snapshot != parent.id
                || target.revision != parent.metadata_revision
                || target.entry != entry)
        {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(())
    }

    pub(super) fn zip_time(&self) -> EntryTime {
        EntryTime::from_modified(self.modified, &self.zone)
    }

    /// Whether the times of Windows, which start in 1601, hold its time.
    pub(super) fn has_windows_time(&self) -> bool {
        let first = std::time::Duration::from_secs(11_644_473_600);
        let first = SystemTime::UNIX_EPOCH.checked_sub(first);
        self.modified
            .is_some_and(|time| first.is_none_or(|first| time >= first))
    }

    pub(super) fn zip_metadata(&self) -> ZipInputMetadata {
        ZipInputMetadata {
            modification_time: self.zip_time().preview(self.modified.is_some()),
            disk_mode: self.mode,
            permissions: self.permissions,
        }
    }
}

/// What the next save writes besides the retained entries as they are:
/// files and folders from disk, copies of entries, and every file's data
/// under another password.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StagedFiles {
    /// Content proofs for persistent entries staged by portable cleanup.
    pub cleanup_proofs: BTreeMap<EntryId, [u8; 32]>,
    /// New items from disk by archive path. A folder's path ends in `/`.
    pub added: BTreeMap<Arc<str>, StagedInput>,
    /// File entries whose content a disk file replaces. Each keeps its place
    /// in the archive, its name and its comment, and takes the disk file's
    /// time and permissions.
    pub replaced: BTreeMap<EntryId, StagedInput>,
    /// Copies of entries by new archive path; a directory record's path ends
    /// in `/`. A copy keeps the entry's compressed data and metadata.
    pub copied: BTreeMap<Arc<str>, EntryId>,
    /// A new password for every file, or none.
    pub password: Option<PasswordChange>,
}

impl StagedFiles {
    pub const fn new() -> Self {
        Self {
            cleanup_proofs: BTreeMap::new(),
            added: BTreeMap::new(),
            replaced: BTreeMap::new(),
            copied: BTreeMap::new(),
            password: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.replaced.is_empty()
            && self.copied.is_empty()
            && self.cleanup_proofs.is_empty()
            && self.password.is_none()
    }

    /// Whether a staged new item has `path`, as a file or, with a trailing
    /// slash, as a folder record.
    pub fn contains_path(&self, path: &str) -> bool {
        self.added.contains_key(path) || self.copied.contains_key(path)
    }

    /// The staged new items under the folder `prefix` (ending in `/`), and the
    /// folder's own records, moved to `to` (also ending in `/`).
    /// An item already at a new path is never replaced: the move is refused,
    /// and the caller discards the partly moved files.
    pub(crate) fn relocate(&mut self, prefix: &str, to: &str) -> Result<(), ArchiveError> {
        fn moved<V>(
            map: &mut BTreeMap<Arc<str>, V>,
            prefix: &str,
            to: &str,
        ) -> Result<(), ArchiveError> {
            let inside = map
                .keys()
                .filter(|path| path.starts_with(prefix))
                .cloned()
                .collect::<Vec<_>>();
            let mut values = Vec::with_capacity(inside.len());
            for path in inside {
                if let Some(value) = map.remove(&path) {
                    values.push((
                        Arc::<str>::from(format!("{to}{}", &path[prefix.len()..])),
                        value,
                    ));
                }
            }
            for (path, value) in values {
                if map.contains_key(&path) {
                    return Err(ArchiveError::Unsupported(format!(
                        "an item named {path} already exists in the archive"
                    )));
                }
                map.insert(path, value);
            }
            Ok(())
        }
        moved(&mut self.added, prefix, to)?;
        moved(&mut self.copied, prefix, to)
    }
}

/// No staged files, for edits that add nothing.
pub static NO_STAGED_FILES: StagedFiles = StagedFiles::new();

/// How a plan treats items that are already in the archive.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateMode {
    /// Add new items and replace files that exist.
    #[default]
    AddReplace,
    /// Add new items, and replace a file only when the disk copy is newer.
    UpdateNewer,
    /// Replace files whose disk copy is newer, and add nothing new.
    Freshen,
    /// Make one archive folder match one disk folder: add new items,
    /// replace changed files and delete what the disk folder does not have.
    Synchronize,
}

impl UpdateMode {
    pub const ALL: [Self; 4] = [
        Self::AddReplace,
        Self::UpdateNewer,
        Self::Freshen,
        Self::Synchronize,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::AddReplace => "add",
            Self::UpdateNewer => "update",
            Self::Freshen => "freshen",
            Self::Synchronize => "sync",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.name() == name)
    }
}

#[derive(Clone, Debug)]
pub struct InputLimits {
    /// Files and folders the scan may visit, including those it skips.
    pub max_items: usize,
    /// The maximum number of entries in the resulting archive.
    pub max_archive_entries: u64,
    /// The largest file to add or replace. A larger one is skipped.
    pub max_file_bytes: u64,
    /// Total size of the files to add or replace.
    pub max_total_bytes: u64,
}

impl Default for InputLimits {
    fn default() -> Self {
        Self::from(&StreamLimits::default())
    }
}

impl From<&StreamLimits> for InputLimits {
    fn from(save: &StreamLimits) -> Self {
        Self {
            max_items: usize::try_from(save.max_entries).unwrap_or(usize::MAX),
            max_archive_entries: save.max_entries,
            max_file_bytes: save.max_entry_bytes,
            max_total_bytes: save.max_total_bytes,
        }
    }
}

/// The names in an archive of files and folders that have other names on the
/// disk, because the disk cannot hold those, by their paths.
pub type InputNames = BTreeMap<PathBuf, String>;

pub struct InputRequest<'a> {
    /// Files and folders to add. Synchronize takes exactly one folder.
    pub sources: &'a [PathBuf],
    /// The archive folder to add into, without a trailing `/`; empty for the
    /// root. A folder that does not exist yet is created.
    pub destination: &'a str,
    pub mode: UpdateMode,
    /// Leaves out some of the files and folders, and keeps Synchronize from
    /// deleting what it would leave out.
    pub filter: Option<&'a InputFilter>,
}

/// An item already in the document: an entry of the opened archive, or a
/// file or folder staged earlier.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ArchiveItem {
    Entry(EntryId),
    Added(#[serde(serialize_with = "shared_str")] Arc<str>),
    Copied(#[serde(serialize_with = "shared_str")] Arc<str>),
    NewFolder(#[serde(serialize_with = "shared_str")] Arc<str>),
}

fn shared_str<S: serde::Serializer>(value: &Arc<str>, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(value)
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum InputAction {
    Add,
    /// The disk file replaces the content of this file.
    Replace {
        item: ArchiveItem,
    },
    /// The folder exists; the items inside it are planned one by one.
    Merge,
    /// The archive's copy stays.
    Keep {
        reason: KeepReason,
    },
    /// Synchronize removes this item, which the disk folder does not have.
    Delete {
        item: ArchiveItem,
    },
    Skip {
        reason: InputSkip,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeepReason {
    /// The disk copy is not newer. Times within two seconds count as equal.
    NotNewer,
    /// The disk copy or the archive's copy has no usable time, or the
    /// archive has only an MS-DOS time, which records no time zone, within a
    /// day of the disk time.
    TimeUnknown,
    /// Synchronize: the size and time match.
    Unchanged,
    /// Synchronize: the folder that would hold it on disk was not read, so
    /// the item is not deleted.
    NotCompared,
    /// Synchronize: the filter does not take the item, so it is not deleted.
    Filtered,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InputSkip {
    /// A symbolic link where links are not stored: in a format that holds
    /// none, and in an archive that is edited rather than created. Links are
    /// never followed.
    Link,
    /// A Windows junction, mount point or another reparse point that is not
    /// a symbolic link.
    ReparsePoint,
    /// A link whose target cannot be stored as it is.
    LinkTarget {
        reason: String,
    },
    /// A device, pipe or socket.
    Special,
    /// Freshen adds nothing new.
    NotInArchive,
    /// The input does not exist.
    Missing,
    Unreadable {
        reason: String,
    },
    /// The disk name is not valid Unicode, so it has no portable ZIP name.
    NameNotUnicode,
    NotPortable {
        reason: String,
    },
    /// An archive item has this name in another case.
    DifferentSpelling {
        existing: String,
    },
    /// A folder in the archive has the file's name.
    FolderInTheWay,
    /// A file in the archive has the folder's name.
    NotAFolder,
    /// Another input has the same archive name, or one that differs only in
    /// case or Unicode form.
    Duplicate,
    /// Larger than the configured per-entry verification limit, in bytes.
    TooLarge {
        limit: u64,
    },
    /// The archive's copy is encrypted; replacing it would drop encryption.
    Encrypted,
    /// The archive item with this name is a link or a special file.
    NotAFile,
    /// The archive item's name needs a reading decision first.
    NameUndecided,
    /// The archive has several items with this name.
    ArchiveDuplicate,
    /// Archive folders collide under portable name comparison.
    AmbiguousFolder,
    /// A selected folder, where each selected file is compressed on its own
    /// as a single-file stream, which holds one file (#379).
    FolderInStream,
    /// The filter leaves it out.
    Filtered,
    /// A `.gitignore` file leaves it out.
    Ignored,
    /// A value the filter needs is missing on disk, so it is not clear
    /// whether the file belongs in the archive.
    FilterUndecided {
        missing: Vec<MissingValue>,
    },
    /// The format of the new archive cannot hold the item.
    NotStorable {
        reason: String,
    },
    /// It changed each time it was read.
    Changing,
    /// A later entry of a converted archive has the same path.
    Superseded,
}

impl std::fmt::Display for KeepReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotNewer => "the archive's copy is as new or newer",
            Self::TimeUnknown => "a modification time is missing, so the archive's copy stays",
            Self::Unchanged => "same size and modification time",
            Self::NotCompared => "its folder on disk was not read, so it is not deleted",
            Self::Filtered => "the filter leaves it out, so it is not deleted",
        })
    }
}

impl std::fmt::Display for InputSkip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Link => f.write_str(
                "is a link; ArcForge stores links only when it creates a ZIP or TAR archive",
            ),
            Self::ReparsePoint => f.write_str(
                "is a junction or another reparse point, not a symbolic link, and is not added",
            ),
            Self::LinkTarget { reason } => write!(f, "is a link that cannot be stored: {reason}"),
            Self::Special => f.write_str("is a device, pipe or socket"),
            Self::NotInArchive => f.write_str("is not in the archive, and Freshen only replaces"),
            Self::Missing => f.write_str("does not exist"),
            Self::Unreadable { reason } => write!(f, "could not be read ({reason})"),
            Self::NameNotUnicode => f.write_str("has a name that is not valid Unicode"),
            Self::NotPortable { reason } => write!(f, "cannot be an archive name: {reason}"),
            Self::DifferentSpelling { existing } => write!(
                f,
                "the archive has {existing} spelled with other case or Unicode form"
            ),
            Self::FolderInTheWay => f.write_str("a folder in the archive has this name"),
            Self::NotAFolder => f.write_str("a file in the archive has this name"),
            Self::Duplicate => f.write_str("another input has the same archive name"),
            Self::TooLarge { limit } => {
                const GIB: u64 = 1 << 30;
                if limit % GIB == 0 {
                    write!(
                        f,
                        "is larger than {} GiB, the most one save adds as a file",
                        limit / GIB
                    )
                } else {
                    write!(
                        f,
                        "is larger than {limit} bytes, the most one save adds as a file"
                    )
                }
            }
            Self::Encrypted => f.write_str(
                "the archive's copy is encrypted, and replacing it would remove the encryption",
            ),
            Self::NotAFile => {
                f.write_str("the archive item with this name is a link or special file")
            }
            Self::NameUndecided => {
                f.write_str("the archive item's name needs a reading decision first")
            }
            Self::ArchiveDuplicate => f.write_str("the archive has several items with this name"),
            Self::AmbiguousFolder => {
                f.write_str("the archive stores several spellings of this folder")
            }
            Self::FolderInStream => {
                f.write_str("is a folder, and a compressed file holds one file")
            }
            Self::Filtered => f.write_str("the filter leaves it out"),
            Self::Ignored => f.write_str("a .gitignore file leaves it out"),
            Self::FilterUndecided { missing } => write!(
                f,
                "has no {}, which the filter needs",
                MissingValue::names(missing)
            ),
            Self::NotStorable { reason } => f.write_str(reason),
            Self::Changing => f.write_str("changed each time it was read"),
            Self::Superseded => {
                f.write_str("a later entry of the archive has the same name and replaces it")
            }
        }
    }
}

impl InputSkip {
    /// A skip the user should see before adding: the input exists but
    /// cannot be added as asked. Links where they are not stored, other
    /// reparse points, special files, Freshen's new files and what a filter
    /// leaves out are skipped by policy.
    pub fn is_problem(&self) -> bool {
        !matches!(
            self,
            Self::Link
                | Self::ReparsePoint
                | Self::Special
                | Self::NotInArchive
                | Self::Filtered
                | Self::Ignored
        )
    }

    /// Whether the archive misses something that the user asked for. A filter
    /// and Freshen leave out what the user did not ask for.
    pub fn is_loss(&self) -> bool {
        !matches!(self, Self::NotInArchive | Self::Filtered | Self::Ignored)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct PlannedInput {
    /// The archive path; a folder's ends in `/`.
    pub path: String,
    /// The file or folder on disk. None for a folder the plan creates and
    /// for an archive item Synchronize deletes or keeps.
    #[serde(serialize_with = "lossy_path")]
    pub source: Option<PathBuf>,
    pub directory: bool,
    pub size: u64,
    #[serde(flatten)]
    pub action: InputAction,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replacement_metadata: Option<ZipReplacementMetadata>,
    /// A symbolic link stored as a link: its target, and what the user
    /// should know about it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<PlannedLink>,
    /// A symbolic link or another reparse point on disk, whatever happens
    /// to it.
    #[serde(skip)]
    is_link: bool,
    #[serde(skip)]
    naming: Naming,
    #[serde(
        rename = "metadata",
        serialize_with = "serialize_planned_metadata",
        skip_serializing_if = "Option::is_none"
    )]
    staged: Option<StagedInput>,
    /// The time of the disk file, or of the archive item Synchronize
    /// deletes, as far as it is known.
    #[serde(skip)]
    modified: ModifiedTime,
}

impl PlannedInput {
    pub(super) fn modified_time(&self) -> ModifiedTime {
        self.modified
    }

    /// Whether the input is a symbolic link or another reparse point.
    pub(super) fn is_link(&self) -> bool {
        self.is_link
    }

    /// What the user should know about a link the plan stores, in a
    /// sentence, or `None`.
    pub fn link_warning(&self) -> Option<String> {
        let link = self.link.as_ref()?;
        link.message(&self.path)
    }

    /// Whether a format that does not store links leaves this link out
    /// with `InputSkip::Link`: a link it would add, or one it would refuse
    /// for its target or its name. A link already left out stays as it is.
    fn left_out_without_links(&self) -> bool {
        self.is_link
            && match &self.action {
                InputAction::Add => true,
                InputAction::Skip { reason } => matches!(
                    reason,
                    InputSkip::LinkTarget { .. }
                        | InputSkip::NotPortable { .. }
                        | InputSkip::Unreadable { .. }
                        | InputSkip::Missing
                ),
                _ => false,
            }
    }

    /// Why a format with `names` cannot store this item, if it would.
    fn name_problem(&self, names: StoredNames) -> Option<String> {
        (self.is_added())
            .then(|| names.problem(&self.path))
            .flatten()
    }

    /// Whether the plan writes this item from disk as a new one.
    fn is_added(&self) -> bool {
        self.action == InputAction::Add && (self.staged.is_some() || self.link.is_some())
    }

    /// Why it is not in the new archive, if that is a loss.
    pub(super) fn left_out(&self) -> Option<LeftOut> {
        match &self.action {
            InputAction::Skip { reason } if reason.is_loss() => Some(LeftOut {
                path: self.path.clone(),
                reason: reason.clone(),
            }),
            _ => None,
        }
    }

    /// Do `action` instead, which adds or replaces nothing.
    pub(super) fn leave_out(&mut self, action: InputAction) {
        self.action = action;
        self.staged = None;
        self.link = None;
    }

    /// The version of the disk item the plan writes, if it writes one.
    pub(super) fn staged(&self) -> Option<&StagedInput> {
        self.staged.as_ref()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn pasted_input(&mut self) -> Option<&mut StagedInput> {
        self.staged.as_mut()
    }

    pub fn metadata(&self) -> Option<ZipInputMetadata> {
        self.staged.as_ref().map(StagedInput::zip_metadata)
    }

    /// Changes to disk metadata as displayed in desktop and CLI reviews.
    pub fn metadata_description(&self) -> Option<String> {
        let input = self.metadata()?;
        Some(match &self.replacement_metadata {
            Some(replacement) => format!(
                "{} · {} · {replacement}",
                input.modification_time,
                input.permission_evidence(),
            ),
            None => input.to_string(),
        })
    }
}

/// A symbolic link on disk that the plan stores as a link.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PlannedLink {
    /// The target as the archive stores it, with `/` between components.
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<LinkWarning>,
}

impl PlannedLink {
    fn message(&self, path: &str) -> Option<String> {
        let target = &self.target;
        Some(match self.warning? {
            LinkWarning::Absolute => format!(
                "{path:?} is a link to the absolute path {target:?}. It is stored as it is, as tar \
                 stores it, so the archive shows a path of this computer. ArcForge's extraction \
                 does not create it as a link; other tools may, and it then points to that path \
                 on their system."
            ),
            LinkWarning::Outside => format!(
                "{path:?} is a link to {target:?}, which leads out of the archive. It is stored as \
                 it is, as tar stores it. ArcForge's extraction does not create it as a link; \
                 other tools may, and it then points outside the folder they extract into."
            ),
            LinkWarning::AfterName => format!(
                "{path:?} is a link to {target:?}, which has `..` after a folder name. It is \
                 stored as it is, as tar stores it. ArcForge's extraction does not create it as \
                 a link, since another link in that folder's place could lead it elsewhere; \
                 other tools may."
            ),
            LinkWarning::NotInArchive => {
                format!("{path:?} is a link to {target:?}, which is not in the archive.")
            }
        })
    }
}

/// Why a stored link needs the user's attention. The first three are links
/// ArcForge's extraction refuses to create, as tar stores them.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkWarning {
    /// The target is an absolute path, a place on this computer.
    Absolute,
    /// The target, read from the link's folder in the archive, leads out
    /// of the archive.
    Outside,
    /// The target has `..` after a folder name.
    AfterName,
    /// The target stays inside the archive, but nothing in it has that
    /// path: the link dangles, on disk or because its target is left out.
    NotInArchive,
}

impl LinkWarning {
    /// A few words for a row of a review.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Absolute => "absolute target",
            Self::Outside => "leads out of the archive",
            Self::AfterName => "`..` after a folder name",
            Self::NotInArchive => "target not in the archive",
        }
    }

    /// Whether ArcForge's extraction refuses to create the link.
    pub const fn extraction_refuses(self) -> bool {
        !matches!(self, Self::NotInArchive)
    }
}

fn serialize_planned_metadata<S: Serializer>(
    input: &Option<StagedInput>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    input
        .as_ref()
        .map(StagedInput::zip_metadata)
        .serialize(serializer)
}

fn lossy_path<S: Serializer>(path: &Option<PathBuf>, serializer: S) -> Result<S::Ok, S::Error> {
    match path {
        Some(path) => serializer.serialize_some(&path.to_string_lossy()),
        None => serializer.serialize_none(),
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct PlanSummary {
    pub added: usize,
    pub replaced: usize,
    pub merged: usize,
    pub kept: usize,
    pub deleted: usize,
    pub skipped: usize,
    /// Skipped items that are problems rather than policy.
    pub problems: usize,
    /// Bytes of the files to add or replace.
    pub bytes: u64,
    /// Names that are stored in another Unicode form than on disk, which
    /// happens only on macOS.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub composed: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct InputPlan {
    pub mode: UpdateMode,
    /// The archive folder the items go into, as the archive spells it.
    pub destination: String,
    /// Synchronize only: the archive folder that follows the disk folder,
    /// with a trailing `/`, or empty for the whole archive. Nothing outside
    /// it changes.
    pub scope: Option<String>,
    pub items: Vec<PlannedInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_policy: Option<MetadataPolicy>,
}

impl InputPlan {
    pub fn summary(&self) -> PlanSummary {
        let mut summary = PlanSummary {
            composed: self.composed_names().map(|(count, _)| count),
            ..PlanSummary::default()
        };
        for item in &self.items {
            match &item.action {
                InputAction::Add => summary.added += 1,
                InputAction::Replace { .. } => summary.replaced += 1,
                InputAction::Merge => summary.merged += 1,
                InputAction::Keep { .. } => summary.kept += 1,
                InputAction::Delete { .. } => summary.deleted += 1,
                InputAction::Skip { reason } => {
                    summary.skipped += 1;
                    summary.problems += usize::from(reason.is_problem());
                }
            }
            if item.staged.as_ref().is_some_and(|input| !input.directory) {
                summary.bytes += item.size;
            }
        }
        summary
    }

    /// Keep `folder`, a private folder of the session, while a staged input
    /// read from it is staged or can be redone: ArcForge's own copies of
    /// the inputs, such as items pasted from another window (#55).
    pub fn keep_folder(&mut self, folder: &Arc<super::temporary::PrivateFolder>) {
        for item in &mut self.items {
            if let Some(input) = &mut item.staged
                && input.source.starts_with(folder.path())
            {
                input.private_folder = Some(InputFolder(Arc::clone(folder)));
            }
        }
    }

    /// The plan adds, replaces or deletes something.
    pub fn changes_archive(&self) -> bool {
        self.items.iter().any(|item| {
            matches!(
                item.action,
                InputAction::Add | InputAction::Replace { .. } | InputAction::Delete { .. }
            )
        })
    }

    /// One sentence for each stored link the user should know about, and one
    /// for names of which macOS and Windows can hold only one.
    pub fn warnings(&self) -> Vec<String> {
        let mut twins = Twins::default();
        self.items.iter().for_each(|item| twins.consider(item));
        self.items
            .iter()
            .filter(|item| item.staged.is_some())
            .filter_map(PlannedInput::link_warning)
            .chain(twins.warning())
            .collect()
    }

    /// The plan for a format that does not store links: each link that
    /// would be stored, or is a problem as a link, is left out instead.
    fn without_links(&self) -> Self {
        let mut plan = self.clone();
        for item in &mut plan.items {
            if item.left_out_without_links() {
                item.leave_out(InputAction::Skip {
                    reason: InputSkip::Link,
                });
            }
        }
        plan
    }

    /// Whether a format that does not store links changes the plan.
    fn has_links_to_leave_out(&self) -> bool {
        self.items.iter().any(PlannedInput::left_out_without_links)
    }

    /// Leave out each item with a name that the format cannot store. It is
    /// a problem, so nothing is written unless the user skips problems.
    fn leave_out_names(&mut self, names: StoredNames) {
        for item in &mut self.items {
            if let Some(reason) = item.name_problem(names) {
                item.leave_out(InputAction::Skip {
                    reason: InputSkip::NotPortable { reason },
                });
            }
        }
    }

    /// Leave out what the format cannot hold for another reason than its
    /// name. These are problems, too.
    fn leave_out_unstorable(&mut self, limits: ItemLimits) {
        for (at, reason) in limits.problems(&self.items) {
            self.items[at].leave_out(InputAction::Skip {
                reason: InputSkip::NotStorable { reason },
            });
        }
    }

    /// What the archive does not have although it was asked for.
    pub fn left_out(&self) -> impl Iterator<Item = LeftOut> {
        self.items.iter().filter_map(PlannedInput::left_out)
    }

    /// Items that exist but cannot be added as asked.
    pub fn problems(&self) -> impl Iterator<Item = &PlannedInput> {
        self.items.iter().filter(
            |item| matches!(&item.action, InputAction::Skip { reason } if reason.is_problem()),
        )
    }

    /// Apply the plan to staged edits, as one change.
    pub fn stage(
        &self,
        removed: &mut BTreeSet<EntryId>,
        files: &mut StagedFiles,
        new_folders: &mut NewFolders,
    ) {
        for item in &self.items {
            match (&item.action, &item.staged) {
                (InputAction::Add, Some(input)) => {
                    files
                        .added
                        .insert(Arc::from(item.path.as_str()), input.clone());
                }
                // A destination folder that does not exist yet.
                (InputAction::Add, None) => {
                    new_folders.insert(Arc::from(item.path.as_str()));
                }
                (InputAction::Replace { item: target }, Some(input)) => match target {
                    ArchiveItem::Entry(id) => {
                        files.replaced.insert(*id, input.clone());
                    }
                    ArchiveItem::Added(path) => {
                        files.added.insert(path.clone(), input.clone());
                    }
                    ArchiveItem::Copied(path) => {
                        files.copied.remove(path);
                        files.added.insert(path.clone(), input.clone());
                    }
                    ArchiveItem::NewFolder(_) => {}
                },
                (InputAction::Delete { item: target }, _) => match target {
                    ArchiveItem::Entry(id) => {
                        removed.insert(*id);
                        files.replaced.remove(id);
                    }
                    ArchiveItem::Added(path) => {
                        files.added.remove(path);
                    }
                    ArchiveItem::Copied(path) => {
                        files.copied.remove(path);
                    }
                    ArchiveItem::NewFolder(path) => {
                        new_folders.remove(path);
                    }
                },
                _ => {}
            }
        }
    }
}

/// Read-only preview of the disk inputs for a new archive. The publication
/// step can use the same staged paths and version stamps after confirmation.
#[derive(Clone, Debug, Serialize)]
#[serde(transparent)]
pub struct NewArchiveInputs {
    plan: InputPlan,
    /// The log of the inputs that change until they are read, which each of
    /// them has as well. The files of a conversion are copies and have none.
    #[serde(skip)]
    live: Option<Live>,
}

impl NewArchiveInputs {
    /// Bind already-validated archive names to separately staged disk inputs,
    /// and to links with what the user should know about each.
    pub(super) fn from_conversion(
        entries: impl IntoIterator<Item = (String, StagedInput, Option<LinkWarning>)>,
    ) -> Self {
        let items = entries
            .into_iter()
            .map(|(mut path, input, warning)| {
                if input.directory && !path.ends_with('/') {
                    path.push('/');
                }
                PlannedInput {
                    path,
                    source: Some(input.source.clone()),
                    directory: input.directory,
                    size: input.size,
                    action: InputAction::Add,
                    replacement_metadata: None,
                    is_link: input.link.is_some(),
                    link: input
                        .link
                        .clone()
                        .map(|target| PlannedLink { target, warning }),
                    naming: Naming::PLAIN,
                    modified: input.modified_time(),
                    staged: Some(input),
                }
            })
            .collect();
        Self {
            plan: InputPlan {
                mode: UpdateMode::AddReplace,
                destination: String::new(),
                scope: None,
                items,
                metadata_policy: Some(CREATE_POLICY),
            },
            live: None,
        }
    }

    pub fn preview(&self) -> &InputPlan {
        &self.plan
    }

    /// The plan as `format` writes it. ZIP and TAR store symbolic links as
    /// links; the other formats leave them out. A name that the format
    /// cannot store is a problem. The plan says why.
    pub fn for_format(&self, format: &super::CreateFormat) -> std::borrow::Cow<'_, Self> {
        self.adapted(format.stored_items())
            .map_or(std::borrow::Cow::Borrowed(self), std::borrow::Cow::Owned)
    }

    /// The plan for the formats that hold only `stored`.
    #[must_use]
    pub fn for_formats_with(self, stored: StoredItems) -> Self {
        self.adapted(stored).unwrap_or(self)
    }

    /// The plan without the files in `unreadable`, which has a reason for
    /// each: a program can lock a file, and only an attempt to read it shows
    /// that. They are problems of the plan, as a file that is missing.
    #[must_use]
    pub fn leaving_out(mut self, unreadable: &BTreeMap<PathBuf, String>) -> Self {
        for item in &mut self.plan.items {
            let reason = item.source.as_ref().and_then(|it| unreadable.get(it));
            if let Some(reason) = reason
                && !item.directory
                && item.staged.is_some()
            {
                let reason = reason.clone();
                item.action = InputAction::Skip {
                    reason: InputSkip::Unreadable { reason },
                };
                item.staged = None;
            }
        }
        self
    }

    /// The changed plan, if a format with these rules changes it.
    fn adapted(&self, stored: StoredItems) -> Option<Self> {
        let StoredItems {
            links,
            names,
            limits,
        } = stored;
        let without_links = !links && self.plan.has_links_to_leave_out();
        if !without_links
            && !self
                .plan
                .items
                .iter()
                .any(|item| item.name_problem(names).is_some())
            && limits.problems(&self.plan.items).is_empty()
        {
            return None;
        }
        let mut plan = if without_links {
            self.plan.without_links()
        } else {
            self.plan.clone()
        };
        plan.leave_out_names(names);
        plan.leave_out_unstorable(limits);
        Some(Self {
            plan,
            live: self.live.clone(),
        })
    }

    /// The selected file when the plan holds exactly one file and nothing
    /// else, the only plan a single-file stream can be written from.
    pub fn single_file(&self) -> Option<&std::path::Path> {
        let mut staged = self.staged();
        match (staged.next(), staged.next()) {
            (Some((_, input)), None) if !input.directory && input.link.is_none() => {
                Some(&input.source)
            }
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn forget_modified_time(&mut self, name: &str) {
        self.plan
            .items
            .iter_mut()
            .find(|item| item.path == name)
            .and_then(|item| item.staged.as_mut())
            .expect("planned input")
            .modified = None;
    }

    pub(super) fn staged(&self) -> impl Iterator<Item = (&str, &StagedInput)> {
        self.plan.items.iter().filter_map(|item| {
            item.staged
                .as_ref()
                .map(|input| (item.path.as_str(), input))
        })
    }
}

/// Plan the archive's root from selected files and folders without opening
/// a source archive. An empty selection can create an empty archive.
pub fn plan_new_archive_inputs(
    sources: &[PathBuf],
    limits: &InputLimits,
    cancel: &CancellationToken,
) -> Result<NewArchiveInputs, ArchiveError> {
    plan_filtered_archive_inputs(sources, None, limits, cancel)
}

/// [`plan_new_archive_inputs`] without what `filter` leaves out. The plan
/// lists those items too, with the reason.
pub fn plan_filtered_archive_inputs(
    sources: &[PathBuf],
    filter: Option<&InputFilter>,
    limits: &InputLimits,
    cancel: &CancellationToken,
) -> Result<NewArchiveInputs, ArchiveError> {
    super::capabilities::require_creating()?;
    cancel.check()?;
    let children = creation_roots(sources, limits.max_items)?;
    let zone = local_zone();
    let mut planner = Planner::new(
        Index::default(),
        UpdateMode::AddReplace,
        &zone,
        limits,
        cancel,
    );
    planner.filter = filter;
    planner.store_links = true;
    planner.creating = true;
    planner.live = Some(Live::default());
    planner.roots = roots(&children);
    planner.visit("", children, None)?;
    let live = planner.live.clone();
    Ok(NewArchiveInputs {
        plan: planner.finish(String::new(), Some(CREATE_POLICY))?,
        live,
    })
}

/// Use the same portable names, collision decisions and no-follow
/// inspection as an interactive plan. No filtering, edits or selection
/// review can change the set once this scan has completed.
pub(super) fn scan_new_disk(
    sources: &[PathBuf],
    limits: &InputLimits,
    cancel: &CancellationToken,
    spill: bool,
    accept: &mut dyn FnMut(PlannedInput) -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    super::capabilities::require_creating()?;
    cancel.check()?;
    let children = creation_roots(sources, limits.max_items)?;
    let zone = local_zone();
    let mut planner = Planner::new(
        Index::default(),
        UpdateMode::AddReplace,
        &zone,
        limits,
        cancel,
    );
    planner.store_links = true;
    planner.creating = true;
    planner.accept = Some(accept);
    planner.spill_children = spill;
    planner.visit("", children, None)?;
    planner.emit()
}

/// Plan each selected root in its own archive namespace, with one shared
/// scan budget. The native paths remain tied to the displayed plans. With
/// `files_only`, for one single-file stream per root, a selected folder is
/// a skipped problem and is not read.
pub(super) fn plan_archive_roots(
    sources: &[PathBuf],
    filter: Option<&InputFilter>,
    files_only: bool,
    limits: &InputLimits,
    cancel: &CancellationToken,
) -> Result<Vec<NewArchiveInputs>, ArchiveError> {
    super::capabilities::require_creating()?;
    cancel.check()?;
    let sources = creation_roots(sources, limits.max_items)?;
    let zone = local_zone();
    let mut remaining = limits.clone();
    let mut plans = Vec::with_capacity(sources.len());
    for (name, source) in sources {
        cancel.check()?;
        let mut planner = Planner::new(
            Index::default(),
            UpdateMode::AddReplace,
            &zone,
            &remaining,
            cancel,
        );
        planner.files_only = files_only;
        // A ZIP stores links; a single-file stream holds one file.
        planner.store_links = !files_only;
        planner.creating = true;
        planner.filter = filter;
        planner.live = Some(Live::default());
        planner.roots = vec![source.clone()];
        planner.visit("", vec![(name, source)], None)?;
        let visited = planner.visited;
        let live = planner.live.clone();
        // The batch carries one shared policy, independent of its output count.
        let plan = planner.finish(String::new(), None)?;
        remaining.max_items -= visited;
        remaining.max_total_bytes -= plan.summary().bytes;
        plans.push(NewArchiveInputs { plan, live });
    }
    Ok(plans)
}

fn creation_roots(
    sources: &[PathBuf],
    max_items: usize,
) -> Result<Vec<(OsString, PathBuf)>, ArchiveError> {
    let mut children = top_level_sources(sources, max_items)?;
    if children.iter().any(|(_, path)| path.is_relative()) {
        let directory = std::env::current_dir()?;
        for (_, path) in &mut children {
            if path.is_relative() {
                *path = directory.join(&*path);
            }
        }
    }
    children.sort();
    Ok(children)
}

/// Plan `request` against the document. Reads the disk but changes nothing.
/// The plan lists every input with what will happen to it; Synchronize
/// also lists the archive items it deletes, only inside its scope.
pub fn plan_inputs(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    request: &InputRequest<'_>,
    limits: &InputLimits,
    cancel: &CancellationToken,
) -> Result<InputPlan, ArchiveError> {
    plan_inputs_in(snapshot, edits, request, limits, &local_zone(), cancel)
}

/// [`plan_inputs`] for sources that were extracted from another archive to
/// be added to this one. A source in `names` gets the name it has there,
/// unless this archive cannot store it or another source has it.
pub fn plan_named_inputs(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    request: &InputRequest<'_>,
    names: &InputNames,
    limits: &InputLimits,
    cancel: &CancellationToken,
) -> Result<InputPlan, ArchiveError> {
    let zone = local_zone();
    plan_with_names(
        snapshot,
        edits,
        request,
        (!names.is_empty()).then_some(names),
        limits,
        &zone,
        cancel,
    )
}

pub(super) fn plan_inputs_in(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    request: &InputRequest<'_>,
    limits: &InputLimits,
    zone: &TimeZone,
    cancel: &CancellationToken,
) -> Result<InputPlan, ArchiveError> {
    plan_with_names(snapshot, edits, request, None, limits, zone, cancel)
}

fn plan_with_names(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    request: &InputRequest<'_>,
    names: Option<&InputNames>,
    limits: &InputLimits,
    zone: &TimeZone,
    cancel: &CancellationToken,
) -> Result<InputPlan, ArchiveError> {
    super::capabilities::require_creating()?;
    cancel.check()?;
    snapshot.require(ArchiveCapability::AddFiles)?;
    if request.sources.is_empty() {
        return Err(ArchiveError::Unsupported(
            "choose at least one file or folder to add".into(),
        ));
    }
    let index = Index::build(snapshot, edits, cancel)?;
    let mut planner = Planner::new(index, request.mode, zone, limits, cancel);
    planner.filter = request.filter;
    let stored = StoredNames::of_archive(&snapshot.capabilities().format.id);
    planner.names = names.map(|names| (names, stored));
    let destination = planner.destination(request.destination)?;
    snapshot.session.check_new_entries(&destination)?;
    if request.mode == UpdateMode::Synchronize {
        let [source] = request.sources else {
            return Err(ArchiveError::Unsupported(
                "Synchronize takes exactly one folder".into(),
            ));
        };
        let source = input_source_path(source);
        let metadata = DiskLocation::Ambient
            .settled_metadata(&source)
            .map_err(|error| input_error(&source, &error))?;
        if !metadata.is_dir() {
            return Err(ArchiveError::Unsupported(format!(
                "Synchronize takes a folder, and {} is not one",
                source.display()
            )));
        }
        let location = DiskLocation::Ambient;
        let folder = planner.read_children(&source, location, &metadata)?;
        planner.read.insert(portable_collision_key(&destination));
        planner.roots = vec![source.clone()];
        planner.visit_children(&destination, &source, folder.children, &folder.directory)?;
        verify_disk_folder_path(&source, location, &metadata, folder.stamp)?;
        planner.delete_missing(snapshot, edits, &destination)?;
    } else {
        let children = top_level_sources(request.sources, limits.max_items)?;
        planner.roots = roots(&children);
        planner.visit(&destination, children, None)?;
    }
    let policy = snapshot
        .capabilities()
        .format
        .metadata_policy(MetadataOperation::Update);
    let mut plan = planner.finish(destination, policy)?;
    plan.leave_out_names(stored);
    check_entry_count(snapshot, edits, &plan, limits.max_archive_entries)?;
    for item in &mut plan.items {
        cancel.check()?;
        if let (
            InputAction::Replace {
                item: ArchiveItem::Entry(id),
            },
            Some(input),
        ) = (&item.action, &item.staged)
        {
            item.replacement_metadata = Some(
                snapshot
                    .session
                    .preview_replacement_metadata(*id, edits, input.mode)?,
            );
        }
    }
    Ok(plan)
}

fn roots(children: &[(OsString, PathBuf)]) -> Vec<PathBuf> {
    children.iter().map(|(_, path)| path.clone()).collect()
}

fn top_level_sources(
    sources: &[PathBuf],
    limit: usize,
) -> Result<Vec<(OsString, PathBuf)>, ArchiveError> {
    if sources.len() > limit {
        return Err(input_item_limit());
    }
    sources
        .iter()
        .map(|source| {
            let name = source.file_name().ok_or_else(|| {
                ArchiveError::Unsupported(format!(
                    "{} has no file name; choose files or folders inside it",
                    source.display()
                ))
            })?;
            Ok((name.to_owned(), input_source_path(source)))
        })
        .collect()
}

/// The path in a new archive of `sources` of the item at `path` on disk.
pub(super) fn archive_path(sources: &[PathBuf], path: &Path) -> String {
    let within = sources.iter().find_map(|source| {
        let source = input_source_path(source);
        let source = std::path::absolute(&source).unwrap_or(source);
        let name = source.file_name()?.to_owned();
        Some(Path::new(&name).join(path.strip_prefix(&source).ok()?))
    });
    let within = within.as_deref().unwrap_or(path);
    let parts = within.iter().map(OsStr::to_string_lossy);
    parts.collect::<Vec<_>>().join("/")
}

/// Redundant trailing slashes and dots must not change how the final
/// component is checked for a link. Keep the parent and leaf as OS paths.
pub(super) fn input_source_path(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(leaf)) => parent.join(leaf),
        _ => path.to_owned(),
    }
}

fn disk_folder_changed(path: &Path) -> ArchiveError {
    ArchiveError::InputUnavailable {
        path: path.to_string_lossy().into_owned(),
        reason: "the folder changed while its contents were being read".into(),
    }
}

/// The lookup context for an input. Its native path is for display and
/// reopening during Save. Child lookups use their held parent.
#[derive(Clone, Copy)]
enum DiskLocation<'a> {
    Ambient,
    Child(&'a Dir, &'a OsStr),
}

impl<'a> DiskLocation<'a> {
    fn at(directory: Option<&'a Dir>, name: &'a OsStr) -> Self {
        directory.map_or(Self::Ambient, |directory| Self::Child(directory, name))
    }

    fn metadata(self, source: &Path) -> io::Result<Metadata> {
        match self {
            Self::Ambient => fs::symlink_metadata(source).map(Metadata::from_just_metadata),
            Self::Child(parent, name) => parent.symlink_metadata(name),
        }
    }

    /// [`Self::metadata`], with the time that the server gave a file or a
    /// folder which was just written to a network volume. The stamp of an
    /// input is compared with the file that a writer opens later.
    fn settled_metadata(self, source: &Path) -> io::Result<Metadata> {
        let found = self.metadata(source)?;
        #[cfg(unix)]
        let found = match self {
            Self::Ambient => match parent_and_leaf(source) {
                Some((parent, name)) => {
                    network_times::settled(found, source, || super::folder::open(parent), name)
                }
                None => found,
            },
            Self::Child(parent, name) => network_times::settled(found, source, || Ok(parent), name),
        };
        Ok(found)
    }

    /// Read the link at `source` without following it.
    fn read_link(self, source: &Path, metadata: &Metadata) -> io::Result<DiskLink> {
        match self {
            Self::Ambient => {
                let (parent, leaf) = link_parent(source)?;
                read_disk_link(&parent, leaf, metadata)
            }
            Self::Child(parent, name) => read_disk_link(parent, name, metadata),
        }
    }

    /// Whether this process may read the file. A lock or a server can still
    /// refuse it later.
    #[cfg(unix)]
    fn check_readable(self, source: &Path) -> io::Result<()> {
        use rustix::fs::{Access, AtFlags, CWD, accessat};
        use rustix::io::Errno;
        let (access, flags) = (Access::READ_OK, AtFlags::EACCESS);
        let found = match self {
            Self::Ambient => accessat(CWD, source, access, flags),
            Self::Child(parent, name) => accessat(parent, name, access, flags),
        };
        match found {
            Err(error @ (Errno::ACCESS | Errno::PERM)) => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn open_directory(self, source: &Path) -> io::Result<Dir> {
        match self {
            Self::Ambient => match (source.parent(), source.file_name()) {
                (Some(parent), Some(leaf)) => {
                    let parent = if parent.as_os_str().is_empty() {
                        Path::new(".")
                    } else {
                        parent
                    };
                    super::folder::open(parent)?.open_dir_nofollow(leaf)
                }
                _ => Dir::open_ambient_dir(source, ambient_authority()),
            },
            Self::Child(parent, name) => parent.open_dir_nofollow(name),
        }
    }

    #[cfg(windows)]
    fn file_stamp(self, source: &Path, expected: &Metadata) -> io::Result<InputStamp> {
        use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
        use cap_std::fs::{OpenOptions, OpenOptionsExt};

        let (opened, stamp) = match self {
            Self::Ambient => InputStamp::read_path(source)?,
            Self::Child(parent, name) => {
                let mut options = OpenOptions::new();
                options
                    .read(true)
                    .access_mode(arcforge_platform_fs::INPUT_METADATA_ACCESS)
                    .follow(FollowSymlinks::No);
                InputStamp::read_file(&parent.open_with(name, &options)?.into_std())?
            }
        };
        if !matches_observation(expected, &opened, stamp) {
            return Err(io::Error::other(
                "the file changed while its metadata was being read",
            ));
        }
        Ok(stamp)
    }
}

/// A symbolic link's target as the system stores it.
pub(super) struct DiskTarget {
    pub(super) name: PathBuf,
    /// Whether Windows reads the target from the link's folder, as its
    /// reparse data records; `None` elsewhere, where a target is read as
    /// written.
    pub(super) relative: Option<bool>,
}

/// What a link on disk holds, read without following it.
pub(super) enum DiskLink {
    /// A symbolic link: its target, and a stamp of the link itself.
    Symbolic(DiskTarget, InputStamp),
    /// A Windows junction, mount point or another reparse point that is not
    /// a symbolic link.
    #[cfg_attr(not(windows), allow(dead_code))]
    OtherReparsePoint,
}

/// The folder that holds `source`, opened, and the name of `source` in it.
fn link_parent(source: &Path) -> io::Result<(Dir, &OsStr)> {
    let (parent, leaf) = parent_and_leaf(source)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "is not a path to a link"))?;
    Ok((super::folder::open(parent)?, leaf))
}

/// The path of the folder that holds `source`, and the name of `source` in it.
fn parent_and_leaf(source: &Path) -> Option<(&Path, &OsStr)> {
    let (parent, leaf) = (source.parent()?, source.file_name()?);
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    Some((parent, leaf))
}

/// Read the link `name` in `parent`, whose `metadata` was read without
/// following it, as `readlinkat` does: relative to the open folder, never
/// following the link and never resolving its target. On Windows the
/// reparse point is opened itself, and its type, identity and target are
/// all read from that one handle.
pub(super) fn read_disk_link(
    parent: &Dir,
    name: &OsStr,
    metadata: &Metadata,
) -> io::Result<DiskLink> {
    #[cfg(windows)]
    {
        use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
        use cap_std::fs::{OpenOptions, OpenOptionsExt};
        // FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS
        const OPEN_LINK_ITSELF: u32 = 0x0020_0000 | 0x0200_0000;
        let mut options = OpenOptions::new();
        options
            .access_mode(arcforge_platform_fs::INPUT_METADATA_ACCESS)
            .custom_flags(OPEN_LINK_ITSELF)
            .follow(FollowSymlinks::No);
        let link = parent.open_with(name, &options)?.into_std();
        let (identity, target) = match arcforge_platform_fs::opened_link(&link)? {
            arcforge_platform_fs::OpenedLink::Symbolic(identity, target) => (identity, target),
            arcforge_platform_fs::OpenedLink::OtherReparsePoint => {
                return Ok(DiskLink::OtherReparsePoint);
            }
            arcforge_platform_fs::OpenedLink::NotReparsePoint => {
                return Err(io::Error::other("is no longer a link"));
            }
        };
        let target = DiskTarget {
            name: PathBuf::from(target.name),
            relative: Some(target.relative),
        };
        Ok(DiskLink::Symbolic(
            target,
            InputStamp::new(metadata, identity.parts(), None),
        ))
    }
    #[cfg(not(windows))]
    {
        let target = DiskTarget {
            name: parent.read_link_contents(name)?,
            relative: None,
        };
        Ok(DiskLink::Symbolic(target, InputStamp::from_stat(metadata)))
    }
}

/// A link's target as an archive stores it, in the form that names have, with
/// `/` between its components.
pub(super) fn link_text(target: &DiskTarget) -> Result<String, String> {
    let text = target
        .name
        .to_str()
        .ok_or_else(|| "its target is not valid Unicode".to_owned())?;
    let text = match target.relative {
        Some(relative) => windows_link_text(text, relative),
        None => text.to_owned(),
    };
    let text = stored_text(&text).into_owned();
    if text.contains('\0') {
        return Err("its target has a NUL character".into());
    }
    Ok(text)
}

/// A Windows target with `/` between its components. A relative target
/// keeps its text, whatever it looks like. An absolute one is written so
/// that it reads as absolute: a drive path as `C:/...`, a share as
/// `//server/share/...`, and a device or volume path as `//?/...`, so an
/// archive never holds an absolute target that reads as a relative one.
fn windows_link_text(text: &str, relative: bool) -> String {
    let drive = |path: &str| {
        let first = path.split(['\\', '/']).next().unwrap_or_default();
        first.len() == 2 && first.ends_with(':') && first.as_bytes()[0].is_ascii_alphabetic()
    };
    if relative {
        return text.replace('\\', "/");
    }
    // `\??\` starts an NT path, as a substitute name has it; `\\?\` the
    // same path in Win32 form.
    let absolute = match text
        .strip_prefix(r"\??\")
        .or_else(|| text.strip_prefix(r"\\?\"))
    {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}"),
            None if drive(rest) => rest.to_owned(),
            None => format!(r"\\?\{rest}"),
        },
        None => text.to_owned(),
    }
    .replace('\\', "/");
    if absolute.starts_with('/') || drive(&absolute) {
        absolute
    } else {
        format!("//?/{absolute}")
    }
}

/// Check a link target as ArcForge's extraction checks it, for a link
/// `depth` folders below the top of the archive. A target extraction
/// refuses for where it leads is stored with a warning, as tar stores it;
/// one with a name this system does not allow is not stored.
pub(super) fn link_warning(
    text: &str,
    depth: usize,
    max_bytes: usize,
) -> Result<Option<LinkWarning>, String> {
    // A target that is absolute or leads out of the archive skips the
    // checks of its names and length, but not this one: another program
    // may print the target, and a control character in it would reach the
    // terminal.
    if text.chars().any(char::is_control) {
        return Err("the target has a control character".into());
    }
    let first = text.split('/').next().unwrap_or_default();
    let drive =
        first.len() == 2 && first.ends_with(':') && first.as_bytes()[0].is_ascii_alphabetic();
    match LinkTarget::check(text, depth, max_bytes) {
        Ok(_) => Ok(None),
        Err(LinkRefusal::Outside) if text.starts_with('/') || drive => {
            Ok(Some(LinkWarning::Absolute))
        }
        Err(LinkRefusal::Outside) => Ok(Some(LinkWarning::Outside)),
        Err(LinkRefusal::AfterName) => Ok(Some(LinkWarning::AfterName)),
        Err(LinkRefusal::Unsupported(reason)) => Err(reason.to_owned()),
    }
}

/// The metadata and stamp of an open folder, read from its handle.
pub(super) fn directory_stamp(directory: &Dir) -> io::Result<(Metadata, InputStamp)> {
    // Windows reads a folder's identity and change time from a handle of
    // its own.
    #[cfg(windows)]
    return InputStamp::read_file(&directory.try_clone()?.into_std_file());
    #[cfg(not(windows))]
    {
        let metadata = directory.dir_metadata()?;
        let stamp = InputStamp::from_stat(&metadata);
        Ok((metadata, stamp))
    }
}

/// The metadata and stamp of the folder `name` in `parent`, read without
/// following a link: a link in its place reads as a link.
pub(super) fn folder_stamp_in(
    parent: &Dir,
    name: &OsStr,
    path: &Path,
) -> io::Result<(Metadata, InputStamp)> {
    #[cfg(windows)]
    {
        // A folder's identity needs a handle on Windows, as in the review.
        let _ = (parent, name);
        InputStamp::read_path(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        let metadata = parent.symlink_metadata(name)?;
        let stamp = InputStamp::from_stat(&metadata);
        Ok((metadata, stamp))
    }
}

/// Check that `path` still names the folder that was listed. Outside
/// Windows the name is looked up, without following a link, which reads
/// its identity; Windows needs a handle for that.
fn verify_disk_folder_path(
    path: &Path,
    location: DiskLocation<'_>,
    expected: &Metadata,
    stamp: InputStamp,
) -> Result<(), ArchiveError> {
    #[cfg(windows)]
    let current = location
        .open_directory(path)
        .and_then(|directory| directory_stamp(&directory));
    #[cfg(not(windows))]
    let current = location.metadata(path).map(|metadata| {
        let stamp = InputStamp::from_stat(&metadata);
        (metadata, stamp)
    });
    let (actual, current) = current.map_err(|error| directory_read_error(path, error))?;
    if current != stamp || !matches_observation(expected, &actual, current) {
        return Err(disk_folder_changed(path));
    }
    Ok(())
}

struct DiskFolder {
    directory: Dir,
    children: wide::Children,
    stamp: InputStamp,
}

fn check_entry_count(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    plan: &InputPlan,
    maximum: u64,
) -> Result<(), ArchiveError> {
    let summary = plan.summary();
    let count = (snapshot.entries.len() as u64)
        .saturating_sub(edits.removed.len() as u64)
        .checked_add(edits.new_folders.len() as u64)
        .and_then(|count| count.checked_add(edits.files.added.len() as u64))
        .and_then(|count| count.checked_add(edits.files.copied.len() as u64))
        .and_then(|count| count.checked_add(summary.added as u64))
        .and_then(|count| count.checked_sub(summary.deleted as u64));
    if count.is_none_or(|count| count > maximum) {
        return Err(ArchiveError::LimitExceeded(format!(
            "the archive would exceed the configured limit of {maximum} entries"
        )));
    }
    Ok(())
}

fn input_error(source: &Path, error: &io::Error) -> ArchiveError {
    ArchiveError::InputUnavailable {
        path: source.to_string_lossy().into_owned(),
        reason: if error.kind() == io::ErrorKind::NotFound {
            "does not exist".into()
        } else {
            format!("could not be read: {error}")
        },
    }
}

fn input_item_limit() -> ArchiveError {
    ArchiveError::LimitExceeded("number of files and folders to add".into())
}

fn directory_read_error(folder: &Path, error: io::Error) -> ArchiveError {
    ArchiveError::InputUnavailable {
        path: folder.to_string_lossy().into_owned(),
        reason: error.to_string(),
    }
}

fn collect_children(
    folder: &Path,
    mut entries: impl Iterator<Item = io::Result<(OsString, PathBuf)>>,
    remaining: usize,
    cancel: &CancellationToken,
    spill: bool,
) -> Result<wide::Children, ArchiveError> {
    let mut children = wide::Collector::new(spill);
    let mut left = remaining;
    loop {
        cancel.check()?;
        let entry = entries.next();
        cancel.check()?;
        let Some(entry) = entry else { break };
        left = left.checked_sub(1).ok_or_else(input_item_limit)?;
        children.push(
            entry.map_err(|error| directory_read_error(folder, error))?,
            cancel,
        )?;
    }
    children.finish(cancel)
}

fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

fn folder_prefix(folder: &str) -> String {
    if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    }
}

/// Names that differ only in Unicode form name the same item: macOS file
/// systems may return the decomposed form of a name the archive stores
/// composed, or the other way round.
fn same_spelling(archive: &str, disk: &str) -> bool {
    archive == disk || archive.nfc().eq(disk.nfc())
}

fn staged_time(time: Option<SystemTime>) -> ModifiedTime {
    ModifiedTime {
        utc_seconds: time.and_then(unix_seconds),
        dos_seconds: None,
    }
}

/// An archive time in seconds since the Unix epoch: the UTC time if the
/// archive records one, otherwise the MS-DOS fields read in `zone`, as zip
/// tools read them.
pub(super) fn archive_seconds(time: ModifiedTime, zone: &TimeZone) -> Option<i64> {
    if let Some(seconds) = time.utc_seconds {
        return Some(seconds);
    }
    let civil = TimeZone::UTC.to_datetime(Timestamp::from_second(time.dos_seconds?).ok()?);
    zone.to_ambiguous_timestamp(civil)
        .compatible()
        .ok()
        .map(Timestamp::as_second)
}

#[derive(Clone)]
struct Existing {
    /// The path as the archive spells it, without a trailing `/`.
    spelling: String,
    multiple_spellings: bool,
    kind: ExistingKind,
}

#[derive(Clone)]
enum ExistingKind {
    Folder {
        record: Option<ArchiveItem>,
    },
    File {
        item: ArchiveItem,
        size: u64,
        time: ModifiedTime,
        problem: Option<InputSkip>,
    },
}

/// The document's paths and their parent folders, by portable key.
#[derive(Default)]
struct Index(BTreeMap<String, Existing>);

impl Index {
    fn build(
        snapshot: &ArchiveSnapshot,
        edits: ArchiveEdits<'_>,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let mut index = Self::default();
        for entry in &snapshot.entries {
            cancel.check()?;
            if edits.removed.contains(&entry.id) {
                continue;
            }
            let name = effective_name(entry, &edits);
            let path = name.strip_suffix('/').unwrap_or(name);
            if path.is_empty() {
                continue;
            }
            let item = ArchiveItem::Entry(entry.id);
            let kind = if entry.is_directory {
                ExistingKind::Folder { record: Some(item) }
            } else {
                let named =
                    edits.renamed.contains_key(&entry.id) || edits.utf8.contains_key(&entry.id);
                let problem = if entry.kind != EntryKind::File {
                    Some(InputSkip::NotAFile)
                } else if entry.encrypted && !rewrites_encrypted(snapshot) {
                    Some(InputSkip::Encrypted)
                } else if !named && entry.name.state != NameState::Resolved {
                    Some(InputSkip::NameUndecided)
                } else {
                    None
                };
                let (size, time) = match edits.files.replaced.get(&entry.id) {
                    Some(input) => (input.size, staged_time(input.modified)),
                    None => (entry.size, entry.modified_time),
                };
                ExistingKind::File {
                    item,
                    size,
                    time,
                    problem,
                }
            };
            index.insert(path, kind);
        }
        for folder in edits.new_folders {
            index.insert(
                folder.strip_suffix('/').unwrap_or(folder),
                ExistingKind::Folder {
                    record: Some(ArchiveItem::NewFolder(folder.clone())),
                },
            );
        }
        for (path, &id) in &edits.files.copied {
            cancel.check()?;
            let entry = snapshot.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
            let item = ArchiveItem::Copied(path.clone());
            let kind = if entry.is_directory {
                ExistingKind::Folder { record: Some(item) }
            } else {
                ExistingKind::File {
                    item,
                    size: entry.size,
                    time: entry.modified_time,
                    problem: None,
                }
            };
            index.insert(path.strip_suffix('/').unwrap_or(path), kind);
        }
        for (path, input) in &edits.files.added {
            cancel.check()?;
            let item = ArchiveItem::Added(path.clone());
            let kind = if input.directory {
                ExistingKind::Folder { record: Some(item) }
            } else {
                ExistingKind::File {
                    item,
                    size: input.size,
                    time: staged_time(input.modified),
                    problem: None,
                }
            };
            index.insert(path.strip_suffix('/').unwrap_or(path), kind);
        }
        Ok(index)
    }

    fn insert(&mut self, path: &str, kind: ExistingKind) {
        for (prefix, leaf) in prefixes(path) {
            let kind = if leaf {
                kind.clone()
            } else {
                ExistingKind::Folder { record: None }
            };
            match self.0.entry(portable_collision_key(prefix)) {
                Entry::Vacant(slot) => {
                    slot.insert(Existing {
                        spelling: prefix.to_owned(),
                        multiple_spellings: false,
                        kind,
                    });
                }
                Entry::Occupied(mut found) => {
                    let existing = found.get_mut();
                    existing.multiple_spellings |= existing.spelling != prefix;
                    match (&mut existing.kind, kind) {
                        (ExistingKind::Folder { record }, ExistingKind::Folder { record: new }) => {
                            if record.is_none() {
                                *record = new;
                            }
                        }
                        (ExistingKind::File { problem, .. }, _) => {
                            *problem = Some(InputSkip::ArchiveDuplicate);
                        }
                        (
                            existing @ ExistingKind::Folder { .. },
                            ExistingKind::File {
                                item, size, time, ..
                            },
                        ) => {
                            *existing = ExistingKind::File {
                                item,
                                size,
                                time,
                                problem: Some(InputSkip::ArchiveDuplicate),
                            };
                        }
                    }
                }
            }
        }
    }

    fn get(&self, path: &str) -> Option<&Existing> {
        self.0.get(&portable_collision_key(path))
    }
}

struct Planner<'a> {
    index: Index,
    mode: UpdateMode,
    zone: &'a TimeZone,
    limits: &'a InputLimits,
    path_limits: ExtractionLimits,
    cancel: &'a CancellationToken,
    visited: usize,
    spill_children: bool,
    accept: Option<&'a mut dyn FnMut(PlannedInput) -> Result<(), ArchiveError>>,
    items: Vec<PlannedInput>,
    /// Portable keys of every disk item the scan found, planned or skipped.
    found: BTreeSet<String>,
    /// Portable keys of the folders whose contents the scan read.
    read: BTreeSet<String>,
    /// Skip a folder without reading it, for an output that holds one file.
    files_only: bool,
    /// Store symbolic links as links, for a new archive. An edit leaves
    /// them out: ArcForge adds links only when it creates an archive.
    store_links: bool,
    filter: Option<&'a InputFilter>,
    /// The selected files and folders, for the filter.
    roots: Vec<PathBuf>,
    /// The names of sources that come from another archive and have another
    /// name on the disk, and the names that this archive can store.
    names: Option<(&'a InputNames, StoredNames)>,
    /// The log for the inputs of a new archive.
    live: Option<Live>,
    /// Plan a new archive, which gets every name that the disk has. An
    /// archive that exists gets no second name for what macOS and Windows
    /// take for one file.
    creating: bool,
    /// What is special about the name of the item that is planned next.
    naming: Naming,
    /// The folders whose path is not UTF-8, by their path in the plan.
    raw_folders: BTreeMap<String, Vec<u8>>,
}

impl<'a> Planner<'a> {
    fn new(
        index: Index,
        mode: UpdateMode,
        zone: &'a TimeZone,
        limits: &'a InputLimits,
        cancel: &'a CancellationToken,
    ) -> Self {
        Self {
            index,
            mode,
            zone,
            limits,
            path_limits: ExtractionLimits::default(),
            cancel,
            visited: 0,
            spill_children: false,
            accept: None,
            items: Vec::new(),
            found: BTreeSet::new(),
            read: BTreeSet::new(),
            files_only: false,
            store_links: false,
            filter: None,
            roots: Vec::new(),
            names: None,
            live: None,
            creating: false,
            naming: Naming::PLAIN,
            raw_folders: BTreeMap::new(),
        }
    }

    /// `input`, with the log of a new archive and the bytes of its path.
    fn watched(&self, input: StagedInput) -> StagedInput {
        StagedInput {
            live: self.live.clone(),
            raw_path: self.naming.raw.as_deref().map(|raw| {
                let slash: &[u8] = if input.directory { b"/" } else { b"" };
                [raw, slash].concat().into()
            }),
            ..input
        }
    }

    fn finish(
        mut self,
        destination: String,
        metadata_policy: Option<MetadataPolicy>,
    ) -> Result<InputPlan, ArchiveError> {
        if let Some(filter) = self.filter {
            let synchronized =
                (self.mode == UpdateMode::Synchronize).then(|| folder_prefix(&destination));
            filter.apply(
                &mut self.items,
                &self.roots,
                synchronized.as_deref(),
                self.cancel,
            )?;
        }
        self.mark_dangling_links();
        // An implicit destination folder is created only for an actual edit.
        let holds_change = self.items.iter().any(|item| match item.action {
            InputAction::Add | InputAction::Replace { .. } => item.source.is_some(),
            InputAction::Delete { .. } => true,
            _ => false,
        });
        if !holds_change {
            self.items
                .retain(|item| item.source.is_some() || !matches!(item.action, InputAction::Add));
        }
        self.items
            .iter()
            .filter(|item| item.staged.as_ref().is_some_and(|input| !input.directory))
            .try_fold(0_u64, |bytes, item| {
                bytes
                    .checked_add(item.size)
                    .filter(|&total| total <= self.limits.max_total_bytes)
                    .ok_or_else(|| {
                        ArchiveError::LimitExceeded("total size of the files to add".into())
                    })
            })?;
        Ok(InputPlan {
            mode: self.mode,
            scope: (self.mode == UpdateMode::Synchronize).then(|| folder_prefix(&destination)),
            destination,
            items: self.items,
            metadata_policy,
        })
    }

    fn read_children(
        &self,
        folder: &Path,
        location: DiskLocation<'_>,
        expected: &Metadata,
    ) -> Result<DiskFolder, ArchiveError> {
        self.cancel.check()?;
        let directory = location
            .open_directory(folder)
            .map_err(|error| directory_read_error(folder, error))?;
        let (opened, stamp) =
            directory_stamp(&directory).map_err(|error| directory_read_error(folder, error))?;
        if !matches_observation(expected, &opened, stamp) {
            return Err(disk_folder_changed(folder));
        }
        let entries = directory
            .entries()
            .map_err(|error| directory_read_error(folder, error))?
            .map(|entry| {
                entry.map(|entry| {
                    let name = entry.file_name();
                    let path = folder.join(&name);
                    (name, path)
                })
            });
        let children = collect_children(
            folder,
            entries,
            self.limits.max_items - self.visited,
            self.cancel,
            self.spill_children,
        )?;
        verify_disk_folder_path(folder, location, expected, stamp)?;
        Ok(DiskFolder {
            directory,
            children,
            stamp,
        })
    }

    /// The destination as the archive spells it. Folders on its path that
    /// do not exist are planned as new folders.
    fn destination(&mut self, requested: &str) -> Result<String, ArchiveError> {
        let requested = requested.strip_suffix('/').unwrap_or(requested);
        if requested.is_empty() {
            return Ok(String::new());
        }
        if requested.starts_with('/') || requested.contains("//") {
            return Err(ArchiveError::Unsupported(
                "enter the destination as a folder path inside the archive".into(),
            ));
        }
        let unusable = |error| {
            ArchiveError::Unsupported(format!(
                "the destination {requested} cannot be used: {}",
                path_reason(error)
            ))
        };
        validate_archive_path(0, requested, &self.path_limits).map_err(unusable)?;
        let mut resolved = String::new();
        let mut creating = false;
        for component in requested.split('/') {
            let candidate = join(&resolved, component);
            match self.index.get(&candidate).filter(|_| !creating) {
                Some(existing) if existing.multiple_spellings => {
                    return Err(ArchiveError::Unsupported(format!(
                        "the archive has several spellings of the folder {candidate}"
                    )));
                }
                Some(existing) if !same_spelling(&existing.spelling, &candidate) => {
                    return Err(ArchiveError::Unsupported(format!(
                        "the archive spells this folder {}",
                        existing.spelling
                    )));
                }
                Some(Existing {
                    kind: ExistingKind::File { .. },
                    spelling,
                    ..
                }) => {
                    return Err(ArchiveError::Unsupported(format!(
                        "{spelling} is a file in the archive, not a folder"
                    )));
                }
                Some(existing) => resolved = existing.spelling.clone(),
                None => {
                    // The name of a new folder is typed and must fit every
                    // system.
                    validate_portable_path(0, component, &self.path_limits).map_err(unusable)?;
                    creating = true;
                    resolved = candidate;
                    if self.mode != UpdateMode::Freshen {
                        self.items.push(PlannedInput {
                            path: format!("{resolved}/"),
                            source: None,
                            directory: true,
                            size: 0,
                            action: InputAction::Add,
                            replacement_metadata: None,
                            link: None,
                            is_link: false,
                            naming: Naming::PLAIN,
                            staged: None,
                            modified: ModifiedTime::default(),
                        });
                    }
                }
            }
        }
        Ok(resolved)
    }

    fn emit(&mut self) -> Result<(), ArchiveError> {
        if let Some(accept) = &mut self.accept {
            for item in self.items.drain(..) {
                accept(item)?;
            }
        }
        Ok(())
    }

    fn visit_children(
        &mut self,
        parent: &str,
        folder: &Path,
        children: wide::Children,
        directory: &Dir,
    ) -> Result<(), ArchiveError> {
        match children {
            wide::Children::Listed(children) => self.visit(parent, children, Some(directory)),
            wide::Children::Wide(rows, count) => {
                // read_children limited the entire sibling set to the
                // remaining item budget before we enter any subfolder.
                self.visited += count;
                for child in rows.rows()? {
                    self.cancel.check()?;
                    let child = child?;
                    let source = folder.join(&child.name);
                    let location = DiskLocation::at(Some(directory), &child.name);
                    let (path, skip) = match child.name.to_str() {
                        Some(name) => (
                            join(parent, &stored_text(name)),
                            child.duplicate.then_some(InputSkip::Duplicate),
                        ),
                        // Such a name cannot be compared with all others here.
                        None => match raw_name(&child.name) {
                            Some(raw) => (join(parent, &readable(raw, &BTreeSet::new())), None),
                            None => (
                                join(parent, &child.name.to_string_lossy()),
                                Some(InputSkip::NameNotUnicode),
                            ),
                        },
                    };
                    let same_as = child.same_as.map(|name| {
                        let name = name.to_string_lossy();
                        join(parent, &stored_text(&name))
                    });
                    self.name_next(parent, &path, &child.name, same_as);
                    self.visit_named(path, source, location, skip)?;
                }
                Ok(())
            }
        }
    }

    /// Plan the disk items `children` as the contents of the archive folder
    /// `parent`, which is empty for the root.
    fn visit(
        &mut self,
        parent: &str,
        children: Vec<(OsString, PathBuf)>,
        directory: Option<&Dir>,
    ) -> Result<(), ArchiveError> {
        let mut named = Vec::with_capacity(children.len());
        let mut raw = Vec::new();
        for (name, source) in children {
            self.cancel.check()?;
            self.visited += 1;
            if self.visited > self.limits.max_items {
                return Err(input_item_limit());
            }
            match name.to_str() {
                Some(utf8) => named.push((join(parent, &stored_text(utf8)), name, source)),
                None if self.creating && raw_name(&name).is_some() => {
                    raw.push((name, source));
                }
                None => {
                    let path = join(parent, &name.to_string_lossy());
                    let is_folder = DiskLocation::at(directory, &name)
                        .metadata(&source)
                        .is_ok_and(|metadata| metadata.is_dir());
                    self.skip(path, source, is_folder, InputSkip::NameNotUnicode);
                    self.emit()?;
                }
            }
        }
        self.restore_names(parent, &mut named);
        if !raw.is_empty() {
            let leaf = |path: &str| path[path.rfind('/').map_or(0, |at| at + 1)..].to_owned();
            let mut taken: BTreeSet<String> = named
                .iter()
                .map(|(path, _, _)| portable_collision_key(&leaf(path)))
                .collect();
            for (name, source) in raw {
                let shown = readable(raw_name(&name).unwrap_or_default(), &taken);
                taken.insert(portable_collision_key(&shown));
                named.push((join(parent, &shown), name, source));
            }
        }
        // Two disk items with one archive name both stay out, whatever
        // order the file system lists them in. In a new archive names that
        // differ only in case are two names.
        let mut uses = BTreeMap::<String, (usize, String)>::new();
        let mut exact = BTreeMap::<&str, usize>::new();
        for (path, _, _) in &named {
            let first = uses
                .entry(portable_collision_key(path))
                .or_insert_with(|| (0, path.clone()));
            first.0 += 1;
            if self.creating {
                *exact.entry(path).or_default() += 1;
            }
        }
        let twice: BTreeSet<String> = exact
            .into_iter()
            .filter(|&(_, count)| count > 1)
            .map(|(path, _)| path.to_owned())
            .collect();
        for (path, name, source) in named {
            let location = DiskLocation::at(directory, &name);
            let key = portable_collision_key(&path);
            let (count, first) = &uses[&key];
            let duplicate = if self.creating {
                twice.contains(&path)
            } else {
                *count > 1
            };
            let same_as = (self.creating && *count > 1 && *first != path).then(|| first.clone());
            if self.mode == UpdateMode::Synchronize {
                self.found.insert(key);
            }
            self.name_next(parent, &path, &name, same_as);
            self.visit_named(
                path,
                source,
                location,
                duplicate.then_some(InputSkip::Duplicate),
            )?;
        }
        Ok(())
    }

    /// Note what is special about the name of the disk item `name`, which is
    /// planned next as `path` in `parent`.
    fn name_next(&mut self, parent: &str, path: &str, name: &OsStr, same_as: Option<String>) {
        let text = name.to_str();
        let raw = match (raw_name(name), self.raw_folders.get(parent)) {
            _ if !self.creating => None,
            (None, _) => None,
            (Some(_), None) if text.is_some() => None,
            (Some(name), above) => {
                let mut raw = above.map_or_else(|| parent.as_bytes().to_vec(), Vec::clone);
                if !raw.is_empty() {
                    raw.push(b'/');
                }
                raw.extend_from_slice(name);
                Some(raw)
            }
        };
        self.naming = Naming {
            same_as,
            composed: text.is_some_and(|text| !text.is_ascii() && !path.ends_with(text)),
            raw,
        };
    }

    /// Give the disk items `named` in `parent` the names they have in the
    /// archive that they come from.
    fn restore_names(&self, parent: &str, named: &mut [(String, OsString, PathBuf)]) {
        let Some((names, stored)) = self.names else {
            return;
        };
        let restored: Vec<Option<String>> = named
            .iter()
            .map(|(_, _, source)| {
                let name = names.get(source)?;
                let path = join(parent, name);
                let usable = !name.contains('/')
                    && validate_archive_path(0, &path, &self.path_limits).is_ok()
                    && stored.problem(&path).is_none();
                usable.then_some(path)
            })
            .collect();
        let mut uses = BTreeMap::<String, usize>::new();
        for (restored, (path, _, _)) in restored.iter().zip(&*named) {
            let path = restored.as_ref().unwrap_or(path);
            *uses.entry(portable_collision_key(path)).or_default() += 1;
        }
        for (restored, (path, _, _)) in restored.into_iter().zip(named) {
            if let Some(restored) = restored
                && uses[&portable_collision_key(&restored)] == 1
            {
                *path = restored;
            }
        }
    }

    /// Check `path` of a disk item. The name of one that comes from another
    /// archive only has to fit into this one.
    fn check_path(&self, path: &str) -> Result<(), ArchiveError> {
        if self.names.is_some() {
            validate_archive_path(0, path, &self.path_limits)
        } else {
            validate_local_path(0, path, &self.path_limits)
        }
    }

    fn visit_named(
        &mut self,
        path: String,
        source: PathBuf,
        location: DiskLocation<'_>,
        skip: Option<InputSkip>,
    ) -> Result<(), ArchiveError> {
        if let Some(reason) = skip {
            let is_folder = location
                .metadata(&source)
                .is_ok_and(|metadata| metadata.is_dir());
            self.skip(path, source, is_folder, reason);
        } else {
            self.visit_one(path, source, location)?;
        }
        self.emit()
    }

    fn visit_one(
        &mut self,
        path: String,
        source: PathBuf,
        location: DiskLocation<'_>,
    ) -> Result<(), ArchiveError> {
        let metadata = match location.settled_metadata(&source) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.skip(path, source, false, InputSkip::Missing);
                return Ok(());
            }
            Err(error) => {
                let reason = error.to_string();
                self.skip(path, source, false, InputSkip::Unreadable { reason });
                return Ok(());
            }
        };
        let file_type = metadata.file_type();
        if file_type.is_symlink() {
            if self.store_links {
                self.visit_link(path, source, location, &metadata);
            } else {
                self.skip_link(path, source, &metadata, InputSkip::Link);
            }
            return Ok(());
        }
        if let Err(error) = self.check_path(&path) {
            let reason = path_reason(error);
            self.skip_with(path, source, &metadata, InputSkip::NotPortable { reason });
            return Ok(());
        }
        if file_type.is_dir() && self.files_only {
            self.skip_with(path, source, &metadata, InputSkip::FolderInStream);
            Ok(())
        } else if file_type.is_dir() {
            self.visit_folder(path, source, location, &metadata)
        } else if file_type.is_file() {
            self.visit_file(path, source, location, &metadata);
            Ok(())
        } else {
            self.skip(path, source, false, InputSkip::Special);
            Ok(())
        }
    }

    fn visit_folder(
        &mut self,
        path: String,
        source: PathBuf,
        location: DiskLocation<'_>,
        metadata: &Metadata,
    ) -> Result<(), ArchiveError> {
        let (path, action) = match self.index.get(&path) {
            None if self.mode == UpdateMode::Freshen => {
                self.skip_with(path, source, metadata, InputSkip::NotInArchive);
                return Ok(());
            }
            None => (path, InputAction::Add),
            Some(existing) if existing.multiple_spellings => {
                self.skip_with(path, source, metadata, InputSkip::AmbiguousFolder);
                return Ok(());
            }
            Some(existing) if !same_spelling(&existing.spelling, &path) => {
                let existing = existing.spelling.clone();
                self.skip_with(
                    path,
                    source,
                    metadata,
                    InputSkip::DifferentSpelling { existing },
                );
                return Ok(());
            }
            Some(Existing {
                kind: ExistingKind::File { .. },
                ..
            }) => {
                self.skip_with(path, source, metadata, InputSkip::NotAFolder);
                return Ok(());
            }
            Some(existing) => (existing.spelling.clone(), InputAction::Merge),
        };
        let folder = match self.read_children(&source, location, metadata) {
            Ok(folder) => folder,
            Err(ArchiveError::InputUnavailable { reason, .. }) => {
                self.skip_with(path, source, metadata, InputSkip::Unreadable { reason });
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if self.mode == UpdateMode::Synchronize {
            self.read.insert(portable_collision_key(&path));
        }
        let staged = (action == InputAction::Add).then(|| {
            let input = StagedInput::new(source.clone(), metadata, self.zone, folder.stamp);
            self.watched(input)
        });
        if let Some(raw) = &self.naming.raw {
            self.raw_folders.insert(path.clone(), raw.clone());
        }
        self.items.push(PlannedInput {
            path: format!("{path}/"),
            source: Some(source.clone()),
            directory: true,
            size: 0,
            action,
            replacement_metadata: None,
            link: None,
            is_link: false,
            naming: std::mem::take(&mut self.naming),
            staged,
            modified: staged_time(modified_time(metadata)),
        });
        self.emit()?;
        self.visit_children(&path, &source, folder.children, &folder.directory)?;
        verify_disk_folder_path(&source, location, metadata, folder.stamp)
    }

    fn visit_file(
        &mut self,
        path: String,
        source: PathBuf,
        location: DiskLocation<'_>,
        metadata: &Metadata,
    ) {
        #[cfg(not(any(unix, windows)))]
        let _ = location;
        let limit = self.limits.max_file_bytes;
        if metadata.len() > limit {
            self.skip_with(path, source, metadata, InputSkip::TooLarge { limit });
            return;
        }
        let (path, action) = match self.index.get(&path) {
            None if self.mode == UpdateMode::Freshen => {
                self.skip_with(path, source, metadata, InputSkip::NotInArchive);
                return;
            }
            None => (path, InputAction::Add),
            Some(existing) if !same_spelling(&existing.spelling, &path) => {
                let existing = existing.spelling.clone();
                self.skip_with(
                    path,
                    source,
                    metadata,
                    InputSkip::DifferentSpelling { existing },
                );
                return;
            }
            Some(Existing {
                kind: ExistingKind::Folder { .. },
                ..
            }) => {
                self.skip_with(path, source, metadata, InputSkip::FolderInTheWay);
                return;
            }
            Some(Existing {
                spelling,
                kind:
                    ExistingKind::File {
                        item,
                        size,
                        time,
                        problem,
                    },
                ..
            }) => {
                if let Some(problem) = problem.clone() {
                    self.skip_with(path, source, metadata, problem);
                    return;
                }
                let action = match self.keep_reason(*time, *size, metadata) {
                    Some(reason) => InputAction::Keep { reason },
                    None => InputAction::Replace { item: item.clone() },
                };
                (spelling.clone(), action)
            }
        };
        let staged = if matches!(action, InputAction::Add | InputAction::Replace { .. }) {
            #[cfg(windows)]
            let stamp = match location.file_stamp(&source, metadata) {
                Ok(stamp) => stamp,
                Err(error) => {
                    self.skip_with(
                        path,
                        source,
                        metadata,
                        InputSkip::Unreadable {
                            reason: error.to_string(),
                        },
                    );
                    return;
                }
            };
            #[cfg(unix)]
            if let Err(error) = location.check_readable(&source) {
                let reason = error.to_string();
                self.skip_with(path, source, metadata, InputSkip::Unreadable { reason });
                return;
            }
            #[cfg(not(windows))]
            let stamp = InputStamp::from_stat(metadata);
            let input = StagedInput::new(source.clone(), metadata, self.zone, stamp);
            Some(self.watched(input))
        } else {
            None
        };
        self.items.push(PlannedInput {
            path,
            source: Some(source),
            directory: false,
            size: metadata.len(),
            action,
            replacement_metadata: None,
            link: None,
            is_link: false,
            naming: std::mem::take(&mut self.naming),
            staged,
            modified: staged_time(modified_time(metadata)),
        });
    }

    /// Plan a symbolic link as a link. Its target is read without following
    /// it, through the folder already opened for the walk; nothing it points
    /// to is read, so a link to a folder is not descended into and a loop
    /// cannot form. A target that leads out of the archive is stored as tar
    /// stores it, with a warning.
    fn visit_link(
        &mut self,
        path: String,
        source: PathBuf,
        location: DiskLocation<'_>,
        metadata: &Metadata,
    ) {
        if let Err(error) = self.check_path(&path) {
            let reason = path_reason(error);
            self.skip_link(path, source, metadata, InputSkip::NotPortable { reason });
            return;
        }
        let (target, stamp) = match location.read_link(&source, metadata) {
            Ok(DiskLink::Symbolic(target, stamp)) => (target, stamp),
            Ok(DiskLink::OtherReparsePoint) => {
                self.skip_link(path, source, metadata, InputSkip::ReparsePoint);
                return;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.skip_link(path, source, metadata, InputSkip::Missing);
                return;
            }
            Err(error) => {
                let reason = error.to_string();
                self.skip_link(path, source, metadata, InputSkip::Unreadable { reason });
                return;
            }
        };
        let depth = path.matches('/').count();
        let checked = link_text(&target).and_then(|text| {
            link_warning(&text, depth, self.path_limits.max_path_bytes)
                .map(|warning| (text, warning))
        });
        let (text, warning) = match checked {
            Ok(checked) => checked,
            Err(reason) => {
                self.skip_link(path, source, metadata, InputSkip::LinkTarget { reason });
                return;
            }
        };
        let input =
            StagedInput::symbolic_link(source.clone(), metadata, self.zone, stamp, text.clone());
        self.items.push(PlannedInput {
            path,
            source: Some(source),
            directory: false,
            size: 0,
            action: InputAction::Add,
            replacement_metadata: None,
            link: Some(PlannedLink {
                target: text,
                warning,
            }),
            is_link: true,
            naming: std::mem::take(&mut self.naming),
            staged: Some(self.watched(input)),
            modified: staged_time(modified_time(metadata)),
        });
    }

    fn skip_link(&mut self, path: String, source: PathBuf, metadata: &Metadata, reason: InputSkip) {
        self.items.push(PlannedInput {
            path,
            source: Some(source),
            directory: false,
            size: 0,
            action: InputAction::Skip { reason },
            replacement_metadata: None,
            link: None,
            is_link: true,
            naming: Naming::PLAIN,
            staged: None,
            modified: staged_time(modified_time(metadata)),
        });
    }

    /// Warn about each stored link whose target stays inside the archive
    /// but names nothing it gets: a dangling link, or one whose target is
    /// left out. Only the plan is consulted; nothing on disk is followed.
    fn mark_dangling_links(&mut self) {
        let unchecked = |item: &PlannedInput| {
            item.action == InputAction::Add
                && item
                    .link
                    .as_ref()
                    .is_some_and(|link| link.warning.is_none())
        };
        if !self.items.iter().any(unchecked) {
            return;
        }
        let written: BTreeSet<String> = self
            .items
            .iter()
            .filter(|item| {
                matches!(
                    item.action,
                    InputAction::Add | InputAction::Replace { .. } | InputAction::Merge
                )
            })
            .map(|item| item.path.trim_end_matches('/').to_owned())
            .collect();
        let max_bytes = self.path_limits.max_path_bytes;
        for item in &mut self.items {
            if !unchecked(item) {
                continue;
            }
            let parent = item.path.rsplit_once('/').map_or("", |(parent, _)| parent);
            let depth = item.path.matches('/').count();
            let Some(link) = &mut item.link else {
                continue;
            };
            if let Ok(target) = LinkTarget::check(&link.target, depth, max_bytes) {
                let resolved = target.resolve(parent);
                if !resolved.is_empty()
                    && !written.contains(&resolved)
                    && self.index.get(&resolved).is_none()
                {
                    link.warning = Some(LinkWarning::NotInArchive);
                }
            }
        }
    }

    /// Why the archive's copy stays, or `None` to replace it.
    fn keep_reason(&self, time: ModifiedTime, size: u64, input: &Metadata) -> Option<KeepReason> {
        match self.mode {
            UpdateMode::AddReplace => None,
            // An MS-DOS time has no zone, so an archive copy made elsewhere
            // within a day of the disk time is kept rather than replaced by
            // what may be an older file, as extraction's Keep Newer does.
            UpdateMode::UpdateNewer | UpdateMode::Freshen => {
                match disk_is_newer(time, modified_time(input)) {
                    Some(true) => None,
                    Some(false) => Some(KeepReason::NotNewer),
                    None => Some(KeepReason::TimeUnknown),
                }
            }
            // Equal size and time in the local reading mark a copy this
            // system wrote; a misreading only rewrites an unchanged file.
            UpdateMode::Synchronize => match (
                modified_time(input).and_then(unix_seconds),
                archive_seconds(time, self.zone),
            ) {
                (Some(disk), Some(archive))
                    if size == input.len() && (disk - archive).abs() <= TIME_PRECISION =>
                {
                    Some(KeepReason::Unchanged)
                }
                _ => None,
            },
        }
    }

    /// Synchronize: plan the deletion of every document item inside
    /// `folder` that the disk folder does not have. An item whose folder on
    /// disk was not read stays.
    fn delete_missing(
        &mut self,
        snapshot: &ArchiveSnapshot,
        edits: ArchiveEdits<'_>,
        folder: &str,
    ) -> Result<(), ArchiveError> {
        let depth = if folder.is_empty() {
            0
        } else {
            folder.split('/').count()
        };
        let scope = folder_prefix(folder);
        let mut planned = Vec::new();
        let mut consider = |path: &str,
                            directory: bool,
                            (size, modified): (u64, ModifiedTime),
                            item: ArchiveItem| {
            let trimmed = path.strip_suffix('/').unwrap_or(path);
            if !trimmed.starts_with(&scope) || trimmed.len() == scope.len() {
                return;
            }
            let mut parent = folder;
            for (prefix, _) in prefixes(trimmed).skip(depth) {
                if self.found.contains(&portable_collision_key(prefix)) {
                    parent = prefix;
                    continue;
                }
                let action = if self.read.contains(&portable_collision_key(parent)) {
                    InputAction::Delete { item }
                } else {
                    InputAction::Keep {
                        reason: KeepReason::NotCompared,
                    }
                };
                planned.push(PlannedInput {
                    path: path.to_owned(),
                    source: None,
                    directory,
                    size,
                    action,
                    replacement_metadata: None,
                    link: None,
                    is_link: false,
                    naming: Naming::PLAIN,
                    staged: None,
                    modified,
                });
                return;
            }
        };
        for entry in &snapshot.entries {
            self.cancel.check()?;
            if edits.removed.contains(&entry.id) {
                continue;
            }
            let content = match edits.files.replaced.get(&entry.id) {
                Some(input) => (input.size, input.modified_time()),
                None => (entry.size, entry.modified_time),
            };
            consider(
                effective_name(entry, &edits),
                entry.is_directory,
                content,
                ArchiveItem::Entry(entry.id),
            );
        }
        for path in edits.new_folders {
            consider(
                path,
                true,
                (0, ModifiedTime::default()),
                ArchiveItem::NewFolder(path.clone()),
            );
        }
        for (path, input) in &edits.files.added {
            consider(
                path,
                input.directory,
                (input.size, input.modified_time()),
                ArchiveItem::Added(path.clone()),
            );
        }
        for (path, &id) in &edits.files.copied {
            self.cancel.check()?;
            let entry = snapshot.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
            consider(
                path,
                entry.is_directory,
                (entry.size, entry.modified_time),
                ArchiveItem::Copied(path.clone()),
            );
        }
        planned.sort_by(|a, b| a.path.cmp(&b.path));
        self.items.extend(planned);
        Ok(())
    }

    fn skip(&mut self, path: String, source: PathBuf, directory: bool, reason: InputSkip) {
        self.items.push(PlannedInput {
            path: if directory { format!("{path}/") } else { path },
            source: Some(source),
            directory,
            size: 0,
            action: InputAction::Skip { reason },
            replacement_metadata: None,
            link: None,
            is_link: false,
            naming: Naming::PLAIN,
            staged: None,
            modified: ModifiedTime::default(),
        });
    }

    fn skip_with(&mut self, path: String, source: PathBuf, metadata: &Metadata, reason: InputSkip) {
        let directory = metadata.is_dir();
        self.items.push(PlannedInput {
            path: if directory { format!("{path}/") } else { path },
            source: Some(source),
            directory,
            size: if directory { 0 } else { metadata.len() },
            action: InputAction::Skip { reason },
            replacement_metadata: None,
            link: None,
            is_link: false,
            naming: Naming::PLAIN,
            staged: None,
            modified: staged_time(modified_time(metadata)),
        });
    }
}

fn path_reason(error: ArchiveError) -> String {
    match error {
        ArchiveError::UnsafeEntryPath { reason, .. } => reason,
        other => other.to_string(),
    }
}

#[cfg(test)]
mod child_scan_tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn directory_budget_stops_enumeration_at_the_first_extra_entry() {
        let reads = Cell::new(0);
        let entries = std::iter::from_fn(|| {
            let next = reads.get() + 1;
            assert!(next <= 3, "enumeration ran past its remaining budget");
            reads.set(next);
            Some(Ok((OsString::from("item"), PathBuf::from("item"))))
        });
        let result = collect_children(Path::new("."), entries, 2, &CancellationToken::new(), true);
        assert!(matches!(result, Err(ArchiveError::LimitExceeded(_))));
        assert_eq!(reads.get(), 3);
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn enumerated_children_stay_bound_to_the_open_directory() {
        struct Scratch(PathBuf);

        impl Drop for Scratch {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let root =
            std::env::temp_dir().join(format!("arcforge-relative-review-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let scratch = Scratch(root);
        let selected = scratch.0.join("selected");
        fs::create_dir(&selected).unwrap();
        fs::write(selected.join("notes.txt"), b"reviewed file").unwrap();
        let limits = InputLimits::default();
        let cancel = CancellationToken::new();
        let zone = TimeZone::UTC;
        let mut planner = Planner::new(
            Index::default(),
            UpdateMode::AddReplace,
            &zone,
            &limits,
            &cancel,
        );

        let location = DiskLocation::Ambient;
        let metadata = location.metadata(&selected).unwrap();
        let folder = planner
            .read_children(&selected, location, &metadata)
            .unwrap();
        #[cfg(unix)]
        let projected = {
            fs::rename(&selected, scratch.0.join("moved")).unwrap();
            selected.clone()
        };
        // A held Windows directory prevents renaming. Supply an absent
        // display/Save path so any ambient probe still fails the test.
        #[cfg(windows)]
        let projected = scratch.0.join("absent");

        assert!(!projected.exists());
        let super::wide::Children::Listed(listed) = folder.children else {
            panic!("a reviewed directory spilled")
        };
        let children = listed
            .into_iter()
            .map(|(name, _)| {
                let path = projected.join(&name);
                (name, path)
            })
            .collect();
        planner
            .visit("", children, Some(&folder.directory))
            .unwrap();
        #[cfg(unix)]
        {
            assert!(matches!(
                verify_disk_folder_path(&selected, location, &metadata, folder.stamp),
                Err(ArchiveError::InputUnavailable { .. })
            ));
            fs::rename(scratch.0.join("moved"), &selected).unwrap();
        }
        verify_disk_folder_path(&selected, location, &metadata, folder.stamp).unwrap();
        let plan = planner.finish(String::new(), None).unwrap();
        assert_eq!(plan.summary().added, 1);
        let item = &plan.items[0];
        assert_eq!(item.path, "notes.txt");
        assert_eq!(
            item.source.as_deref(),
            Some(projected.join("notes.txt").as_path())
        );
        assert_eq!(item.size, b"reviewed file".len() as u64);
    }

    #[test]
    fn canceled_directory_scan_does_not_consume_entries() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let entries = std::iter::from_fn(|| panic!("a canceled scan read its input"));
        let result = collect_children(Path::new("."), entries, 2, &cancel, true);
        assert!(matches!(result, Err(ArchiveError::Cancelled)));
    }

    #[test]
    fn cancellation_during_the_final_directory_read_discards_collected_children() {
        let cancel = CancellationToken::new();
        let entries = [Ok(("kept.txt".into(), "kept.txt".into()))]
            .into_iter()
            .chain(std::iter::from_fn(|| {
                cancel.cancel();
                None
            }));
        let result = collect_children(Path::new("."), entries, 1, &cancel, true);
        assert!(matches!(result, Err(ArchiveError::Cancelled)));
    }
}

#[cfg(test)]
mod link_text_tests {
    use super::*;

    fn windows(name: &str, relative: bool) -> Result<String, String> {
        link_text(&DiskTarget {
            name: PathBuf::from(name),
            relative: Some(relative),
        })
    }

    /// Windows records whether a link is relative. A relative target keeps
    /// its text whatever it looks like; an absolute one is written so that
    /// it reads as absolute, and ArcForge warns about it.
    #[test]
    fn a_windows_target_is_relative_or_absolute_as_the_link_records() {
        for (name, relative, text) in [
            (r"UNC\notes.txt", true, "UNC/notes.txt"),
            (r"..\data\file.txt", true, "../data/file.txt"),
            (r"\Windows\win.ini", true, "/Windows/win.ini"),
            (r"\??\C:\Windows\win.ini", false, "C:/Windows/win.ini"),
            (r"C:\Windows\win.ini", false, "C:/Windows/win.ini"),
            (r"\??\UNC\server\share\x", false, "//server/share/x"),
            (r"\\server\share\x", false, "//server/share/x"),
            (r"\\?\UNC\server\share\x", false, "//server/share/x"),
            (r"\\?\C:\x", false, "C:/x"),
            (
                r"\??\Volume{G}\Windows\win.ini",
                false,
                "//?/Volume{G}/Windows/win.ini",
            ),
            (
                r"\\?\Volume{G}\Windows\win.ini",
                false,
                "//?/Volume{G}/Windows/win.ini",
            ),
            (r"\\.\pipe\name", false, "//./pipe/name"),
            (r"\Windows\win.ini", false, "/Windows/win.ini"),
            // An absolute link never reads as a relative one.
            (r"odd\name", false, "//?/odd/name"),
        ] {
            assert_eq!(windows(name, relative).as_deref(), Ok(text), "{name}");
            let depth = 1;
            let warning = link_warning(text, depth, 4096).unwrap();
            if relative && !text.starts_with('/') {
                assert_eq!(warning, None, "{name}");
            } else {
                assert_eq!(warning, Some(LinkWarning::Absolute), "{name}");
            }
        }
        // Elsewhere the target is taken as written.
        let unix = DiskTarget {
            name: PathBuf::from(r"UNC\notes.txt"),
            relative: None,
        };
        assert_eq!(link_text(&unix).as_deref(), Ok(r"UNC\notes.txt"));
    }
}
