//! Save edits to an ASAR archive: deletions, renames, new folders, and files
//! added or replaced from disk.
//!
//! The new archive is the changed list and then the old data without what
//! lost its last user, with the new data at its end. The order of the list,
//! the fields that ArcForge does not know and the data that files share stay.
//! A new or replaced file gets its SHA-256 and those of its blocks.
//!
//! Before publication the new archive is opened and compared with the plan,
//! and all of its data is read. A file beside the archive is never changed,
//! so an edit that would need that is refused.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Seek as _, SeekFrom, Write as _};
use std::path::Path;
use std::sync::Arc;

use same_file::Handle;
use sha2::{Digest as _, Sha256};

use super::list::{self, Kind, LENGTHS, Node};
use super::read::{self, Archive, Checking, Own, Place, target_from};
use super::tree::{TOP, Tree, quoted};
use super::{AsarProvider, invalid};
use crate::archive::creation::StoredNames;
use crate::archive::destination::DestinationParent;
use crate::archive::free_space::{SpaceChecked, check_needed, volume_space};
use crate::archive::members::{CHUNK, Decoded, MemberEdits, MemberFormat, MemberSession, hex};
use crate::archive::provider::{
    BudgetReader, ExistingTarget, FileReview, ReviewBinding, RewriteFileStamp, SourceStamp,
    StagingZip, carry_file_metadata, copy_verified, review_id, verify_directory,
    verify_reviewed_stage,
};
use crate::archive::registry::{ArchiveContents, ArchiveProvider, WrittenArchive};
use crate::archive::source::{Beside, HostFile, ReadSource, SidecarAccess, open_for_reading};
use crate::archive::write_budget::{WriteBudget, bounds_entries, check_entries};
use crate::archive::{
    ArchiveCapabilities, ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits,
    CancellationToken, ChangeWarning, EditReport, EntryId, FilenamePolicy, MetadataAction,
    MetadataField, MetadataOperation, MetadataPolicy, MetadataRule, MetadataRuleGroup,
    MetadataScope, OpenProgressSink, Publication, ReviewRewrite, RewriteMetadataPreview,
    StagedInput, StreamLimits, WorkPhase, WorkProgressSink, ZipReplacementMetadata,
    ZipReplacementPermissions,
};

/// What the asar program uses, and what Electron reads at once.
const BLOCK: u64 = 4 * 1024 * 1024;

/// The capabilities that a save needs, which a reason to keep the archive as
/// it is turns off.
pub(super) const EDITING: [ArchiveCapability; 6] = [
    ArchiveCapability::Delete,
    ArchiveCapability::Rename,
    ArchiveCapability::NewFolder,
    ArchiveCapability::AddFiles,
    ArchiveCapability::SaveCopy,
    ArchiveCapability::ReplaceArchive,
];

const DISK_INPUTS: &[MetadataRule] = &[
    MetadataRule {
        field: MetadataField::ModificationTime,
        action: MetadataAction::Drop,
        description: "An ASAR archive has no times.",
    },
    MetadataRule {
        field: MetadataField::Permissions,
        action: MetadataAction::Transform,
        description: "The list says only whether the owner may run the file. A file added on Windows is not marked.",
    },
    MetadataRule {
        field: MetadataField::LinksAndSpecialFiles,
        action: MetadataAction::Unsupported,
        description: "Only regular files and folders can be added.",
    },
];

pub(super) const UPDATE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Update,
    "Files from disk are stored as they are, with a SHA-256 of all of the file and of each block of 4 MiB.",
    &[MetadataRuleGroup {
        scope: MetadataScope::DiskInputs,
        rules: DISK_INPUTS,
    }],
);

pub(super) const REWRITE_POLICY: MetadataPolicy = MetadataPolicy::new(
    MetadataOperation::Rewrite,
    "Save copies the data of kept files as it is and changes only their places in the list. The order of the list and the fields that ArcForge does not know stay. Data that no file uses any more is left out.",
    &[
        MetadataRuleGroup {
            scope: MetadataScope::RetainedEntries,
            rules: &[
                MetadataRule {
                    field: MetadataField::Permissions,
                    action: MetadataAction::Preserve,
                    description: "The mark of a file that can be run is kept.",
                },
                MetadataRule {
                    field: MetadataField::LinksAndSpecialFiles,
                    action: MetadataAction::Preserve,
                    description: "A link keeps its target, a path from the top of the archive, also when what it leads to gets another name.",
                },
            ],
        },
        MetadataRuleGroup {
            scope: MetadataScope::ReplacedEntries,
            rules: &[MetadataRule {
                field: MetadataField::Permissions,
                action: MetadataAction::Preserve,
                description: "A replaced file keeps the mark of a file that can be run.",
            }],
        },
    ],
);

fn unsupported(reason: impl Into<String>) -> ArchiveError {
    ArchiveError::Unsupported(reason.into())
}

fn mismatch(what: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!(
        "the staged ASAR archive failed verification ({what})"
    ))
}

impl Archive {
    /// Why this archive cannot be edited, or `None`.
    pub(super) fn edit_blocker(&self) -> Option<&'static str> {
        if self.own.is_none() {
            return Some("it is part of another file");
        }
        if self.facts.cut > 0 {
            return Some("part of its data is missing, and a save could not keep that part");
        }
        self.nodes
            .iter()
            .any(|node| node.name.is_empty() || node.name.contains(['/', '\0']))
            .then_some("a name in its list is empty or has a folder separator in it")
    }

    fn editable(&self) -> Result<&Own, ArchiveError> {
        match (self.edit_blocker(), &self.own) {
            (None, Some(own)) => Ok(own),
            (reason, _) => Err(unsupported(format!(
                "this ASAR archive cannot be edited: {}",
                reason.unwrap_or("it is part of another file")
            ))),
        }
    }

    fn index(&self, id: EntryId) -> Result<usize, ArchiveError> {
        usize::try_from(id)
            .ok()
            .filter(|&index| index < self.nodes.len())
            .ok_or(ArchiveError::EntryNotFound(id))
    }

    /// Fail when a change of the entry would need one beside the archive.
    fn check_inside(&self, id: EntryId) -> Result<usize, ArchiveError> {
        let index = self.index(id)?;
        if !self.unpacked.holds[index] {
            return Ok(index);
        }
        let path = list::path(&self.nodes, index).join("/");
        let folder = &self.folder;
        Err(unsupported(if self.nodes[index].kind == Kind::Folder {
            format!(
                "the folder “{path}” has files that are not in the archive but in the folder “{folder}” beside it. ArcForge changes only the archive, so their data would no longer be found."
            )
        } else {
            format!(
                "“{path}” is not in the archive but in the folder “{folder}” beside it. ArcForge changes only the archive."
            )
        }))
    }

    fn marked(&self, folder: &str) -> ArchiveError {
        unsupported(format!(
            "the files of the folder “{folder}” are not in the archive but in the folder “{}” beside it. ArcForge changes only the archive, so nothing can be added there.",
            self.folder
        ))
    }

    /// The list as it is in the file, checked to be the one that was read.
    fn list_text(&self, own: &Own, budget: &WriteBudget) -> Result<String, ArchiveError> {
        let mut json = vec![0; self.list as usize];
        read_exact(&*own.file, LENGTHS as u64, &mut json)?;
        budget.meter().add(json.len() as u64);
        if own.list[..] != Sha256::digest(&json)[..] {
            return Err(ArchiveError::SourceChanged);
        }
        String::from_utf8(json).map_err(|_| unsupported("the list of the archive is not UTF-8"))
    }

    /// Whether a file of this archive has the SHA-256 that the list says.
    fn reads_well(&self, index: usize, budget: &WriteBudget, cancel: &CancellationToken) -> bool {
        struct Nowhere;
        impl Decoded for Nowhere {
            fn pass(&mut self, _count: u64) -> Result<(), ArchiveError> {
                Ok(())
            }
            fn take(&mut self, _bytes: &[u8]) -> Result<(), ArchiveError> {
                Ok(())
            }
        }
        self.own.as_ref().is_some_and(|own| {
            let mut reader = BudgetReader::over_source(
                Arc::clone(&own.file) as _,
                Some(budget.meter().clone()),
                &ArchiveLimits::user_started(),
                cancel,
            );
            self.decode(index as EntryId, &mut (), &mut reader, &mut Nowhere)
                .is_ok()
        })
    }
}

impl Own {
    /// A new handle to the file, checked to be the one that was opened.
    fn reopen(&self) -> Result<Handle, ArchiveError> {
        self.file.check_unchanged()?;
        let file = open_for_reading(self.file.path(), true)?;
        let handle = Handle::from_file(file)?;
        if self.file.matches_handle(&handle) {
            Ok(handle)
        } else {
            Err(ArchiveError::SourceChanged)
        }
    }
}

fn read_exact(source: &dyn ReadSource, at: u64, buffer: &mut [u8]) -> Result<(), ArchiveError> {
    let mut read = 0;
    while read < buffer.len() {
        match source.read_at(at + read as u64, &mut buffer[read..])? {
            0 => return Err(ArchiveError::SourceChanged),
            count => read += count,
        }
    }
    Ok(())
}

/// A name that can be written, from the last part of a path.
fn stored_name(name: &str) -> Result<&str, ArchiveError> {
    match StoredNames::Listed.problem(name) {
        Some(reason) => Err(unsupported(format!(
            "the name “{name}” cannot be used: {reason}"
        ))),
        None => Ok(name),
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

type Range = (u64, u64);

/// `ranges` in order, with those that touch or overlap as one.
fn merged(mut ranges: Vec<Range>) -> Vec<Range> {
    ranges.sort_unstable();
    let mut merged: Vec<Range> = Vec::new();
    for (from, to) in ranges {
        match merged.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    merged
}

/// What of `ranges` is in none of `cuts`. Both are in order and apart.
fn without(ranges: &[Range], cuts: &[Range]) -> Vec<Range> {
    let mut left = Vec::new();
    let mut cuts = cuts.iter().peekable();
    for &(mut from, to) in ranges {
        while let Some(&&(cut, end)) = cuts.peek()
            && cut < to
        {
            if cut > from {
                left.push((from, cut));
            }
            from = from.max(end);
            if end > to {
                break;
            }
            cuts.next();
        }
        if from < to {
            left.push((from, to));
        }
    }
    left
}

/// The parts of the old data that the new archive has, one after another.
pub(super) struct Kept {
    /// Each part, and where it goes. Places are from the start of the data.
    pub parts: Vec<(Range, u64)>,
    pub length: u64,
}

impl Kept {
    /// Leave out what only the files in `gone` use. Data that no file has is
    /// kept: ArcForge does not know what it is for.
    pub fn new(length: u64, gone: Vec<Range>, used: Vec<Range>) -> Self {
        let dead = without(&merged(gone), &merged(used));
        let mut at = 0;
        let parts = without(&[(0, length)], &dead)
            .into_iter()
            .map(|(from, to)| {
                let part = ((from, to), at);
                at += to - from;
                part
            })
            .collect();
        Self { parts, length: at }
    }

    /// Where the byte at `offset` of the old data is in the new data. An
    /// empty file can lie in a part that is left out.
    pub fn place(&self, offset: u64) -> u64 {
        let before = self.parts.partition_point(|((from, _), _)| *from <= offset);
        before.checked_sub(1).map_or(0, |index| {
            let ((from, to), at) = self.parts[index];
            at + offset.min(to) - from
        })
    }
}

/// The SHA-256 of a file and of its blocks.
struct Sums {
    whole: Sha256,
    block: Sha256,
    left: u64,
    blocks: Vec<[u8; 32]>,
}

impl Sums {
    fn new() -> Self {
        Self {
            whole: Sha256::new(),
            block: Sha256::new(),
            left: BLOCK,
            blocks: Vec::new(),
        }
    }

    fn update(&mut self, mut bytes: &[u8]) {
        self.whole.update(bytes);
        while !bytes.is_empty() {
            let count = self.left.min(bytes.len() as u64) as usize;
            self.block.update(&bytes[..count]);
            self.left -= count as u64;
            bytes = &bytes[count..];
            if self.left == 0 {
                self.end_block();
            }
        }
    }

    fn end_block(&mut self) {
        self.blocks
            .push(std::mem::take(&mut self.block).finalize().into());
        self.left = BLOCK;
    }

    /// The field of the list. An empty file has the checksum of one block.
    fn finish(mut self) -> String {
        if self.left < BLOCK || self.blocks.is_empty() {
            self.end_block();
        }
        integrity(&self.whole.finalize().into(), &self.blocks)
    }
}

/// The `integrity` field as the asar program writes it.
fn integrity(whole: &[u8; 32], blocks: &[[u8; 32]]) -> String {
    let blocks: Vec<String> = blocks.iter().map(|sum| quoted(&hex(sum))).collect();
    format!(
        r#"{{"algorithm":"SHA256","hash":"{}","blockSize":{BLOCK},"blocks":[{}]}}"#,
        hex(whole),
        blocks.join(",")
    )
}

/// The lengths and the list that come before the data.
fn head(json: &str) -> Result<Vec<u8>, ArchiveError> {
    let too_long = || ArchiveError::LimitExceeded("ASAR list bytes".into());
    let length = u32::try_from(json.len()).map_err(|_| too_long())?;
    let padded = length.checked_next_multiple_of(4).ok_or_else(too_long)?;
    let inner = padded.checked_add(8).ok_or_else(too_long)?;
    let mut head = Vec::with_capacity(LENGTHS + padded as usize);
    for word in [4, inner, inner - 4, length] {
        head.extend_from_slice(&word.to_le_bytes());
    }
    head.extend_from_slice(json.as_bytes());
    head.resize(LENGTHS + padded as usize, 0);
    Ok(head)
}

/// What the new archive has.
struct Contents<'j> {
    tree: Tree<'j>,
    kept: Kept,
    /// The files from disk with their item, in the order of their data.
    new: Vec<(usize, StagedInput)>,
    /// The folders from disk.
    folders: Vec<StagedInput>,
    /// Where each kept file ends in the new data, in order.
    ends: Vec<u64>,
}

impl Contents<'_> {
    /// The sizes of the entries of the new archive, for a script's limits.
    fn sizes(&self, archive: &Archive) -> Vec<u64> {
        let new: HashMap<usize, u64> = self
            .new
            .iter()
            .map(|(item, input)| (*item, input.size))
            .collect();
        self.tree
            .walk()
            .into_iter()
            .map(|item| {
                new.get(&item).copied().unwrap_or_else(|| {
                    match archive.nodes.get(item - 1).map(|node| &node.kind) {
                        Some(&Kind::File { size, .. }) => size,
                        _ => 0,
                    }
                })
            })
            .collect()
    }
}

/// A checked save that has written nothing yet.
struct Plan<'j> {
    target: DestinationParent,
    existing: Option<ExistingTarget>,
    source: Handle,
    source_stamp: SourceStamp,
    contents: Contents<'j>,
    removed_entries: usize,
    renamed_entries: usize,
    files_added: usize,
    files_replaced: usize,
    folders_created: usize,
}

/// The tree while the edits are put in it.
struct Editing<'a, 'j> {
    archive: &'a Archive,
    tree: Tree<'j>,
    /// The folders by their new path.
    folders: HashMap<String, usize>,
    /// The folders that got an item or a new name in them.
    touched: Vec<usize>,
}

impl Editing<'_, '_> {
    /// The entry of an item that the archive had before.
    fn node(&self, item: usize) -> Option<&Node> {
        self.archive.nodes.get(item.checked_sub(1)?)
    }

    /// Put the kept entries where their new names say. `names` has the new
    /// path of an item. Returns how many got another name or folder.
    fn place(
        &mut self,
        names: &HashMap<usize, &str>,
        gone: &[bool],
        cancel: &CancellationToken,
    ) -> Result<usize, ArchiveError> {
        let count = self.tree.len();
        // What a folder holds goes with it unless it has a path of its own.
        let mut paths = vec![String::new(); count];
        for item in 1..count {
            if item % 1024 == 0 {
                cancel.check()?;
            }
            let node = &self.archive.nodes[item - 1];
            paths[item] = names.get(&item).map_or_else(
                || join(&paths[self.tree.item(item).parent], &node.name),
                |&path| path.to_owned(),
            );
            if !gone[item] && node.kind == Kind::Folder {
                self.folders.entry(paths[item].clone()).or_insert(item);
            }
        }
        let mut out = gone.to_vec();
        let mut moves = Vec::new();
        let mut changed = 0;
        for item in 1..count {
            let Some(path) = names.get(&item) else {
                continue;
            };
            let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", path));
            let old = self.tree.item(item).parent;
            let moved = gone[old] || paths[old] != parent;
            let renamed = *self.archive.nodes[item - 1].name != *leaf;
            if renamed {
                self.tree.item_mut(item).rename(stored_name(leaf)?);
                self.touched.push(old);
            }
            if moved {
                out[item] = true;
                moves.push((item, parent));
            }
            changed += usize::from(renamed || moved);
        }
        self.tree.detach(&out);
        for item in (1..count).filter(|&item| gone[item]) {
            if let Some(&left) = self.tree.item(item).items().first() {
                return Err(unsupported(format!(
                    "“{}” cannot be deleted without “{}”, which is in it",
                    paths[item], paths[left]
                )));
            }
        }
        for (item, parent) in moves {
            let folder = self.folder(parent)?;
            self.enter(folder)?;
            self.tree.attach(item, folder);
        }
        Ok(changed)
    }

    /// Fail when the files of a folder belong beside the archive.
    fn enter(&mut self, folder: usize) -> Result<(), ArchiveError> {
        let mut at = folder;
        while at != TOP {
            if self.node(at).is_some_and(|node| node.unpacked) {
                let path = list::path(&self.archive.nodes, at - 1).join("/");
                return Err(self.archive.marked(&path));
            }
            at = self.tree.item(at).parent;
        }
        self.touched.push(folder);
        Ok(())
    }

    /// The folder at `path`, made when nothing is there.
    fn folder(&mut self, path: &str) -> Result<usize, ArchiveError> {
        let mut folder = TOP;
        let mut at = 0;
        for name in path.split('/').filter(|name| !name.is_empty()) {
            at += name.len() + usize::from(at > 0);
            folder = match self.folders.get(&path[..at]) {
                Some(&folder) => folder,
                None => {
                    self.enter(folder)?;
                    let made = self.tree.add_folder(folder, stored_name(name)?);
                    self.folders.insert(path[..at].to_owned(), made);
                    made
                }
            };
        }
        Ok(folder)
    }

    /// Fail when a folder that was changed has a name twice.
    fn check_names(&mut self) -> Result<(), ArchiveError> {
        self.touched.sort_unstable();
        self.touched.dedup();
        for &folder in &self.touched {
            let items = self.tree.item(folder).items();
            let mut names: Vec<_> = items
                .iter()
                .map(|&item| self.tree.item(item).name())
                .collect();
            names.sort_unstable();
            if let Some(pair) = names.windows(2).find(|pair| pair[0] == pair[1]) {
                return Err(unsupported(format!(
                    "two items of one folder would have the name “{}”",
                    pair[0]
                )));
            }
        }
        Ok(())
    }
}

impl<'j> Plan<'j> {
    fn new(
        archive: &Archive,
        json: &'j str,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        cancel.check()?;
        let own = archive.editable()?;
        let ArchiveEdits {
            removed,
            renamed,
            utf8,
            archive_comment,
            new_folders,
            files,
        } = edits;
        if archive_comment.is_some() || files.password.is_some() {
            return Err(unsupported(
                "an ASAR archive has no comment and no password",
            ));
        }
        if !utf8.is_empty() || !files.copied.is_empty() || !files.cleanup_proofs.is_empty() {
            return Err(unsupported(
                "ArcForge can delete, rename, add and replace files of an ASAR archive and make folders; filename conversions and copies are not available",
            ));
        }
        if edits.is_empty() {
            return Err(unsupported(
                "make at least one change to the ASAR archive before saving",
            ));
        }
        let tree = Tree::read(json, cancel)?;
        if tree.len() != archive.nodes.len() + 1 {
            return Err(invalid(
                "its list was split in another way than it was read",
            ));
        }
        let mut gone = vec![false; tree.len()];
        for &id in removed {
            gone[archive.check_inside(id)? + 1] = true;
        }
        let mut names = HashMap::new();
        for (&id, name) in renamed {
            let item = archive.check_inside(id)? + 1;
            if !gone[item] {
                names.insert(item, name.trim_end_matches('/'));
            }
        }
        let mut editing = Editing {
            archive,
            tree,
            folders: HashMap::new(),
            touched: Vec::new(),
        };
        let renamed_entries = editing.place(&names, &gone, cancel)?;

        let mut new = Vec::new();
        let mut replaced = vec![false; gone.len()];
        for (&id, input) in &files.replaced {
            let item = archive.check_inside(id)? + 1;
            if gone[item]
                || input.directory
                || !matches!(archive.nodes[item - 1].kind, Kind::File { .. })
            {
                return Err(unsupported(format!(
                    "“{}” cannot be replaced by a file",
                    archive.nodes[item - 1].name
                )));
            }
            replaced[item] = true;
            new.push((item, input.clone()));
        }
        let files_replaced = new.len();
        for folder in new_folders {
            editing.folder(folder.trim_end_matches('/'))?;
        }
        let mut folders = Vec::new();
        for (path, input) in &files.added {
            cancel.check()?;
            let path = path.trim_end_matches('/');
            if input.directory {
                editing.folder(path)?;
                folders.push(input.clone());
                continue;
            }
            let (parent, leaf) = path.rsplit_once('/').unwrap_or(("", path));
            let folder = editing.folder(parent)?;
            editing.enter(folder)?;
            let item = editing.tree.add_file(folder, stored_name(leaf)?);
            new.push((item, input.clone()));
        }
        editing.check_names()?;
        let mut tree = editing.tree;
        let listed = tree.walk().len();
        if listed + gone.iter().filter(|gone| **gone).count() + 1 != tree.len() {
            return Err(unsupported("a folder cannot be moved into itself"));
        }

        let mut dead = Vec::new();
        let mut used = Vec::new();
        for (index, node) in archive.nodes.iter().enumerate() {
            let Kind::File {
                size,
                offset: Some(offset),
                ..
            } = node.kind
            else {
                continue;
            };
            if size == 0 {
                continue;
            }
            // The end was checked when the archive was opened.
            let range = (offset, offset + size);
            if gone[index + 1] || replaced[index + 1] {
                dead.push(range);
            } else {
                used.push(range);
            }
        }
        let mut ends = Vec::new();
        let length = own.file.len().saturating_sub(archive.data_at);
        let kept = Kept::new(length, dead, used);
        for (index, node) in archive.nodes.iter().enumerate() {
            let item = index + 1;
            if let Kind::File {
                size,
                offset: Some(offset),
                ..
            } = node.kind
                && !gone[item]
                && !replaced[item]
            {
                let place = kept.place(offset);
                ends.push(place + size);
                if place != offset {
                    tree.item_mut(item)
                        .set("offset", quoted(&place.to_string()));
                }
            }
        }
        ends.sort_unstable();
        let mut at = kept.length;
        for (item, input) in &new {
            let file = tree.item_mut(*item);
            file.set("size", input.size.to_string());
            file.set("offset", quoted(&at.to_string()));
            if *item >= gone.len() && input.mode & 0o100 != 0 {
                file.set("executable", "true".into());
            }
            // The list is as long with the real checksums as with these.
            let blocks = usize::try_from(input.size.div_ceil(BLOCK).max(1))
                .map_err(|_| ArchiveError::LimitExceeded("ASAR list bytes".into()))?;
            file.set("integrity", integrity(&[0; 32], &vec![[0; 32]; blocks]));
            at = at
                .checked_add(input.size)
                .ok_or_else(|| ArchiveError::LimitExceeded("ASAR data bytes".into()))?;
        }
        // Too many folders in each other, or a path that is too long, shows
        // before anything is written.
        list::parse(
            tree.write().as_bytes(),
            &ArchiveLimits::user_started(),
            cancel,
        )
        .map_err(|error| match error {
            ArchiveError::InvalidArchive(problem) => unsupported(format!(
                "ArcForge could not read the archive after this change: {problem}"
            )),
            error => error,
        })?;

        let target = DestinationParent::open_file(
            destination,
            "choose an ASAR filename under an existing parent",
        )?;
        let source = own.reopen()?;
        let source_stamp = SourceStamp::of(source.as_file())?;
        let existing = if publication == Publication::NewFile {
            match target.parent.symlink_metadata(&target.leaf) {
                Ok(_) => return Err(target.exists_error()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => return Err(error.into()),
            }
        } else {
            Some(ExistingTarget::inspect(&target, &source, publication)?)
        };
        Ok(Self {
            target,
            existing,
            source,
            source_stamp,
            files_added: new.len() - files_replaced,
            files_replaced,
            contents: Contents {
                tree,
                kept,
                new,
                folders,
                ends,
            },
            removed_entries: removed.len(),
            renamed_entries,
            folders_created: new_folders.len(),
        })
    }

    fn publication(&self, requested: Publication) -> Publication {
        match &self.existing {
            Some(existing) if existing.is_source() => Publication::ReplaceSource,
            _ => requested,
        }
    }

    fn review(
        &self,
        own: &Own,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<Review, ArchiveError> {
        let source = (self.source.as_file(), own.file.path());
        let file = FileReview::capture(source, &self.target, self.existing.as_ref())?;
        let mut report = RewriteMetadataPreview {
            metadata_revision: own.revision.clone(),
            review_id: None,
            destination: self.target.path.to_string_lossy().into_owned(),
            native_destination: self.target.path.clone(),
            publication: self.publication(publication),
            archive_comment: None,
            encryption: None,
            entries: Vec::new(),
            stream: None,
            change_warning: own
                .file
                .path()
                .file_name()
                .map(|name| change_warning(&name.to_string_lossy())),
            file_metadata: file.metadata(),
        };
        report.review_id = review_id(
            ReviewBinding {
                format: "asar",
                source: (own.file.path(), self.source.as_file(), &self.source_stamp),
                target: &self.target,
                existing: self.existing.as_ref(),
                file: &file,
                report: &report,
                policy,
                edits,
            },
            &|| cancel.check(),
        )?;
        file.verify(source, &self.target, self.existing.as_ref())?;
        Ok(Review { report, file })
    }
}

struct Review {
    report: RewriteMetadataPreview,
    file: FileReview,
}

/// The entries and bytes written, for progress reports.
struct Count<'a> {
    progress: &'a WorkProgressSink,
    total: u64,
    done: u64,
    bytes: u64,
}

impl Count<'_> {
    fn report(&self, phase: WorkPhase) {
        self.progress.step(phase, self.done, self.total, self.bytes);
    }

    fn bytes(&mut self, phase: WorkPhase, count: usize) {
        self.bytes += count as u64;
        self.report(phase);
    }
}

/// What the stage must read back as.
struct Written {
    json: String,
    data: [u8; 32],
    length: u64,
}

/// Write the new archive into `file`.
fn write(
    own: &Own,
    data_at: u64,
    contents: &mut Contents<'_>,
    file: File,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    count: &mut Count<'_>,
) -> Result<Written, ArchiveError> {
    for folder in &contents.folders {
        verify_directory(folder)?;
    }
    let room = head(&contents.tree.write())?;
    let added = contents.new.iter().fold(
        room.len() as u64 + contents.kept.length,
        |sum, (_, input)| sum.saturating_add(input.size),
    );
    check_needed(volume_space(&file), added)?;
    let mut file = SpaceChecked::new(file);
    file.write_all(&room)?;
    let mut data = Sha256::new();
    let mut chunk = vec![0; CHUNK];
    let mut ends = contents.ends.iter().peekable();
    for &((from, to), at) in &contents.kept.parts {
        let mut position = from;
        while position < to {
            cancel.check()?;
            let part = &mut chunk[..(to - position).min(CHUNK as u64) as usize];
            read_exact(&*own.file, data_at + position, part)?;
            file.write_all(part)?;
            data.update(&*part);
            position += part.len() as u64;
            budget.meter().add(part.len() as u64);
            while ends.next_if(|&&end| end <= at + position - from).is_some() {
                count.done += 1;
            }
            count.bytes(WorkPhase::Writing, part.len());
        }
    }
    count.done = contents.ends.len() as u64;
    let mut length = contents.kept.length;
    for (item, input) in &contents.new {
        cancel.check()?;
        let mut sums = Sums::new();
        copy_verified(input, cancel, |bytes| {
            file.write_all(bytes)?;
            data.update(bytes);
            sums.update(bytes);
            count.bytes(WorkPhase::Writing, bytes.len());
            Ok(())
        })?;
        length += input.size;
        contents
            .tree
            .item_mut(*item)
            .set("integrity", sums.finish());
        count.done += 1;
        count.report(WorkPhase::Writing);
    }
    let json = contents.tree.write();
    let head = head(&json)?;
    if head.len() != room.len() {
        return Err(mismatch("the length of the list"));
    }
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&head)?;
    Ok(Written {
        json,
        data: data.finalize().into(),
        length: head.len() as u64 + length,
    })
}

/// Kept files whose data no checksum confirmed. It is compared with what was
/// read from the original either way.
#[derive(Default)]
struct Unchecked {
    /// How many have no SHA-256 to compare.
    without_sums: usize,
    /// Those that did not match theirs in the original either.
    damaged: Vec<usize>,
}

/// Compare the stage with the plan: the list, what each kept entry has in it,
/// and all of the data. Returns the kept files that no SHA-256 confirmed,
/// which must be so in the source too.
fn verify(
    archive: &Archive,
    contents: &Contents<'_>,
    written: &Written,
    opened: &MemberSession<Archive>,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    count: &mut Count<'_>,
) -> Result<Unchecked, ArchiveError> {
    let staged = &opened.format;
    let nodes = list::parse(
        written.json.as_bytes(),
        &ArchiveLimits::user_started(),
        cancel,
    )?;
    if staged.nodes != nodes || staged.facts.cut > 0 || staged.length() != written.length {
        return Err(mismatch("the list or the length"));
    }
    let order = contents.tree.walk();
    let new: HashMap<usize, &StagedInput> = contents
        .new
        .iter()
        .map(|(item, input)| (*item, input))
        .collect();
    if order.len() != nodes.len() {
        return Err(mismatch("the number of entries"));
    }
    for (&item, node) in order.iter().zip(&nodes) {
        let right = match (new.get(&item), archive.nodes.get(item - 1)) {
            (Some(input), old) => {
                matches!(&node.kind, Kind::File { size, offset: Some(_), executable, .. }
                if *size == input.size
                    && *executable == old.map_or(input.mode & 0o100 != 0, |old| {
                        matches!(old.kind, Kind::File { executable: true, .. })
                    }))
            }
            (None, Some(old)) => {
                let mut kind = old.kind.clone();
                if let Kind::File {
                    offset: Some(offset),
                    ..
                } = &mut kind
                {
                    *offset = contents.kept.place(*offset);
                }
                node.kind == kind && node.unpacked == old.unpacked
            }
            (None, None) => node.kind == Kind::Folder,
        };
        if !right {
            return Err(mismatch("an entry of the list"));
        }
    }

    // Read all of the data once, and each file in it on the way.
    let mut files: Vec<(u64, u64, usize)> = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        if let (Kind::File { size, .. }, Place::Inside(Ok(at))) =
            (&node.kind, &staged.places[index])
        {
            files.push((*at, *at + *size, index));
        }
    }
    files.sort_unstable();
    let mut unchecked = Unchecked::default();
    let mut data = Sha256::new();
    let mut chunk = vec![0; CHUNK];
    let mut position = staged.data_at;
    let mut read_to = |to: u64, each: &mut dyn FnMut(&[u8])| -> Result<(), ArchiveError> {
        while position < to {
            cancel.check()?;
            let part = &mut chunk[..(to - position).min(CHUNK as u64) as usize];
            read_exact(&*opened.source, position, part)?;
            data.update(&*part);
            each(part);
            position += part.len() as u64;
            budget.meter().add(part.len() as u64);
            count.bytes(WorkPhase::Checking, part.len());
        }
        Ok(())
    };
    let mut end = staged.data_at;
    for group in files.chunk_by(|left, right| left.1 == right.1 && left.0 == right.0) {
        let (from, to, _) = group[0];
        // A file that shares a part of its data with one before it is read
        // again on its own.
        let apart = from >= end || from == to;
        read_to(from, &mut |_| {})?;
        let mut checks: Vec<_> = group
            .iter()
            .map(|&(.., index)| {
                staged
                    .sums(index)
                    .filter(|_| apart)
                    .and_then(|sums| Checking::new(sums, to - from).ok())
            })
            .collect();
        read_to(to, &mut |bytes| {
            for check in &mut checks {
                if check
                    .as_mut()
                    .is_some_and(|check| check.update(bytes).is_err())
                {
                    *check = None;
                }
            }
        })?;
        end = end.max(to);
        for (check, &(.., index)) in checks.into_iter().zip(group) {
            if check.is_some_and(|check| check.finish().is_ok())
                || !apart
                    && staged.sums(index).is_some()
                    && staged.reads_well(index, budget, cancel)
            {
                continue;
            }
            cancel.check()?;
            let item = order[index];
            let old = item - 1;
            if new.contains_key(&item) {
                return Err(mismatch("the data of a new file"));
            }
            if archive.sums(old).is_none() {
                unchecked.without_sums += 1;
            } else if archive.reads_well(old, budget, cancel) {
                return Err(mismatch("the data of a file"));
            } else {
                unchecked.damaged.push(index);
            }
        }
    }
    read_to(written.length, &mut |_| {})?;
    if data.finalize()[..] != written.data[..] {
        return Err(mismatch("the data"));
    }
    Ok(unchecked)
}

/// Open the stage as the archive that it will be at the place of `target`,
/// with the files that lie beside that.
fn open_stage(
    path: &Path,
    file: File,
    target: &DestinationParent,
    policy: &FilenamePolicy,
    budget: &WriteBudget,
    cancel: &CancellationToken,
) -> Result<(ArchiveContents, String, MemberSession<Archive>), ArchiveError> {
    let access = SidecarAccess::written(&target.path, &file, cancel)?;
    let host = Arc::new(HostFile::from_open(path.to_owned(), file, None, false)?);
    read::read(read::Opening {
        source: Arc::clone(&host) as _,
        own: Some(host),
        name: &target.leaf.to_string_lossy(),
        beside: Beside::around(&access),
        meter: budget.meter(),
        policy,
        limits: &ArchiveLimits::user_started(),
        cancel,
        progress: &OpenProgressSink::default(),
    })
}

#[cfg(test)]
thread_local! {
    static BEFORE_PUBLISH: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `hook` on this thread just before the next ASAR save checks the source
/// for the last time and publishes its stage.
#[cfg(test)]
pub(in crate::archive) fn before_next_publish(hook: impl FnOnce() + 'static) {
    BEFORE_PUBLISH.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

/// Write, check and publish what `plan` says.
#[expect(
    clippy::too_many_arguments,
    reason = "the session's save call with its plan and budget in place of the destination and limits"
)]
fn save_planned(
    archive: &Archive,
    own: &Own,
    mut plan: Plan<'_>,
    policy: &FilenamePolicy,
    edits: ArchiveEdits<'_>,
    publication: Publication,
    budget: &WriteBudget,
    cancel: &CancellationToken,
    review: Option<&ReviewRewrite<'_>>,
    progress: &WorkProgressSink,
) -> Result<WrittenArchive, ArchiveError> {
    let mut reviewed = review
        .map(|_| plan.review(own, policy, edits, publication, cancel))
        .transpose()?;
    let mut staging = StagingZip::new(&plan.target)?;
    let file = staging.create_file()?;
    if let Some(existing) = &plan.existing {
        existing.check_owner(&file.try_clone()?.into_std().metadata()?, &plan.target)?;
    }
    let staged_path = staging.path();
    let mut count = Count {
        progress,
        total: (plan.contents.ends.len() + plan.contents.new.len()) as u64,
        done: 0,
        bytes: 0,
    };
    count.report(WorkPhase::Writing);
    let written = write(
        own,
        archive.data_at,
        &mut plan.contents,
        file.try_clone()?.into_std(),
        budget,
        cancel,
        &mut count,
    )?;
    let mut warnings = carry_file_metadata(
        &file,
        &staged_path,
        &plan.target,
        plan.existing.as_ref(),
        (plan.source.as_file(), own.file.path()),
    )?;
    crate::durable::sync_all(&file)?;
    let written_identity = Handle::from_file(file.try_clone()?.into_std())?;
    let reviewed_stage = reviewed
        .as_ref()
        .map(|_| RewriteFileStamp::read(written_identity.as_file(), &staged_path))
        .transpose()?;
    drop(file);
    // No handle that wrote the stage stays open once the session below is
    // opened and stamped: see reopen_written.
    #[cfg(windows)]
    let identity = if reviewed_stage.is_some() {
        staging.seal_for_review(written_identity)?
    } else {
        staging.reopen_written(written_identity)?
    };
    #[cfg(not(windows))]
    let identity = staging.reopen_written(written_identity)?;

    staging.verify()?;
    let staged = staging.open_file()?;
    if Handle::from_file(staged.try_clone()?)? != identity {
        return Err(ArchiveError::DestinationChanged);
    }
    let stamp = SourceStamp::of(&staged)?;
    let mut new_policy = policy.clone();
    // Entry IDs follow the new list, and its names are Unicode.
    new_policy.entries.clear();
    let (contents, metadata_revision, mut opened) = open_stage(
        &staged_path,
        staged,
        &plan.target,
        &new_policy,
        budget,
        cancel,
    )
    .map_err(|error| match error {
        ArchiveError::SourceChanged => ArchiveError::DestinationChanged,
        error => error,
    })?;
    count.done = 0;
    count.bytes = 0;
    count.report(WorkPhase::Checking);
    let unchecked = verify(
        archive,
        &plan.contents,
        &written,
        &opened,
        budget,
        cancel,
        &mut count,
    )?;
    let descriptor = AsarProvider.descriptor();
    let capabilities = ArchiveCapabilities::new(&descriptor, descriptor.variants[0].clone());
    // Checked: a crash from here on, such as while the user reviews the
    // stage, leaves it for recovery.
    staging.mark_verified()?;

    if let Some((accept, reviewed)) = review.zip(reviewed.as_mut()) {
        cancel.check()?;
        staging.verify_file(&identity, &stamp)?;
        verify_reviewed_stage(&identity, &staged_path, reviewed_stage.as_ref())?;
        reviewed.report.file_metadata.stage_verified = true;
        reviewed
            .report
            .file_metadata
            .stage_warnings
            .clone_from(&warnings);
        accept(&reviewed.report)?;
    }
    #[cfg(test)]
    if let Some(hook) = BEFORE_PUBLISH.with(|slot| slot.borrow_mut().take()) {
        hook();
    }
    own.reopen()?;
    staging.verify_file(&identity, &stamp)?;
    if let Some(reviewed) = &reviewed {
        reviewed.file.verify(
            (plan.source.as_file(), own.file.path()),
            &plan.target,
            plan.existing.as_ref(),
        )?;
        verify_reviewed_stage(&identity, &staged_path, reviewed_stage.as_ref())?;
    } else if let Some(existing) = &plan.existing {
        existing.verify_unchanged(&plan.target)?;
    }
    cancel.check()?;
    budget.check()?;
    if plan.existing.is_some() {
        staging.replace(&identity)?;
    } else {
        staging.publish(&identity)?;
    }
    warnings.extend(plan.target.sync_parent().err().map(|error| {
        format!("the new archive is published, but flushing its folder entry failed: {error}")
    }));
    if let Some(&first) = unchecked.damaged.first() {
        let name = contents.entries[first].name.shown();
        warnings.push(match unchecked.damaged.len() - 1 {
            0 => format!(
                "“{name}” did not match its SHA-256 before the change. It was copied as it is."
            ),
            others => format!(
                "“{name}” and {others} more did not match their SHA-256 before the change. They were copied as they are."
            ),
        });
    }
    let missing = opened
        .format
        .facts
        .refused
        .saturating_sub(archive.facts.refused);
    if missing > 0 {
        warnings.push(format!(
            "{} of the archive {} in the folder “{}” beside the original, which a save does not copy. Put a copy of that folder beside the new archive with the name “{}”.",
            if missing == 1 { "1 file".into() } else { format!("{missing} files") },
            if missing == 1 { "is" } else { "are" },
            archive.folder,
            opened.format.folder
        ));
    }
    let rebound = open_for_reading(&plan.target.path, false)
        .map_err(ArchiveError::from)
        .and_then(|file| {
            if Handle::from_file(file.try_clone()?)? != identity
                || file.metadata()?.len() != written.length
            {
                return Err(ArchiveError::DestinationChanged);
            }
            let host = Arc::new(HostFile::from_open(
                plan.target.path.clone(),
                file,
                None,
                false,
            )?);
            read::rebind(&mut opened, Arc::clone(&host))?;
            Ok(host)
        });
    // Stamp the file only once no handle opened through the stage's name is
    // open and that name is gone, as a WIM save does.
    drop(identity);
    drop(staging);
    if let Err(error) = rebound.and_then(|host| host.refresh_published_stamp()) {
        warnings.push(format!(
            "the new archive is published, but could not be reopened: {error}"
        ));
    }
    #[cfg(test)]
    crate::archive::provider::pause_after_publication_stamp();
    Ok(WrittenArchive {
        report: EditReport {
            destination: plan.target.path.to_string_lossy().into_owned(),
            metadata_policy: Some(REWRITE_POLICY),
            publication: plan.publication(publication),
            entries_removed: plan.removed_entries,
            entries_renamed: plan.renamed_entries,
            entries_converted: 0,
            folders_created: plan.folders_created,
            archive_comment_changed: false,
            encryption: None,
            files_added: plan.files_added,
            files_replaced: plan.files_replaced,
            folders_added: plan.contents.folders.len(),
            entries_copied: 0,
            entries_retained: archive.nodes.len() - plan.removed_entries,
            bytes_written: written.length,
            retained_crc32_verified: unchecked.without_sums == 0 && unchecked.damaged.is_empty(),
            retained_copied: unchecked.without_sums,
            retained_unverified: unchecked.without_sums,
            source_revalidated: false,
            post_commit_warnings: warnings,
        },
        metadata_revision,
        contents,
        policy: new_policy,
        capabilities,
        session: Arc::new(opened),
    })
}

/// Electron can compare the list with a SHA-256 in the app, and macOS the file
/// with the signature of the app.
fn change_warning(name: &str) -> ChangeWarning {
    let belongs = format!(
        "“{name}” belongs to an app. The app or the system can compare it with a stored checksum or signature"
    );
    ChangeWarning {
        question: "The app might not open after this change".into(),
        detail: format!(
            "{belongs}, and ArcForge cannot update those. Keep a copy of the original file, so that you can put it back."
        ),
        notice: format!("{belongs}. If the app no longer opens, put the original file back."),
    }
}

impl MemberEdits for Archive {
    fn matches_host_file(&self, file: &HostFile) -> bool {
        self.own.as_ref().is_some_and(
            |own| matches!((own.file.key(), file.key()), (Ok(own), Ok(file)) if own == file),
        )
    }

    fn change_warning(&self, name: &str) -> Option<ChangeWarning> {
        Some(change_warning(name))
    }

    fn disabled_reason(&self, capability: ArchiveCapability) -> Option<String> {
        self.edit_blocker()
            .filter(|_| EDITING.contains(&capability))
            .map(|reason| format!("this ASAR archive cannot be edited: {reason}"))
    }

    fn check_rename(&self, entry: EntryId, name: &str) -> Result<(), ArchiveError> {
        self.editable()?;
        self.check_inside(entry)?;
        let (folder, leaf) = name
            .trim_end_matches('/')
            .rsplit_once('/')
            .unwrap_or(("", name.trim_end_matches('/')));
        stored_name(leaf)?;
        self.check_new_entries(folder)
    }

    fn check_new_entries(&self, folder: &str) -> Result<(), ArchiveError> {
        if self.unpacked.folders.is_empty() {
            return Ok(());
        }
        folder
            .match_indices('/')
            .map(|(end, _)| &folder[..end])
            .chain(std::iter::once(folder))
            .find(|folder| self.unpacked.folders.contains(*folder))
            .map_or(Ok(()), |folder| Err(self.marked(folder)))
    }

    fn check_deletion(&self, entry: EntryId) -> Result<(), ArchiveError> {
        self.check_inside(entry).map(drop)
    }

    fn renamed_link(&self, entry: EntryId, name: &str) -> Option<String> {
        match &self.nodes.get(usize::try_from(entry).ok()?)?.kind {
            Kind::Link { target, .. } => Some(target_from(name, target)),
            _ => None,
        }
    }

    /// A replaced file keeps whether it can be run.
    fn replacement_metadata(&self, entry: EntryId) -> Result<ZipReplacementMetadata, ArchiveError> {
        let index = self.check_inside(entry)?;
        let executable = matches!(
            self.nodes[index].kind,
            Kind::File {
                executable: true,
                ..
            }
        );
        Ok(ZipReplacementMetadata {
            permissions: ZipReplacementPermissions::UnixMode {
                mode: if executable { 0o755 } else { 0o644 },
            },
            discarded_local_extra_fields: Vec::new(),
            discarded_central_extra_fields: Vec::new(),
        })
    }

    fn preview_rewrite(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        cancel: &CancellationToken,
    ) -> Result<RewriteMetadataPreview, ArchiveError> {
        let own = self.editable()?;
        let budget = WriteBudget::new("ASAR save", &StreamLimits::user_started());
        let json = self.list_text(own, &budget)?;
        let plan = Plan::new(self, &json, edits, destination, publication, cancel)?;
        let review = plan.review(own, policy, edits, publication, cancel)?;
        own.reopen()?;
        Ok(review.report)
    }

    fn save(
        &self,
        policy: &FilenamePolicy,
        edits: ArchiveEdits<'_>,
        destination: &Path,
        publication: Publication,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        review: Option<&ReviewRewrite<'_>>,
        progress: &WorkProgressSink,
    ) -> Result<WrittenArchive, ArchiveError> {
        let budget = WriteBudget::new("ASAR save", limits);
        budget.run(cancel, |cancel| {
            let own = self.editable()?;
            let json = self.list_text(own, &budget)?;
            let plan = Plan::new(self, &json, edits, destination, publication, cancel)?;
            if bounds_entries(limits) {
                check_entries(limits, "ASAR save", plan.contents.sizes(self))?;
            }
            save_planned(
                self,
                own,
                plan,
                policy,
                edits,
                publication,
                &budget,
                cancel,
                review,
                progress,
            )
        })
    }
}
