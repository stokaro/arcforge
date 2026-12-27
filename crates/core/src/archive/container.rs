//! A provider-neutral view of an opened archive's entries.
//!
//! [`ArchiveEntry`] keeps the ZIP-shaped fields the ZIP reader and writer
//! need. Its [`EntryFacts`] say what the provider actually recorded, so a
//! format without sizes or checksums reports them as unknown rather than
//! zero. [`container_listing`] adds parentage and explicit synthetic folders
//! for paths whose parent has no record of its own.
//!
//! Entry IDs are dense record ordinals scoped to one snapshot. An
//! [`EntryRef`] binds an ID to that snapshot and its source revision:
//! filename reinterpretation and display views keep the snapshot, so the
//! reference stays valid; reopening or saving makes a new snapshot, so old
//! references are refused instead of naming a different record.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde::Serialize;

use super::{
    ArchiveEntry, ArchiveError, ArchiveSnapshot, EntryId, EntryKind, FilenameEncoding,
    ModifiedTime, NameProvenance, NameState,
};

pub const CONTAINER_SCHEMA: &str = "arcforge.container-entries";
pub const CONTAINER_SCHEMA_VERSION: u32 = 1;

/// What a provider recorded for an entry. `None` means the format, or this
/// record, does not state the value; it never stands for zero.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct EntryFacts {
    pub size: Option<u64>,
    pub packed_size: Option<u64>,
    /// Checks the format records for the stored payload.
    pub checksums: Vec<EntryChecksum>,
    /// The codec identity, as in the format's support record.
    pub codec: Option<String>,
}

/// The name a codec identity from [`EntryFacts::codec`] is shown with.
pub fn codec_label(id: &str) -> Cow<'_, str> {
    Cow::Borrowed(match id {
        "stored" => "Stored",
        "deflate" => "Deflate",
        "deflate64" => "Deflate64",
        "bzip2" => "bzip2",
        "lzma" => "LZMA",
        "lzma2" => "LZMA2",
        "xz" => "XZ",
        "lz4" => "LZ4",
        "lzo" => "LZO",
        "zstd" => "Zstandard",
        "brotli" => "Brotli",
        "lzw" => "LZW",
        "ppmd" => "PPMd",
        // The methods of LHA, LArc and PMarc (#76, #998), as the programs
        // name them. LHARK's own method has the name of LHA's -lh7-, and
        // LArc's -lz4- is not the LZ4 of Apple Archive.
        "lh0" => "-lh0- (stored)",
        "lh1" => "-lh1-",
        "lh2" => "-lh2-",
        "lh3" => "-lh3-",
        "lh4" => "-lh4-",
        "lh5" => "-lh5-",
        "lh6" => "-lh6-",
        "lh7" => "-lh7-",
        "lhx" => "-lhx-",
        "lhark" => "-lh7- (LHARK)",
        "lzs" => "-lzs-",
        "larc-lz4" => "-lz4- (stored)",
        "lz5" => "-lz5-",
        "pm0" => "-pm0- (stored)",
        "pm1" => "-pm1-",
        "pm2" => "-pm2-",
        // Microsoft Cabinet's own methods (#86).
        "mszip" => "MSZIP",
        "lzx" => "LZX",
        "quantum" => "Quantum",
        // The other methods of WIM (#87).
        "xpress" => "XPRESS",
        "lzms" => "LZMS",
        // Compressed clusters of NTFS (#1098).
        "lznt1" => "LZNT1",
        // RAR's compression generations, as RAR itself names them.
        "rar13" => "RAR 1.3",
        "rar15" => "RAR 1.5",
        "rar20" => "RAR 2.0",
        "rar29" => "RAR 2.9",
        "rar5" => "RAR 5",
        "rar7" => "RAR 7",
        other => {
            return other
                .strip_prefix("zip-method-")
                .map_or(Cow::Borrowed(other), |method| {
                    Cow::Owned(format!("Method {method}"))
                });
        }
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChecksumAlgorithm {
    /// CRC-16/ARC as stored in an LHA member header.
    Crc16,
    Crc32,
    /// RAR 5's optional BLAKE2sp file hash.
    Blake2sp,
    /// The hash WIM names each file's data by.
    Sha1,
    /// The hash of a file in an InstallShield cabinet.
    Md5,
    /// The hash of a file in an ASAR archive.
    Sha256,
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(2 * bytes.len());
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// A recorded check value. Recorded values are claims of the archive; a
/// read verifies the payload against them.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EntryChecksum {
    pub algorithm: ChecksumAlgorithm,
    /// Lowercase hexadecimal, most significant byte first.
    pub value: String,
}

impl EntryChecksum {
    pub fn crc32(value: u32) -> Self {
        Self {
            algorithm: ChecksumAlgorithm::Crc32,
            value: format!("{value:08x}"),
        }
    }

    pub fn blake2sp(value: &[u8; 32]) -> Self {
        Self {
            algorithm: ChecksumAlgorithm::Blake2sp,
            value: hex(value),
        }
    }

    pub fn md5(value: &[u8; 16]) -> Self {
        Self {
            algorithm: ChecksumAlgorithm::Md5,
            value: hex(value),
        }
    }

    pub fn sha1(value: &[u8; 20]) -> Self {
        Self {
            algorithm: ChecksumAlgorithm::Sha1,
            value: hex(value),
        }
    }

    pub fn sha256(value: &[u8; 32]) -> Self {
        Self {
            algorithm: ChecksumAlgorithm::Sha256,
            value: hex(value),
        }
    }
}

impl ArchiveEntry {
    /// The uncompressed size the provider recorded; `None` when unknown.
    /// Display and totals read this, never the ZIP-shaped `size` field.
    pub fn recorded_size(&self) -> Option<u64> {
        self.container.size
    }

    pub fn recorded_packed_size(&self) -> Option<u64> {
        self.container.packed_size
    }

    /// The recorded CRC-32, when the format stores one for this entry.
    pub fn recorded_crc32(&self) -> Option<u32> {
        self.container
            .checksums
            .iter()
            .find(|checksum| checksum.algorithm == ChecksumAlgorithm::Crc32)
            .and_then(|checksum| u32::from_str_radix(&checksum.value, 16).ok())
    }
}

/// An entry ID bound to the snapshot and source revision it came from.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EntryRef {
    pub snapshot: String,
    pub metadata_revision: String,
    pub provider: String,
    pub provider_version: String,
    pub entry: EntryId,
}

impl ArchiveSnapshot {
    /// A reference to `id` that only this snapshot resolves.
    pub fn entry_ref(&self, id: EntryId) -> Option<EntryRef> {
        self.entry(id)?;
        Some(EntryRef {
            snapshot: self.id.clone(),
            metadata_revision: self.metadata_revision.clone(),
            provider: self.capabilities().provider.clone(),
            provider_version: self.capabilities().provider_version.clone(),
            entry: id,
        })
    }

    /// The entry a reference names, or `StaleEntryReference` when it came
    /// from another snapshot, source revision or provider.
    pub fn resolve(&self, reference: &EntryRef) -> Result<&ArchiveEntry, ArchiveError> {
        let capabilities = self.capabilities();
        if reference.snapshot != self.id
            || reference.metadata_revision != self.metadata_revision
            || reference.provider != capabilities.provider
            || reference.provider_version != capabilities.provider_version
        {
            return Err(ArchiveError::StaleEntryReference(reference.entry));
        }
        self.entry(reference.entry)
            .ok_or(ArchiveError::EntryNotFound(reference.entry))
    }
}

/// A listed node: a provider record, or a folder the listing infers.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum ContainerId {
    Record(EntryId),
    /// Ordinal of an inferred folder, scoped to one listing.
    Synthetic(u64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryOrigin {
    /// A record the provider read from the archive.
    Recorded,
    /// A folder implied by entry paths; the archive has no record for it.
    SyntheticFolder,
}

#[derive(Clone, Debug, Serialize)]
pub struct ContainerEntry {
    pub id: ContainerId,
    /// `None` at the root, and for a record whose name is not resolved to
    /// a safe path: it has no place in the tree until a name is chosen.
    pub parent: Option<ContainerId>,
    pub origin: EntryOrigin,
    pub kind: EntryKind,
    /// The resolved path without a trailing slash, when there is one.
    pub path: Option<String>,
    /// What to show, which may be an escaped byte view.
    pub display: String,
    /// The recorded name bytes; absent for a synthetic folder.
    pub raw_name_hex: Option<String>,
    pub name_state: Option<NameState>,
    pub name_provenance: Option<NameProvenance>,
    pub name_encoding: Option<FilenameEncoding>,
    pub size: Option<u64>,
    pub packed_size: Option<u64>,
    pub checksums: Vec<EntryChecksum>,
    pub codec: Option<String>,
    pub modified: ModifiedTime,
    /// Why the entry has no place in the tree, or what it collides with.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct EntryScope {
    pub snapshot: String,
    pub metadata_revision: String,
    pub provider: String,
    pub provider_version: String,
    pub format: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ContainerListing {
    pub schema: &'static str,
    pub version: u32,
    pub scope: EntryScope,
    /// Records in provider order, then synthetic folders in path order.
    pub entries: Vec<ContainerEntry>,
}

/// The entry's path when its name is resolved and is a plain relative
/// path: no empty, `.` or `..` component, no leading slash, no backslash
/// and no control character. Other names have no place in the tree.
fn resolved_path(entry: &ArchiveEntry) -> Option<&str> {
    if entry.name.state != NameState::Resolved {
        return None;
    }
    let path = entry.name.display.as_str();
    let path = if entry.is_directory || entry.kind == EntryKind::Directory {
        path.strip_suffix('/').unwrap_or(path)
    } else {
        path
    };
    let plain = !path.is_empty()
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|component| !matches!(component, "" | "." | ".."));
    plain.then_some(path)
}

fn is_folder(entry: &ArchiveEntry) -> bool {
    entry.is_directory || entry.kind == EntryKind::Directory
}

fn parent_path(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(parent, _)| parent)
}

/// The provider-neutral listing of `snapshot`. A folder path with several
/// directory records is the parent of its children through the first one;
/// the other records stay listed with their own IDs.
pub fn container_listing(snapshot: &ArchiveSnapshot) -> ContainerListing {
    let mut folders: BTreeMap<&str, ContainerId> = BTreeMap::new();
    for entry in &snapshot.entries {
        if is_folder(entry)
            && let Some(path) = resolved_path(entry)
        {
            folders.entry(path).or_insert(ContainerId::Record(entry.id));
        }
    }
    // Every ancestor without a record becomes one synthetic folder.
    let mut missing = std::collections::BTreeSet::new();
    for entry in &snapshot.entries {
        let mut current = resolved_path(entry).and_then(parent_path);
        while let Some(path) = current.filter(|path| !path.is_empty()) {
            if folders.contains_key(path) || !missing.insert(path) {
                break;
            }
            current = parent_path(path);
        }
    }
    for (ordinal, path) in missing.iter().enumerate() {
        folders.insert(path, ContainerId::Synthetic(ordinal as u64));
    }
    let parent_of = |path: Option<&str>| -> Option<ContainerId> {
        path.and_then(parent_path)
            .filter(|parent| !parent.is_empty())
            .and_then(|parent| folders.get(parent).copied())
    };
    let mut entries: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| {
            let path = resolved_path(entry);
            ContainerEntry {
                id: ContainerId::Record(entry.id),
                parent: parent_of(path),
                origin: EntryOrigin::Recorded,
                kind: entry.kind,
                path: path.map(str::to_owned),
                display: entry.name.display.clone(),
                raw_name_hex: Some(entry.raw_name_hex.clone()),
                name_state: Some(entry.name.state),
                name_provenance: Some(entry.name.provenance),
                name_encoding: entry.name.encoding,
                size: entry.container.size,
                packed_size: entry.container.packed_size,
                checksums: entry.container.checksums.clone(),
                codec: entry.container.codec.clone(),
                modified: entry.modified_time,
                warnings: if path.is_none()
                    && entry.name.state == NameState::Resolved
                    && !entry.is_top_folder()
                {
                    vec![
                        "The name is not a plain relative path, so the entry has no folder.".into(),
                    ]
                } else {
                    Vec::new()
                },
            }
        })
        .collect();
    let files: std::collections::BTreeSet<&str> = snapshot
        .entries
        .iter()
        .filter(|entry| !is_folder(entry))
        .filter_map(resolved_path)
        .collect();
    entries.extend(
        missing
            .iter()
            .enumerate()
            .map(|(ordinal, path)| ContainerEntry {
                id: ContainerId::Synthetic(ordinal as u64),
                parent: parent_of(Some(path)),
                origin: EntryOrigin::SyntheticFolder,
                kind: EntryKind::Directory,
                path: Some((*path).to_owned()),
                display: format!("{path}/"),
                raw_name_hex: None,
                name_state: None,
                name_provenance: None,
                name_encoding: None,
                size: None,
                packed_size: None,
                checksums: Vec::new(),
                codec: None,
                modified: ModifiedTime::default(),
                warnings: if files.contains(path) {
                    vec!["A file record has the same path as this inferred folder.".into()]
                } else {
                    Vec::new()
                },
            }),
    );
    let capabilities = snapshot.capabilities();
    ContainerListing {
        schema: CONTAINER_SCHEMA,
        version: CONTAINER_SCHEMA_VERSION,
        scope: EntryScope {
            snapshot: snapshot.id.clone(),
            metadata_revision: snapshot.metadata_revision.clone(),
            provider: capabilities.provider.clone(),
            provider_version: capabilities.provider_version.clone(),
            format: capabilities.format.id.clone(),
        },
        entries,
    }
}
