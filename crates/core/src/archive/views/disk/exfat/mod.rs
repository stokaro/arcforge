//! exFAT 1.0 with one allocation table. A file or folder is a set of records
//! with a checksum. What is wrong with one set is said there, and the others
//! are read.
mod boot;
mod items;

use super::super::index::{Index, Span, bad, le16, le32, le64};
use super::ArchiveError;
use super::fat::links::{Layout, Links};
use super::fat::tree::{self, Tree};
use items::Items;

pub(super) fn read(ix: &mut Index<'_>, image: Span, head: &[u8]) -> Result<(), ArchiveError> {
    let b = boot::region(ix, image, head)?;
    let sector = 1u64 << b[108];
    let unit = sector << b[109];
    if b[105] != 1 || b[110] != 1 {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads exFAT 1.0 with one allocation table.".into(),
        ));
    }
    let volume = Span {
        at: image.at,
        len: le64(&b, 72)
            .checked_mul(sector)
            .filter(|len| image.at.checked_add(*len).is_some())
            .ok_or_else(|| bad("invalid exFAT volume length"))?,
    };
    let table = volume.table(le32(&b, 80) * sector, le32(&b, 84), sector)?;
    let heap = volume.table(le32(&b, 88) * sector, le32(&b, 92), unit)?;
    if table.at - volume.at < 24 * sector || heap.at < table.end() {
        return Err(bad("invalid exFAT volume layout"));
    }
    let links = Links::new(ix, Layout::ExFat, heap, table, None, unit, image.end())?;
    ix.fact("File system", "exFAT 1.0");
    ix.fact("Sector size", sector.to_string());
    ix.fact("Cluster size", unit.to_string());
    // The checksum of the region leaves these marks out, so only the first
    // region has the present ones.
    let flags = le16(head, 106);
    tree::state(ix, flags & 2 != 0, flags & 4 != 0);
    let mut tree = Tree::new(links);
    let top = tree.place(ix, le32(&b, 96), None, false)?;
    tree.top(ix, top)?;
    let mut items = Items::default();
    while let Some(folder) = tree.next(ix) {
        items.list(ix, &mut tree, &folder)?;
    }
    items.report(ix, &tree, image.end())?;
    tree.report(ix, volume.end())
}
