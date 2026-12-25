//! Snapshot-scoped directory listings for read-only file manager adapters.
//!
//! The index owns only the names, short metadata and source ordinals it needs.
//! Building or enumerating one never reads member payloads, creates disk files
//! or follows links. It grants no access to the data. A reader must still
//! check the source, edition, passwords and integrity when it opens a file.

mod build;
mod names;
pub(super) use names::{cut_before, shortened, windows_name};

use std::num::NonZeroUsize;
use std::ops::Range;

use super::{
    ArchiveError, ArchiveSnapshot, CancellationToken, EntryId, EntryKind, ExtractionLimits,
    ModifiedTime,
};

/// How the receiving file manager looks up components, independent of the
/// system running ArcForge. All three profiles can be tested on one host.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FolderPlatform {
    /// Case sensitive, canonical equivalents match.
    MacOs,
    /// Portable case folding and visible aliases for reserved names.
    Windows,
    /// Exact, case-sensitive component spelling.
    Linux,
}

/// An item within one index. Includes implicit folders with no archive ID.
/// The root is 1. Never interpret this number as an entry ordinal.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ItemId(NonZeroUsize);

impl ItemId {
    pub const ROOT: Self = Self(NonZeroUsize::MIN);

    pub fn new(number: usize) -> Option<Self> {
        NonZeroUsize::new(number).map(Self)
    }

    pub fn get(self) -> usize {
        self.0.get()
    }

    fn index(self) -> usize {
        self.get() - 1
    }
}

/// A directory item. The original archive name and entry remain unchanged.
#[derive(Debug, Eq, PartialEq)]
pub struct FolderItem {
    pub parent: Option<ItemId>,
    /// None for the root and implicit parents.
    pub source: Option<EntryId>,
    pub kind: EntryKind,
    /// The provider's recorded length, or None when unknown.
    pub size: Option<u64>,
    pub modified: ModifiedTime,
    /// Read and search/execute bits only. Never apply the archive's raw mode.
    pub mode: Option<u32>,
    pub encrypted: bool,
    /// True if this component has a different spelling in the listing.
    pub renamed: bool,
    /// The ordinary file with the payload, including for a hard link or copy.
    /// This describes identity only, including for locked files. Entries
    /// listed as not read keep their source ID but have no data entry.
    pub data_entry: Option<EntryId>,
    name: Box<str>,
    folded: Option<Box<str>>,
    link_target: Option<Box<str>>,
    children: Range<usize>,
}

impl FolderItem {
    /// A single displayed path component, empty only on the root.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// A checked relative symbolic link target. No host paths are resolved.
    pub fn link_target(&self) -> Option<&str> {
        self.link_target.as_deref()
    }

    fn lookup_key(&self) -> &str {
        self.folded.as_deref().unwrap_or(&self.name)
    }
}

/// Why an archive record does not appear in the listing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Omission {
    UnresolvedName,
    UnsafePath,
    SpecialFile,
    UnsupportedLink,
    DuplicateDirectory,
}

/// An immutable tree. Child IDs occupy a single sorted range per directory,
/// so pagination does not rescan the archive or rebuild lists of paths.
#[derive(Debug)]
pub struct FolderIndex {
    platform: FolderPlatform,
    snapshot_id: String,
    revision: String,
    items: Vec<FolderItem>,
    by_entry: Vec<Option<ItemId>>,
    children: Vec<ItemId>,
    omissions: Vec<(EntryId, Omission)>,
}

impl FolderIndex {
    /// Build off the UI thread, using the caller's entry, path and name
    /// budgets. A canceled or over-budget build returns no partial tree.
    pub fn build(
        snapshot: &ArchiveSnapshot,
        platform: FolderPlatform,
        limits: &ExtractionLimits,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        build::build(snapshot, platform, limits, cancel)
    }

    pub fn snapshot_id(&self) -> &str {
        &self.snapshot_id
    }

    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// Compare the published tree, its entry mapping and metadata revision
    /// across two opens. This says nothing about payload identity. The
    /// caller must verify the source independently before keeping handles.
    pub fn same_listing(&self, other: &Self) -> bool {
        self.platform == other.platform
            && self.revision == other.revision
            && self.items == other.items
            && self.by_entry == other.by_entry
            && self.children == other.children
            && self.omissions == other.omissions
    }

    pub fn item(&self, id: ItemId) -> Option<&FolderItem> {
        self.items.get(id.index())
    }

    /// Every item of the tree, the root included, in no promised order.
    pub fn items(&self) -> impl Iterator<Item = &FolderItem> {
        self.items.iter()
    }

    pub fn for_entry(&self, entry: EntryId) -> Option<ItemId> {
        *self.by_entry.get(usize::try_from(entry).ok()?)?
    }

    pub fn omissions(&self) -> &[(EntryId, Omission)] {
        &self.omissions
    }

    /// None for a non-directory or unknown ID. An empty directory has an
    /// empty slice. The returned order is stable for the life of the index.
    pub fn children(&self, parent: ItemId) -> Option<&[ItemId]> {
        let item = self.item(parent)?;
        (item.kind == EntryKind::Directory).then(|| &self.children[item.children.clone()])
    }

    /// Look up one component. No path parsing, alias guessing or link traversal.
    pub fn lookup(&self, parent: ItemId, name: &str) -> Option<ItemId> {
        if name.is_empty() || name.len() > 1024 || name.contains('/') {
            return None;
        }
        let items = self.children(parent)?;
        let key = self.platform.key(name);
        let at = items
            .binary_search_by(|id| self.items[id.index()].lookup_key().cmp(key.as_ref()))
            .ok()?;
        Some(items[at])
    }
}
