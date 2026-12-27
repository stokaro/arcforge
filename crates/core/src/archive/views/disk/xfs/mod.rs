//! Read XFS volumes of the versions 4 and 5. The volume is read as it is: the
//! log is not replayed and nothing is repaired. Written from the document "XFS
//! Algorithms & Data Structures", and from what `xfs_db` shows.
mod attributes;
mod extents;
mod features;
mod folder;
mod inode;
mod log;
mod volume;

use super::super::index::{Index, Piece, Span, bad, le32};
use super::filesystem::apart;
use super::tree::{self, Facts, Part};
use super::{be16, be32, be64, crc32c};
use crate::archive::{ArchiveError, FormatDetail};
use inode::Inode;
use volume::Volume;

pub(super) fn identify(sector: &[u8]) -> bool {
    let is_size = |size: u64, least: u64| size.is_power_of_two() && (least..=65536).contains(&size);
    sector.len() >= 512
        && sector.starts_with(b"XFSB")
        && is_size(be32(sector, 4), 512)
        && is_size(be16(sector, 102), 512)
}

/// The CRC-32C of a record that has it at `at`, stored as little endian.
fn is_sound(record: &[u8], at: usize) -> bool {
    let state = crc32c(u32::MAX, &record[..at]);
    let state = crc32c(crc32c(state, &[0; 4]), &record[at + 4..]);
    u64::from(!state) == le32(record, at)
}

pub(super) fn read(ix: &mut Index<'_>, image: Span) -> Result<(), ArchiveError> {
    let mut volume = Volume::read(ix, image)?;
    let top = volume.top;
    // A folder block, and the blocks of a map from its root to a leaf.
    let scratch = volume.folder_block + 12 * volume.block;
    let items = ix.with_scratch(scratch, |ix| tree::list(ix, &mut volume, top))?;
    volume.claims.mark(ix, &items, top, "blocks")
}

impl tree::Volume for Volume {
    type Id = u64;
    type Node = Inode;
    type Folder = folder::Folder;

    fn node(&mut self, ix: &mut Index<'_>, id: u64) -> Result<Inode, ArchiveError> {
        Inode::read(ix, self, id)
    }

    fn facts(&self, node: &Inode) -> Facts {
        node.facts(self)
    }

    fn number(id: u64) -> String {
        id.to_string()
    }

    fn folder(&mut self, ix: &mut Index<'_>, node: &Inode) -> Result<folder::Folder, ArchiveError> {
        folder::Folder::open(ix, self, node)
    }

    fn names(
        &mut self,
        ix: &mut Index<'_>,
        folder: &mut folder::Folder,
    ) -> Result<Option<Part<u64>>, ArchiveError> {
        folder.next(ix, self)
    }

    fn contents(
        &mut self,
        ix: &mut Index<'_>,
        node: &Inode,
        first: bool,
    ) -> Result<Vec<Piece>, ArchiveError> {
        extents::contents(ix, self, node, first)
    }

    fn target(
        &mut self,
        ix: &mut Index<'_>,
        node: &Inode,
        first: bool,
    ) -> Result<Vec<u8>, ArchiveError> {
        extents::target(ix, self, node, first)
    }
}
