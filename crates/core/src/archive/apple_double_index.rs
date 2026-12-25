//! Which members of an archive are AppleDouble files, what each describes
//! and whether its bytes hold only macOS metadata, for every format (#553).
//!
//! A name only proposes a member: `folder/._name` beside `folder/name`, as
//! macOS tar, `ditto -c -k` and copies to other file systems write it;
//! `__MACOSX/folder/._name` for `folder/name`, as Finder's Compress and
//! `ditto --sequesterRsrc` write it in a ZIP; and `._.` for the folder it
//! is in. Its bytes decide. A member is AppleDouble metadata only when
//! [`super::apple_double::parse`] accepts every byte of it, and only such a
//! member with exactly one item to describe is applied or left out by
//! extraction. Every other `._` file is an ordinary file.
//!
//! Names are matched exactly, byte for byte after the provider decoded
//! them: case and Unicode normalization must agree, as they do when the
//! same file system wrote both names. A name the policy has not resolved
//! takes no part. When the format lets a later entry replace an earlier one
//! (a TAR), only the latest entry of a path counts.
//!
//! A TAR reads each candidate while it lists the archive, as it reads the
//! whole stream anyway. Other formats read candidates only when something
//! needs them: an extraction that applies or leaves them out, or the
//! inspector. [`check_apple_double`] reads the members it is given in one
//! pass over the archive, so a solid archive is decoded at most once up to
//! the last of them, and the results stay with the document.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde::Serialize;

use super::apple_double::{self as format, AppleDoubleOf, AppleDoubleSummary};
use super::{
    ArchiveEntry, ArchiveError, ArchiveSnapshot, CancellationToken, EntryAccess, EntryId,
    EntryKind, EntryStream, NameState, PasswordStatus, StreamLimits, StreamProgress, StreamedEntry,
    WorkPhase, WorkProgress, WorkProgressSink, begin_stream,
};

/// The folder Finder's Compress puts AppleDouble files in, mirroring the
/// folders of the items they describe.
pub const SEQUESTERED_FOLDER: &str = "__MACOSX";

/// How an AppleDouble file's path names the item it describes.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppleDoubleLayout {
    /// `folder/._name` beside `folder/name`; `folder/._.` for the folder.
    Beside,
    /// `__MACOSX/folder/._name` for `folder/name`.
    Sequestered,
}

/// What an AppleDouble file's name says it describes, and whether the
/// archive has exactly that item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AppleDoubleTarget {
    /// The one entry with that path.
    Entry { entry_id: EntryId },
    /// The folder the archive was made from, for `._.` at the top: the
    /// folder an extraction writes into.
    Root,
    /// A folder that items of the archive are in but that has no entry of
    /// its own.
    ImplicitFolder,
    /// No item has that path.
    Missing,
    /// More than one entry has the path, or more than one member describes
    /// it. Neither is attached to any of them.
    Ambiguous {
        /// The entries with the path; none for the archive's own folder.
        items: Vec<EntryId>,
        /// Every member that describes the path, this one included.
        members: Vec<EntryId>,
    },
}

/// What reading a member's bytes found.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AppleDoubleContent {
    /// Its bytes have not been read yet.
    NotRead,
    /// It is encrypted and the archive's password has not been given.
    Locked,
    /// It is larger than the largest member read as metadata (32 MiB),
    /// more than macOS writes: a resource fork holds at most 16 MiB.
    TooLarge,
    /// It holds only AppleDouble metadata: `summary` says which kinds,
    /// and how large.
    Metadata { summary: AppleDoubleSummary },
    /// It does not start with the AppleDouble header.
    NotAppleDouble,
    /// It starts like AppleDouble but holds something else too, or is
    /// damaged: `reason` says what.
    NotMetadata { reason: String },
    /// Its bytes could not be read: a checksum or decoding failure.
    Unreadable { reason: String },
}

impl AppleDoubleContent {
    /// Whether this is final for the document: a later read finds the same.
    fn settled(&self) -> bool {
        !matches!(self, Self::NotRead | Self::Locked)
    }

    /// A short phrase for a report or the inspector.
    pub fn label(&self) -> &str {
        match self {
            Self::NotRead => "not read yet",
            Self::Locked => "encrypted; the password is needed to read it",
            Self::TooLarge => {
                "larger than 32 MiB, more than macOS metadata takes, so not read as metadata"
            }
            Self::Metadata { .. } => "holds only macOS metadata",
            Self::NotAppleDouble => "not AppleDouble data",
            Self::NotMetadata { reason } | Self::Unreadable { reason } => reason,
        }
    }
}

/// A member named like an AppleDouble file, what it describes and what its
/// bytes hold as far as they have been read.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AppleDoubleMember {
    pub entry_id: EntryId,
    /// The member's path in the archive, such as `__MACOSX/Notes/._a.txt`.
    pub path: String,
    pub layout: AppleDoubleLayout,
    /// The path of the item it describes, without a trailing slash; empty
    /// for the archive's own folder.
    pub describes: String,
    pub target: AppleDoubleTarget,
    pub content: AppleDoubleContent,
}

impl AppleDoubleMember {
    /// What the member describes when it is verified AppleDouble metadata
    /// with exactly one item to describe: the association extraction uses.
    pub fn association(&self) -> Option<AppleDoubleOf> {
        if !matches!(self.content, AppleDoubleContent::Metadata { .. }) {
            return None;
        }
        self.named_association()
    }

    /// What the member's name alone associates it with, whatever its bytes
    /// hold: the one item it describes, if there is one.
    pub(crate) fn named_association(&self) -> Option<AppleDoubleOf> {
        match self.target {
            AppleDoubleTarget::Entry { entry_id } => Some(AppleDoubleOf::Entry(entry_id)),
            AppleDoubleTarget::Root => Some(AppleDoubleOf::Root),
            _ => None,
        }
    }
}

/// The path an AppleDouble file at `path` describes and how it names it,
/// or `None` when the name is not that of an AppleDouble file. The result
/// is empty for the archive's own folder.
pub fn apple_double_describes(path: &str) -> Option<(AppleDoubleLayout, String)> {
    let path = path.trim_end_matches('/');
    let (layout, rest) = match path
        .strip_prefix(SEQUESTERED_FOLDER)
        .and_then(|rest| rest.strip_prefix('/'))
    {
        Some(rest) => (AppleDoubleLayout::Sequestered, rest),
        None => (AppleDoubleLayout::Beside, path),
    };
    let (folder, leaf) = rest.rsplit_once('/').unwrap_or(("", rest));
    let name = leaf.strip_prefix("._").filter(|name| !name.is_empty())?;
    let described = match (name, folder) {
        (".", folder) => folder.to_owned(),
        (name, "") => name.to_owned(),
        (name, folder) => format!("{folder}/{name}"),
    };
    Some((layout, described))
}

/// The members of one snapshot by name, built once from its entries.
#[derive(Debug, Default)]
pub(crate) struct AppleDoubleIndex {
    members: BTreeMap<EntryId, Named>,
    /// The members whose described path is an entry's, by that entry.
    describing: HashMap<EntryId, Vec<EntryId>>,
    /// The members of the archive's own folder.
    describing_root: Vec<EntryId>,
    /// The members of folders that have no entry, by the folder's path.
    describing_folder: HashMap<String, Vec<EntryId>>,
}

#[derive(Debug)]
struct Named {
    path: String,
    layout: AppleDoubleLayout,
    describes: String,
    target: AppleDoubleTarget,
}

impl AppleDoubleIndex {
    pub(crate) fn build(entries: &[ArchiveEntry], later_entries_replace: bool) -> Self {
        let resolved = |entry: &&ArchiveEntry| entry.name.state == NameState::Resolved;
        // Most archives have no such name, and the maps of every path below
        // take a third of the time a list of a million entries needs.
        if !entries
            .iter()
            .filter(resolved)
            .any(|entry| apple_double_describes(&entry.name.display).is_some())
        {
            return Self::default();
        }
        // Every path an entry has, with the entries that have it: only the
        // latest when a later entry replaces an earlier one.
        let mut items: HashMap<&str, Vec<EntryId>> = HashMap::new();
        let mut folders: HashSet<&str> = HashSet::new();
        for entry in entries.iter().filter(resolved) {
            let path = entry.name.display.trim_end_matches('/');
            if path.is_empty() {
                continue;
            }
            let ids = items.entry(path).or_default();
            if later_entries_replace {
                ids.clear();
            }
            ids.push(entry.id);
            let mut rest = path;
            while let Some((parent, _)) = rest.rsplit_once('/') {
                if !folders.insert(parent) {
                    break;
                }
                rest = parent;
            }
        }
        let mut candidates = Vec::new();
        let mut by_described: HashMap<String, Vec<EntryId>> = HashMap::new();
        for entry in entries.iter().filter(resolved) {
            if entry.kind != EntryKind::File || entry.link.is_some() {
                continue;
            }
            let path = entry.name.display.as_str();
            if later_entries_replace
                && items.get(path).and_then(|ids| ids.last()) != Some(&entry.id)
            {
                continue;
            }
            let Some((layout, describes)) = apple_double_describes(path) else {
                continue;
            };
            by_described
                .entry(describes.clone())
                .or_default()
                .push(entry.id);
            candidates.push((entry.id, path, layout, describes));
        }
        let mut index = Self::default();
        for (id, path, layout, describes) in candidates {
            let members = &by_described[&describes];
            let found = items.get(describes.as_str());
            let target = match found.map(Vec::as_slice) {
                _ if describes.is_empty() && members.len() == 1 => AppleDoubleTarget::Root,
                Some([one]) if members.len() == 1 => AppleDoubleTarget::Entry { entry_id: *one },
                None if !describes.is_empty() && folders.contains(describes.as_str()) => {
                    if members.len() == 1 {
                        AppleDoubleTarget::ImplicitFolder
                    } else {
                        AppleDoubleTarget::Ambiguous {
                            items: Vec::new(),
                            members: members.clone(),
                        }
                    }
                }
                None if !describes.is_empty() => AppleDoubleTarget::Missing,
                found => AppleDoubleTarget::Ambiguous {
                    items: found.map(<[EntryId]>::to_vec).unwrap_or_default(),
                    members: members.clone(),
                },
            };
            match found.map(Vec::as_slice) {
                _ if describes.is_empty() => index.describing_root.push(id),
                Some([one]) => index.describing.entry(*one).or_default().push(id),
                Some(many) => {
                    for item in many {
                        index.describing.entry(*item).or_default().push(id);
                    }
                }
                None => index
                    .describing_folder
                    .entry(describes.clone())
                    .or_default()
                    .push(id),
            }
            index.members.insert(
                id,
                Named {
                    path: path.to_owned(),
                    layout,
                    describes,
                    target,
                },
            );
        }
        index
    }

    fn named(&self, id: EntryId) -> Option<&Named> {
        self.members.get(&id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub(crate) fn member_ids(&self) -> impl Iterator<Item = EntryId> + '_ {
        self.members.keys().copied()
    }
}

/// What the document knows about its members' bytes: the snapshot's index
/// of names, and the contents read, which every snapshot of the document
/// shares, as the bytes do not depend on how names are read.
///
/// A clone, such as the snapshot that projects staged renames, builds its
/// own index from its own names and shares the contents: an index never
/// passes from one set of names to another.
#[derive(Debug, Default)]
pub(crate) struct AppleDoubleState {
    index: OnceLock<AppleDoubleIndex>,
    contents: Arc<Mutex<HashMap<EntryId, AppleDoubleContent>>>,
}

impl Clone for AppleDoubleState {
    fn clone(&self) -> Self {
        Self {
            index: OnceLock::new(),
            contents: Arc::clone(&self.contents),
        }
    }
}

impl ArchiveSnapshot {
    fn apple_double_index(&self) -> &AppleDoubleIndex {
        self.apple_double_state.index.get_or_init(|| {
            AppleDoubleIndex::build(&self.entries, self.session.later_entries_replace())
        })
    }

    pub(super) fn apple_double_content(&self, id: EntryId) -> AppleDoubleContent {
        if let Some(checked) = self.session.apple_double_checked(id) {
            return checked;
        }
        if let Some(content) = self
            .apple_double_state
            .contents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
        {
            return content.clone();
        }
        match self.entry(id) {
            Some(entry) if entry.size > format::MAX_BYTES => AppleDoubleContent::TooLarge,
            Some(entry) if entry.encrypted && self.password_status() == PasswordStatus::Missing => {
                AppleDoubleContent::Locked
            }
            _ => AppleDoubleContent::NotRead,
        }
    }

    /// The member `id` when its name is that of an AppleDouble file, with
    /// what it describes and what its bytes hold as far as they were read.
    pub fn apple_double_member(&self, id: EntryId) -> Option<AppleDoubleMember> {
        let named = self.apple_double_index().named(id)?;
        Some(AppleDoubleMember {
            entry_id: id,
            path: named.path.clone(),
            layout: named.layout,
            describes: named.describes.clone(),
            target: named.target.clone(),
            content: self.apple_double_content(id),
        })
    }

    /// Every member named like an AppleDouble file, in archive order.
    pub fn apple_double_members(&self) -> Vec<AppleDoubleMember> {
        self.apple_double_index()
            .member_ids()
            .filter_map(|id| self.apple_double_member(id))
            .collect()
    }

    /// The members whose names describe the entry `id`, in archive order:
    /// one for an unambiguous item, more when the association is ambiguous.
    pub fn apple_double_describing(&self, id: EntryId) -> &[EntryId] {
        self.apple_double_index()
            .describing
            .get(&id)
            .map_or(&[], Vec::as_slice)
    }

    /// The members whose names describe the folder at `path`, which has no
    /// entry of its own, or the archive's own folder when `path` is empty.
    pub fn apple_double_describing_folder(&self, path: &str) -> &[EntryId] {
        let index = self.apple_double_index();
        let path = path.trim_end_matches('/');
        if path.is_empty() {
            return &index.describing_root;
        }
        index.describing_folder.get(path).map_or(&[], Vec::as_slice)
    }

    /// What `entry` describes when it is a verified AppleDouble member with
    /// exactly one item to describe: macOS metadata that extraction applies
    /// or leaves out as chosen, or keeps as a `._` file.
    pub fn apple_double(&self, entry: EntryId) -> Option<AppleDoubleOf> {
        self.apple_double_member(entry)?.association()
    }

    /// Whether any entry is named like an AppleDouble file. The first
    /// question builds the index of names, a pass over every entry, so a
    /// host asks it off its interface thread.
    pub fn has_apple_double(&self) -> bool {
        !self.apple_double_index().is_empty()
    }

    /// Whether the index of names is built, so that the questions above
    /// answer without a pass over the entries.
    pub fn apple_double_indexed(&self) -> bool {
        self.apple_double_state.index.get().is_some()
    }

    /// Record what reading member `id` found, for every snapshot of the
    /// document. Only a result a later read would repeat is kept.
    pub(crate) fn remember_apple_double(&self, id: EntryId, content: AppleDoubleContent) {
        if content.settled() {
            self.apple_double_state
                .contents
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(id, content);
        }
    }
}

/// Classify a member's complete bytes.
pub(crate) fn classify(bytes: &[u8]) -> AppleDoubleContent {
    if !format::has_header(bytes) {
        return AppleDoubleContent::NotAppleDouble;
    }
    match format::parse(bytes) {
        Ok(metadata) => AppleDoubleContent::Metadata {
            summary: metadata.summary(),
        },
        Err(reason) => AppleDoubleContent::NotMetadata {
            reason: reason.into(),
        },
    }
}

/// A member's bytes, kept to at most the AppleDouble size limit.
pub(crate) struct Limited(pub(crate) Vec<u8>);

impl io::Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if (self.0.len() + bytes.len()) as u64 > format::MAX_BYTES {
            return Err(io::Error::other(
                "the AppleDouble member is longer than its recorded size",
            ));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The members among `ids` whose bytes have not been read, sorted.
pub(crate) fn unread_members(
    snapshot: &ArchiveSnapshot,
    ids: impl IntoIterator<Item = EntryId>,
) -> Vec<EntryId> {
    let mut wanted: Vec<EntryId> = ids
        .into_iter()
        .filter(|&id| {
            snapshot
                .apple_double_member(id)
                .is_some_and(|member| member.content == AppleDoubleContent::NotRead)
        })
        .collect();
    wanted.sort_unstable();
    wanted.dedup();
    wanted
}

/// How far a pass over AppleDouble members has come.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MembersRead {
    /// Members read.
    pub done: u64,
    pub total: u64,
    /// Bytes decoded in the pass: the members' own, and those decoded to
    /// reach them, such as the files before them in a solid archive.
    pub bytes: u64,
    /// The member being read.
    pub current: Option<EntryId>,
}

/// Read the members among `ids` whose bytes have not been read, in one pass
/// over the archive, and keep what each holds for the document. An
/// encrypted member waits for the password; a damaged one is recorded as
/// unreadable and the rest go on. Nothing is kept when the pass fails, is
/// canceled or finds the archive changed.
///
/// Work the user starts passes [`StreamLimits::user_started`]: no limit,
/// progress and Cancel. Each member is held in memory, at most 32 MiB.
pub fn check_apple_double(
    snapshot: &ArchiveSnapshot,
    ids: impl IntoIterator<Item = EntryId>,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &WorkProgressSink,
) -> Result<(), ArchiveError> {
    cancel.check()?;
    let wanted = unread_members(snapshot, ids);
    if wanted.is_empty() {
        return Ok(());
    }
    progress.report(WorkProgress::verifying());
    read_members(snapshot, &wanted, limits, cancel, &mut |read| {
        progress.step(WorkPhase::Entries, read.done, read.total, read.bytes);
    })
}

/// Read `wanted`, members whose bytes have not been read, in one pass, as
/// [`check_apple_double`] does, reporting each step to `report`.
pub(crate) fn read_members(
    snapshot: &ArchiveSnapshot,
    wanted: &[EntryId],
    limits: &StreamLimits,
    cancel: &CancellationToken,
    report: &mut dyn FnMut(MembersRead),
) -> Result<(), ArchiveError> {
    cancel.check()?;
    if wanted.is_empty() {
        return Ok(());
    }
    let total = wanted.len() as u64;
    let (readable, mut found) = readable_members(snapshot, wanted);
    let mut decoded = 0;
    if !readable.is_empty() {
        read_readable(
            snapshot,
            &readable,
            (found.len() as u64, total),
            limits,
            cancel,
            &mut decoded,
            &mut found,
            report,
        )?;
    }
    report(MembersRead {
        done: total,
        total,
        bytes: decoded,
        current: None,
    });
    for (id, content) in found {
        snapshot.remember_apple_double(id, content);
    }
    Ok(())
}

/// The members of `wanted` the provider says it can read, and what the
/// others hold as far as their metadata tells.
pub(crate) fn readable_members(
    snapshot: &ArchiveSnapshot,
    wanted: &[EntryId],
) -> (Vec<EntryId>, Vec<(EntryId, AppleDoubleContent)>) {
    // A member the provider says it cannot read, such as one stored with a
    // method ArcForge does not decode or one that continues in a volume the
    // archive was not opened with, is unreadable from its metadata alone.
    // The stream's preflight would refuse it and, with it, every other
    // member and the extraction that asked for them.
    let mut found = Vec::with_capacity(wanted.len());
    let mut readable = Vec::with_capacity(wanted.len());
    for &id in wanted {
        match snapshot.check_entry(EntryAccess::Extract, id) {
            Ok(()) => readable.push(id),
            Err(ArchiveError::PasswordRequired { .. } | ArchiveError::WrongPassword { .. }) => {
                found.push((id, AppleDoubleContent::Locked));
            }
            Err(error) => found.push((
                id,
                AppleDoubleContent::Unreadable {
                    reason: format!("it could not be read: {error}"),
                },
            )),
        }
    }
    (readable, found)
}

/// What a member holds, from `read`, the stream's copy of its bytes into
/// `bytes`, or the error that ends the pass. `checks_data` is whether the
/// provider checks the bytes against a recorded checksum.
pub(crate) fn member_content(
    read: Result<StreamedEntry, ArchiveError>,
    bytes: &[u8],
    checks_data: bool,
    stream: &mut dyn EntryStream,
) -> Result<AppleDoubleContent, ArchiveError> {
    Ok(match read {
        Ok(read) if checks_data && !read.crc32_verified => AppleDoubleContent::Unreadable {
            reason: "its checksum could not be verified".into(),
        },
        Ok(_) => classify(bytes),
        Err(ArchiveError::PasswordRequired { .. } | ArchiveError::WrongPassword { .. })
            if stream.resume_after_entry_error() =>
        {
            AppleDoubleContent::Locked
        }
        Err(error) if stream.resume_after_entry_error() => AppleDoubleContent::Unreadable {
            reason: format!("it could not be read: {error}"),
        },
        Err(error) => return Err(error),
    })
}

/// Read the members in `readable`, which the provider said it can read,
/// in one stream, adding what each holds to `found`. `(skipped, total)`
/// places them in the whole pass for its reports.
#[expect(
    clippy::too_many_arguments,
    reason = "one private step of read_members"
)]
fn read_readable(
    snapshot: &ArchiveSnapshot,
    readable: &[EntryId],
    (skipped, total): (u64, u64),
    limits: &StreamLimits,
    cancel: &CancellationToken,
    decoded: &mut u64,
    found: &mut Vec<(EntryId, AppleDoubleContent)>,
    report: &mut dyn FnMut(MembersRead),
) -> Result<(), ArchiveError> {
    let mut stream = begin_stream(snapshot, limits, cancel)?;
    stream.preflight_entries(&mut readable.iter().copied())?;
    let checks_data = snapshot.session.preview_checks_data();
    for (index, &id) in readable.iter().enumerate() {
        cancel.check()?;
        let done = skipped + index as u64;
        report(MembersRead {
            done,
            total,
            bytes: *decoded,
            current: Some(id),
        });
        let mut sink = Limited(Vec::new());
        let read = stream.copy_entry(id, &mut sink, &mut |at| {
            *decoded = (*decoded).max(at.bytes_discarded + at.total_bytes_written);
            report(MembersRead {
                done,
                total,
                bytes: *decoded,
                current: Some(id),
            });
        });
        let content = member_content(read, &sink.0, checks_data, &mut *stream)?;
        found.push((id, content));
    }
    stream.finish().map(drop)
}

/// Read the complete bytes of member `id` for inspection, through the same
/// checks as extraction. A caller that reads without being asked passes
/// [`StreamLimits::default`] or tighter limits; one the user started passes
/// [`StreamLimits::user_started`].
pub fn read_apple_double(
    snapshot: &ArchiveSnapshot,
    id: EntryId,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(StreamProgress),
) -> Result<Vec<u8>, ArchiveError> {
    cancel.check()?;
    let entry = snapshot.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
    if entry.size > format::MAX_BYTES {
        return Err(ArchiveError::LimitExceeded(
            "an AppleDouble file over 32 MiB, more than macOS metadata takes, is not read as metadata".into(),
        ));
    }
    let mut stream = begin_stream(snapshot, limits, cancel)?;
    stream.preflight_entries(&mut std::iter::once(id))?;
    let mut sink = Limited(Vec::new());
    let read = stream.copy_entry(id, &mut sink, progress)?;
    stream.finish()?;
    let content = if snapshot.session.preview_checks_data() && !read.crc32_verified {
        AppleDoubleContent::Unreadable {
            reason: "its checksum could not be verified".into(),
        }
    } else {
        classify(&sink.0)
    };
    if snapshot.apple_double_member(id).is_some() {
        snapshot.remember_apple_double(id, content);
    }
    Ok(sink.0)
}

#[cfg(test)]
#[path = "apple_double_index_tests.rs"]
mod tests;
