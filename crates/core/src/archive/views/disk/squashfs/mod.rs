//! SquashFS 4.0. The superblock says where the tables are. The tree starts at
//! the root inode, and each directory refers to the inodes of its files.
mod attributes;
mod files;
mod nodes;
mod options;
pub(super) mod program;
mod table;

use super::super::index::{Index, Piece, Span, bad, le16, le32, le64};
use super::packed::Codec;
use super::{ArchiveError, be16};
use table::Blocks;

const HEADER: u64 = 96;
/// The position of a table that the image does not have.
const ABSENT: u64 = u64::MAX;
const HAS_OPTIONS: u64 = 0x400;

fn compressor(id: u64) -> Option<(Codec, &'static str)> {
    Some(match id {
        1 => (Codec::Zlib, "gzip (zlib)"),
        2 => (Codec::Lzma, "lzma"),
        3 => (Codec::Lzo, "lzo"),
        4 => (Codec::Xz, "xz"),
        5 => (Codec::Lz4, "lz4"),
        6 => (Codec::Zstd, "zstd"),
        _ => return None,
    })
}

/// Versions before 4.0 are in the byte order of the machine that wrote them,
/// with the version at the same place.
fn check_version(b: &[u8]) -> Result<(), ArchiveError> {
    let little = &b[..4] == b"hsqs";
    let number = |at| if little { le16(b, at) } else { be16(b, at) };
    let (major, minor) = (number(28), number(30));
    if little && (major, minor) == (4, 0) {
        return Ok(());
    }
    Err(ArchiveError::Unsupported(if major == 4 && !little {
        "This SquashFS image is in big-endian order, which version 4.0 does not define.".into()
    } else if (1..4).contains(&major) {
        format!(
            "This is a SquashFS {major}.{minor} image, from before squashfs-tools 4.0. ArcForge reads SquashFS 4.0."
        )
    } else {
        format!("SquashFS version {major}.{minor} is unknown. ArcForge reads SquashFS 4.0.")
    }))
}

pub(super) fn read(ix: &mut Index<'_>, area: Span, b: &[u8]) -> Result<(), ArchiveError> {
    area.part(0, HEADER)?;
    check_version(b)?;
    let method = le16(b, 20);
    let Some((codec, method)) = compressor(method) else {
        return Err(ArchiveError::Unsupported(format!(
            "SquashFS compression method {method} is unknown."
        )));
    };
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
    if count == 0 || owners == 0 {
        return Err(bad("invalid SquashFS table counts"));
    }
    ix.check_count(count - 1)?;
    let used = area
        .part(0, le64(b, 40))
        .map_err(|_| bad("the SquashFS image ends before its recorded length"))?;
    let (nodes, dirs) = (le64(b, 64), le64(b, 72));
    if nodes < HEADER || dirs <= nodes || dirs > used.len {
        return Err(bad("invalid SquashFS table locations"));
    }
    let mut blocks = Blocks::new(codec);
    let ids = blocks.lookup(ix, used, le64(b, 48), owners * 4)?;
    let tails = blocks.lookup(ix, used, le64(b, 80), fragments * 16)?;
    // Only a server that exports the volume needs this table. Its start is one
    // of the places where the directories can end.
    let exports = le64(b, 88);
    let exports = if exports == ABSENT {
        ABSENT
    } else {
        le64(&ix.read(used.part(exports, 8)?)?, 0)
    };
    let attributes = attributes::Attributes::open(ix, &mut blocks, used, le64(b, 56))?;
    // Without a file there is no list of names, and the next table starts
    // where the directories do.
    let end = [ids.first, tails.first, exports, attributes.first, used.len]
        .into_iter()
        .filter(|at| *at >= dirs)
        .fold(used.len, u64::min);
    let files = files::Files::new(ix, Span::whole(nodes), codec, page, &tails.data)?;
    let nodes = blocks.table(ix, used.part(nodes, dirs - nodes)?)?;
    let dirs = blocks.table(ix, used.part(dirs, end - dirs)?)?;
    nodes::Tree {
        count,
        root: le64(b, 32),
        ids: &ids.data,
        nodes: &nodes,
        dirs: &dirs,
        files,
        attributes,
        unreadable: 0,
        names: Default::default(),
    }
    .list(ix)?;
    ix.fact("File system", "SquashFS 4.0");
    ix.fact("Block size", page.to_string());
    ix.fact("Fragments", fragments.to_string());
    ix.fact("Compression", method);
    if le16(b, 24) & HAS_OPTIONS != 0 {
        options::read(ix, used, codec)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::files::CHECKED;
    use crate::archive::{ArchiveLimits, CancellationToken, FilenamePolicy, open_archive};

    /// 3,000 names of a file of 65,536 blocks. Its blocks are read for the first
    /// name, and at most once more for the others.
    #[test]
    fn a_file_with_many_names_is_checked_once() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/disk/squashfs/many-names.sqfs");
        CHECKED.with(|count| count.set(0));
        let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
        let doc = open_archive(&path, &policy, &limits, &CancellationToken::new()).unwrap();
        assert_eq!(doc.entries.len(), 3000);
        assert!(doc.entries.iter().all(|entry| entry.size == 256 << 20));
        assert_eq!(CHECKED.with(std::cell::Cell::get), 2 * 65_536);
    }
}
