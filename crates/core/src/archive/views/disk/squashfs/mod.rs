//! SquashFS 4.0, little-endian, zlib or stored blocks. Reconstruct the
//! table boundaries from the end of the image before following any inode.
mod files;
mod nodes;
mod table;

use super::super::index::{Index, Piece, Span, bad, le16, le32};
use super::ArchiveError;

fn wide(data: &[u8], at: usize) -> u64 {
    le32(data, at) | (le32(data, at + 4) << 32)
}

pub(super) fn read(ix: &mut Index<'_>, area: Span, b: &[u8]) -> Result<(), ArchiveError> {
    area.part(0, 96)?;
    if &b[..4] != b"hsqs" || le16(b, 28) != 4 || le16(b, 30) != 0 {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads little-endian SquashFS 4.0 images.".into(),
        ));
    }
    let codec = le16(b, 20);
    if codec != 1 {
        return Err(ArchiveError::Unsupported(format!(
            "SquashFS compression method {codec} is not supported. Choose a gzip image."
        )));
    }
    let flags = le16(b, 24);
    if flags & !0xbfb != 0 || wide(b, 56) != u64::MAX {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads SquashFS without extended attributes or custom compressor options."
                .into(),
        ));
    }
    let page = le32(b, 12);
    if !(4096..=1 << 20).contains(&page)
        || !page.is_power_of_two()
        || le16(b, 22) != u64::from(page.ilog2())
    {
        return Err(bad("invalid SquashFS block size"));
    }
    let count = le32(b, 4);
    let fragments = le32(b, 16);
    let owners = le16(b, 26);
    if count == 0 || owners == 0 || fragments > count || (flags & 16 != 0 && fragments != 0) {
        return Err(bad("invalid SquashFS table counts"));
    }
    ix.check_count(count - 1)?;
    let mut end = area.part(0, wide(b, 40))?.end();
    let nodes = wide(b, 64);
    let dirs = wide(b, 72);
    if nodes < 96 || dirs <= nodes || dirs > end {
        return Err(bad("invalid SquashFS table locations"));
    }
    let ids = table::indexed(ix, &mut end, wide(b, 48), owners * 4)?;
    let exports = wide(b, 88);
    if (exports != u64::MAX) != (flags & 128 != 0) {
        return Err(bad("invalid SquashFS export flag"));
    }
    let indices = if exports != u64::MAX {
        table::indexed(ix, &mut end, exports, count * 8)?
    } else {
        Vec::new()
    };
    let raw = table::indexed(ix, &mut end, wide(b, 80), fragments * 16)?;
    if end < dirs {
        return Err(bad("overlapping SquashFS tables"));
    }
    let mut files = files::Files::new(ix, nodes, page, &raw)?;
    let nodes = table::Table::read(ix, area.part(nodes, dirs - nodes)?)?;
    let dirs = table::Table::read(ix, area.part(dirs, end - dirs)?)?;
    nodes::Tree {
        count,
        page,
        root: wide(b, 32),
        ids: &ids,
        indices: &indices,
        nodes: &nodes,
        dirs: &dirs,
    }
    .list(ix, &mut files)?;
    ix.fact("File system", "SquashFS 4.0");
    ix.fact("Block size", page.to_string());
    ix.fact("Fragments", fragments.to_string());
    ix.fact("Compression", "gzip (zlib)");
    Ok(())
}
