//! C representation of an owned directory index and its borrowed items.

use arcforge_sdk::{
    Archive, EntryId, Error, FolderId, FolderIndex, FolderOmission, FolderPlatform, Job,
};

use crate::types::{ArcforgeEntryKind, invalid};

/// The index owns its component names and link targets. It remains valid
/// after closing the archive. Free it with arcforge_folder_free.
pub struct ArcforgeFolder(FolderIndex);

/// How names are compared in a folder index, independent of the host.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArcforgeFolderPlatform {
    MacOs = 1,
    Windows = 2,
    Linux = 3,
}

/// Folder item IDs start at 1. Zero is never a valid ID.
pub const ARCFORGE_FOLDER_ROOT: u64 = 1;
/// The source entry supplied this item's name.
pub const ARCFORGE_FOLDER_HAS_ENTRY: u32 = 1;
/// The file has a payload entry. Reading it may require a password.
pub const ARCFORGE_FOLDER_HAS_DATA: u32 = 2;
pub const ARCFORGE_FOLDER_HAS_SIZE: u32 = 4;
pub const ARCFORGE_FOLDER_HAS_UTC: u32 = 8;
pub const ARCFORGE_FOLDER_HAS_DOS: u32 = 16;
pub const ARCFORGE_FOLDER_HAS_MODE: u32 = 32;
pub const ARCFORGE_FOLDER_ENCRYPTED: u32 = 64;
/// This component is a visible alias.
pub const ARCFORGE_FOLDER_RENAMED: u32 = 128;

/// An item in the read-only folder view. Names and relative link targets are
/// borrowed UTF-8 byte slices, with no trailing NUL. Use their byte
/// lengths. Empty slices use NULL. Both slices stay valid until the
/// folder is freed. Use the HAS flags to distinguish zero from missing.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArcforgeFolderItem {
    pub id: u64,
    /// Zero for the root.
    pub parent: u64,
    pub name: *const u8,
    pub name_length: usize,
    pub kind: ArcforgeEntryKind,
    /// ARCFORGE_FOLDER_* flags.
    pub flags: u32,
    /// The original entry ordinal, absent for implied folders and the root.
    pub entry_id: u64,
    /// Payload ordinal. Hard links and copies can share an earlier entry.
    pub data_entry_id: u64,
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub utc_seconds: i64,
    /// Local DOS time interpreted as UTC. No time zone was recorded.
    pub dos_seconds: i64,
    /// Read and search/execute permission bits only.
    pub mode: u32,
    pub child_count: usize,
    pub link_target: *const u8,
    pub link_target_length: usize,
}

/// Why an entry is absent from the directory view.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArcforgeOmission {
    Other = 0,
    UnresolvedName = 1,
    UnsafePath = 2,
    SpecialFile = 3,
    UnsupportedLink = 4,
    DuplicateDirectory = 5,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ArcforgeFolderOmission {
    pub entry_id: u64,
    pub reason: ArcforgeOmission,
}

fn number(id: u64) -> Option<FolderId> {
    if id == ARCFORGE_FOLDER_ROOT {
        Some(FolderId::ROOT)
    } else {
        FolderId::new(usize::try_from(id).ok()?)
    }
}

fn text_bytes(text: &str) -> *const u8 {
    if text.is_empty() {
        std::ptr::null()
    } else {
        text.as_ptr()
    }
}

impl ArcforgeFolder {
    pub(crate) fn build(archive: &Archive, profile: u32, job: &Job) -> Result<Self, Error> {
        let platform = match profile {
            v if v == ArcforgeFolderPlatform::MacOs as u32 => FolderPlatform::MacOs,
            v if v == ArcforgeFolderPlatform::Windows as u32 => FolderPlatform::Windows,
            v if v == ArcforgeFolderPlatform::Linux as u32 => FolderPlatform::Linux,
            _ => return Err(invalid("unknown folder platform")),
        };
        archive.folder_index(platform, job).map(Self)
    }

    pub(crate) fn item(&self, id: u64) -> Option<ArcforgeFolderItem> {
        let item = self.0.item(number(id)?)?;
        let mut flags = 0;
        for (present, bit) in [
            (item.source.is_some(), ARCFORGE_FOLDER_HAS_ENTRY),
            (item.data_entry.is_some(), ARCFORGE_FOLDER_HAS_DATA),
            (item.size.is_some(), ARCFORGE_FOLDER_HAS_SIZE),
            (item.utc_seconds.is_some(), ARCFORGE_FOLDER_HAS_UTC),
            (item.dos_seconds.is_some(), ARCFORGE_FOLDER_HAS_DOS),
            (item.mode.is_some(), ARCFORGE_FOLDER_HAS_MODE),
            (item.encrypted, ARCFORGE_FOLDER_ENCRYPTED),
            (item.renamed, ARCFORGE_FOLDER_RENAMED),
        ] {
            if present {
                flags |= bit;
            }
        }
        let link = item.link_target.unwrap_or("");
        Some(ArcforgeFolderItem {
            id,
            parent: item.parent.map_or(0, |p| p.get() as u64),
            name: text_bytes(item.name),
            name_length: item.name.len(),
            kind: item.kind.into(),
            flags,
            entry_id: item.source.map_or(0, EntryId::get),
            data_entry_id: item.data_entry.map_or(0, EntryId::get),
            size: item.size.unwrap_or(0),
            utc_seconds: item.utc_seconds.unwrap_or(0),
            dos_seconds: item.dos_seconds.unwrap_or(0),
            mode: item.mode.unwrap_or(0),
            child_count: self.0.child_count(item.id).unwrap_or(0),
            link_target: text_bytes(link),
            link_target_length: link.len(),
        })
    }

    pub(crate) fn child(&self, parent: u64, index: usize) -> Option<u64> {
        Some(self.0.child(number(parent)?, index)?.get() as u64)
    }

    pub(crate) fn lookup(&self, parent: u64, name: &str) -> Option<u64> {
        Some(self.0.lookup(number(parent)?, name)?.get() as u64)
    }

    pub(crate) fn for_entry(&self, entry: u64) -> Option<u64> {
        Some(self.0.for_entry(EntryId::new(entry))?.get() as u64)
    }

    pub(crate) fn omission_count(&self) -> usize {
        self.0.omissions().len()
    }

    pub(crate) fn omission(&self, index: usize) -> Option<ArcforgeFolderOmission> {
        let (entry, why) = self.0.omissions().nth(index)?;
        let reason = match why {
            FolderOmission::UnsupportedLink => ArcforgeOmission::UnsupportedLink,
            FolderOmission::DuplicateDirectory => ArcforgeOmission::DuplicateDirectory,
            FolderOmission::SpecialFile => ArcforgeOmission::SpecialFile,
            FolderOmission::UnsafePath => ArcforgeOmission::UnsafePath,
            FolderOmission::UnresolvedName => ArcforgeOmission::UnresolvedName,
            _ => ArcforgeOmission::Other,
        };
        Some(ArcforgeFolderOmission {
            entry_id: entry.get(),
            reason,
        })
    }
}
