//! The records of a folder. The index of a large folder is inside records
//! that name no file, so going through every block meets each name once.
use super::{le16, le32};

/// A name in a folder.
pub(super) struct Record<'a> {
    pub inode: u64,
    /// The type of the item, 0 when the folder does not say it.
    pub kind: u8,
    pub name: &'a [u8],
}

/// How the volume stores its records.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub block: u64,
    /// The second byte of the name length holds the type (`filetype`).
    pub typed: bool,
}

impl Layout {
    fn length(self, stored: u64) -> usize {
        // In blocks of 64 KiB, lengths are multiples of four, so the two low
        // bits hold the high ones, and a whole block is written as 65535 or 0.
        match stored as usize {
            len if self.block <= 0xffff => len,
            0 | 0xffff => 0x1_0000,
            len => (len & 0xfffc) | ((len & 3) << 16),
        }
    }
}

/// Whether a block of an indexed folder belongs to the index: one empty
/// record covers it.
pub(super) fn is_index(block: &[u8], layout: Layout) -> bool {
    le32(block, 0) == 0 && layout.length(le16(block, 4)) == block.len()
}

/// The names in `data`, up to the first record that is wrong, and whether
/// there is one.
pub(super) fn records(mut data: &[u8], layout: Layout) -> (Vec<Record<'_>>, bool) {
    let mut found = Vec::new();
    while !data.is_empty() {
        if data.len() < 8 {
            return (found, true);
        }
        let inode = le32(data, 0);
        let len = layout.length(le16(data, 4));
        let (name, kind) = if layout.typed {
            (usize::from(data[6]), data[7])
        } else {
            (le16(data, 6) as usize, 0)
        };
        if len < 8 + name || len > data.len() || !len.is_multiple_of(4) {
            return (found, true);
        }
        if inode != 0 {
            if name == 0 || name > 255 {
                return (found, true);
            }
            found.push(Record {
                inode,
                kind,
                name: &data[8..8 + name],
            });
        }
        data = &data[len..];
    }
    (found, false)
}
