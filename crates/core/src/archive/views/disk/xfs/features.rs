//! The features of a volume, by the names that mkfs.xfs and the documents
//! give them.
use super::super::super::super::ArchiveError;

/// Bits of the version field of version 4.
pub(super) const FOLDERS_2: u64 = 0x2000;
pub(super) const MORE_BITS: u64 = 0x8000;
/// Bits of the second field of version 4.
pub(super) const TYPES_4: u64 = 0x200;
/// Files can share blocks.
pub(super) const REFLINK: u64 = 1 << 2;
/// The types of items are in folders.
pub(super) const TYPES: u64 = 1;
pub(super) const META_UUID: u64 = 1 << 2;
pub(super) const NEEDS_REPAIR: u64 = 1 << 4;

const READ_ONLY: [&str; 4] = ["finobt", "rmapbt", "reflink", "inobtcount"];
const INCOMPATIBLE: [&str; 11] = [
    "ftype",
    "sparse",
    "metauuid",
    "bigtime",
    "needsrepair",
    "nrext64",
    "exchange",
    "parent",
    "metadir",
    "zoned",
    "zonegaps",
];

/// Refuse a volume with a feature that changes the layout in an unknown way.
pub(super) fn require_known(incompatible: u64) -> Result<(), ArchiveError> {
    let unknown = incompatible >> INCOMPATIBLE.len();
    if unknown == 0 {
        return Ok(());
    }
    let bit = 1u64 << (unknown.trailing_zeros() as usize + INCOMPATIBLE.len());
    Err(ArchiveError::Unsupported(format!(
        "This XFS volume uses the feature 0x{bit:x}, which ArcForge does not know."
    )))
}

pub(super) fn list(read_only: u64, incompatible: u64) -> Vec<String> {
    let mut found = Vec::new();
    for (bits, names) in [(read_only, &READ_ONLY[..]), (incompatible, &INCOMPATIBLE)] {
        for bit in (0..64).filter(|bit| bits >> bit & 1 != 0) {
            let name = names.get(bit).map(|name| (*name).to_owned());
            found.push(name.unwrap_or_else(|| format!("0x{:x}", 1u64 << bit)));
        }
    }
    found
}
