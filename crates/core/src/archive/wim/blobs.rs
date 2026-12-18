//! The blob table of a part: one 50-byte entry for each resource, with the
//! SHA-1 of its decoded data. Files name their data by that hash, so files
//! with the same content share one resource.
//!
//! An entry of a solid resource has the size 4 GiB in place of its own, and
//! the entries of the data inside it give their place in the run of all solid
//! resources of the part, decoded one after another.

use super::super::ArchiveError;
use super::header::{RESOURCE_BYTES, Resource, u16_at, u32_at};

pub(super) const ENTRY_BYTES: usize = 50;

/// The original size that marks the entry of a solid resource.
const SOLID_SIZE: u64 = 1 << 32;

pub(super) type Sha1Hash = [u8; 20];

/// The hash of data that is not there: an empty file, or a folder.
pub(super) const NO_HASH: Sha1Hash = [0; 20];

/// One entry of the table, as stored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Record {
    pub resource: Resource,
    pub part: u16,
    pub references: u32,
    pub hash: Sha1Hash,
}

impl Record {
    fn parse(bytes: &[u8]) -> Self {
        Self {
            resource: Resource::parse(&bytes[..RESOURCE_BYTES]),
            part: u16_at(bytes, 24),
            references: u32_at(bytes, 26),
            hash: bytes[30..ENTRY_BYTES].try_into().expect("twenty bytes"),
        }
    }

    #[expect(dead_code, reason = "a written image needs it")]
    pub(super) fn bytes(&self) -> [u8; ENTRY_BYTES] {
        let mut bytes = [0; ENTRY_BYTES];
        bytes[..RESOURCE_BYTES].copy_from_slice(&self.resource.bytes());
        bytes[24..26].copy_from_slice(&self.part.to_le_bytes());
        bytes[26..30].copy_from_slice(&self.references.to_le_bytes());
        bytes[30..].copy_from_slice(&self.hash);
        bytes
    }

    /// Whether this is the entry of a solid resource rather than of data.
    pub(super) fn is_solid_resource(&self) -> bool {
        self.resource.is_solid() && self.resource.original == SOLID_SIZE
    }

    /// The size of the data: data in a solid resource has no size before and
    /// after compression, only its own.
    pub(super) fn size(&self) -> u64 {
        if self.resource.is_solid() {
            self.resource.stored
        } else {
            self.resource.original
        }
    }
}

/// The entries of `table`, the decoded blob table of the part `name`.
pub(super) fn parse(
    table: &[u8],
    name: &str,
    cancel: &dyn Fn() -> Result<(), ArchiveError>,
) -> Result<Vec<Record>, ArchiveError> {
    let (entries, rest) = table.as_chunks::<ENTRY_BYTES>();
    if !rest.is_empty() {
        return Err(ArchiveError::InvalidArchive(format!(
            "the blob table of “{name}” has {} bytes, which is not a whole number of {ENTRY_BYTES}-byte entries",
            table.len()
        )));
    }
    let mut records = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        if index % 4096 == 0 {
            cancel()?;
        }
        records.push(Record::parse(entry));
    }
    Ok(records)
}
