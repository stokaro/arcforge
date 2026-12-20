//! Read-only directory listings. No file manager or file system is required.

use arcforge_core::archive::{ArchiveSnapshot, folder_index as core};

use crate::{EntryId, EntryKind, Error, ErrorCode, Job, Phase, Progress, Result};

/// Choose the naming rules independently of the current operating system.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FolderPlatform {
    /// Case sensitive. Canonically equivalent Unicode spellings match.
    MacOs,
    /// Case insensitive with visible aliases for reserved characters and names.
    Windows,
    /// Exact, case-sensitive component names.
    Linux,
}

/// One item in a single index. An implied directory has an item ID but
/// no entry ID. Always open data by the original entry ID.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct FolderId(core::ItemId);

impl FolderId {
    pub const ROOT: Self = Self(core::ItemId::ROOT);

    /// Reconstruct a nonzero ID. The index checks membership on use.
    pub fn new(number: usize) -> Option<Self> {
        core::ItemId::new(number).map(Self)
    }

    pub fn get(self) -> usize {
        self.0.get()
    }
}

/// A borrowed directory item. The name is a single visible component.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct FolderItem<'a> {
    pub id: FolderId,
    /// None only for the root.
    pub parent: Option<FolderId>,
    pub name: &'a str,
    pub kind: EntryKind,
    /// The entry that supplied this name. Absent for the root and implied folders.
    pub source: Option<EntryId>,
    /// For an ordinary file, the entry containing its bytes. May differ
    /// from the source for hard links and copies. Never grants read access.
    pub data_entry: Option<EntryId>,
    pub size: Option<u64>,
    /// Modification time in seconds since the Unix epoch, if available.
    pub utc_seconds: Option<i64>,
    /// DOS local time read as if UTC. The archive supplies no time zone.
    pub dos_seconds: Option<i64>,
    /// Read and search/execute bits, when recorded. No write or privilege bits.
    pub mode: Option<u32>,
    pub encrypted: bool,
    /// This component differs from the name in the archive.
    pub renamed: bool,
    /// A checked relative path for a visible symbolic link.
    pub link_target: Option<&'a str>,
}

/// Why an archive entry does not appear in this index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FolderOmission {
    UnresolvedName,
    UnsafePath,
    SpecialFile,
    UnsupportedLink,
    DuplicateDirectory,
}

/// An immutable directory tree that can outlive the open archive.
/// A folder item borrows its strings from the tree.
#[derive(Debug)]
pub struct FolderIndex(core::FolderIndex);

impl FolderIndex {
    pub(crate) fn build(
        snapshot: &ArchiveSnapshot,
        platform: FolderPlatform,
        job: &Job,
    ) -> Result<Self> {
        let profile = match platform {
            FolderPlatform::MacOs => core::FolderPlatform::MacOs,
            FolderPlatform::Windows => core::FolderPlatform::Windows,
            FolderPlatform::Linux => core::FolderPlatform::Linux,
        };
        let mut limits = job.limits().extraction();
        if let Some(entries) = job.limits().max_entries {
            limits.max_output_paths = usize::try_from(entries).unwrap_or(usize::MAX);
        }
        let total = snapshot.entries.len() as u64;
        let reporter = job.reporter();
        reporter.report(Progress::new(Phase::Opening, (0, total), (0, 0)));
        let index = core::FolderIndex::build(snapshot, profile, &limits, job.token())?;
        reporter.report(Progress::new(Phase::Opening, (total, total), (0, 0)));
        if job.is_canceled() {
            return Err(Error::new(ErrorCode::Canceled, "Folder listing canceled."));
        }
        Ok(Self(index))
    }

    /// The item for a visible source entry, including an explicit directory.
    pub fn for_entry(&self, entry: EntryId) -> Option<FolderId> {
        self.0.for_entry(entry.get()).map(FolderId)
    }

    /// Number of direct children. None for an unknown ID or a non-directory.
    pub fn child_count(&self, parent: FolderId) -> Option<usize> {
        Some(self.0.children(parent.0)?.len())
    }

    /// One child in stable order, indexed from zero. Constant time.
    pub fn child(&self, parent: FolderId, index: usize) -> Option<FolderId> {
        self.0.children(parent.0)?.get(index).copied().map(FolderId)
    }

    /// Look up one visible component without following links.
    pub fn lookup(&self, parent: FolderId, name: &str) -> Option<FolderId> {
        self.0.lookup(parent.0, name).map(FolderId)
    }

    pub fn item(&self, id: FolderId) -> Option<FolderItem<'_>> {
        let item = self.0.item(id.0)?;
        Some(FolderItem {
            id,
            parent: item.parent.map(FolderId),
            name: item.name(),
            kind: EntryKind::from_core(item.kind),
            source: item.source.map(EntryId::new),
            data_entry: item.data_entry.map(EntryId::new),
            size: item.size,
            utc_seconds: item.modified.utc_seconds,
            dos_seconds: item.modified.dos_seconds,
            mode: item.mode,
            encrypted: item.encrypted,
            renamed: item.renamed,
            link_target: item.link_target(),
        })
    }

    /// Entries without a visible item, in archive order.
    pub fn omissions(&self) -> impl ExactSizeIterator<Item = (EntryId, FolderOmission)> + '_ {
        self.0.omissions().iter().map(|&(entry, reason)| {
            let why = match reason {
                core::Omission::UnsupportedLink => FolderOmission::UnsupportedLink,
                core::Omission::DuplicateDirectory => FolderOmission::DuplicateDirectory,
                core::Omission::UnsafePath => FolderOmission::UnsafePath,
                core::Omission::SpecialFile => FolderOmission::SpecialFile,
                core::Omission::UnresolvedName => FolderOmission::UnresolvedName,
            };
            (EntryId::new(entry), why)
        })
    }
}
