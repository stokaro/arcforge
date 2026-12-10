//! A `.DS_Store` writer, so a disk image opens in Finder with its window
//! laid out without Finder ever writing the file.
//!
//! The file is a buddy-allocated store ("Bud1") that holds a B-tree of
//! records. Each record names a file in the folder (or `.` for the folder
//! itself), a four-character property and a typed value. ArcForge writes a
//! handful of records, which fit one leaf node:
//!
//! - addresses `0..32`: the store header;
//! - `0x20`: the B-tree's master block ("DSDB"), 32 bytes;
//! - `0x800`: the allocator's bookkeeping block, 2 KiB;
//! - `0x1000`: the leaf node, 4 KiB.
//!
//! Addresses count from the fourth byte of the file. The bookkeeping block
//! lists every block and the free space between them, as Finder's own
//! allocator expects.

use crate::Result;

/// A record's typed value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Data {
    /// `long`: a 32-bit integer.
    Long(u32),
    /// `type`: a four-character code.
    Type([u8; 4]),
    /// `blob`: bytes, such as a binary property list or an icon location.
    Blob(Vec<u8>),
}

/// One record: the file it describes, the property and its value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Record {
    pub name: String,
    pub code: [u8; 4],
    pub data: Data,
}

impl Record {
    pub(crate) fn new(name: &str, code: &[u8; 4], data: Data) -> Self {
        Self {
            name: name.to_owned(),
            code: *code,
            data,
        }
    }

    fn encode(&self, bytes: &mut Vec<u8>) {
        let name: Vec<u16> = self.name.encode_utf16().collect();
        bytes.extend_from_slice(&(name.len() as u32).to_be_bytes());
        for unit in name {
            bytes.extend_from_slice(&unit.to_be_bytes());
        }
        bytes.extend_from_slice(&self.code);
        match &self.data {
            Data::Long(value) => {
                bytes.extend_from_slice(b"long");
                bytes.extend_from_slice(&value.to_be_bytes());
            }
            Data::Type(value) => {
                bytes.extend_from_slice(b"type");
                bytes.extend_from_slice(value);
            }
            Data::Blob(value) => {
                bytes.extend_from_slice(b"blob");
                bytes.extend_from_slice(&(value.len() as u32).to_be_bytes());
                bytes.extend_from_slice(value);
            }
        }
    }
}

/// An `Iloc` value: where Finder centers an item's icon, in points from
/// the window's content origin at the top left.
pub(crate) fn icon_location(x: u32, y: u32) -> Data {
    let mut bytes = Vec::with_capacity(16);
    bytes.extend_from_slice(&x.to_be_bytes());
    bytes.extend_from_slice(&y.to_be_bytes());
    bytes.extend_from_slice(&[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0]);
    Data::Blob(bytes)
}

/// Finder's record order: by name without regard to case, then by code.
fn order(left: &Record, right: &Record) -> std::cmp::Ordering {
    let fold = |name: &str| -> Vec<u16> { name.to_lowercase().encode_utf16().collect() };
    fold(&left.name)
        .cmp(&fold(&right.name))
        .then_with(|| left.code.cmp(&right.code))
}

const MASTER: u32 = 0x20;
const BOOKKEEPING: u32 = 0x800;
const BOOKKEEPING_SIZE: u32 = 0x800;
const LEAF: u32 = 0x1000;
const LEAF_SIZE: u32 = 0x1000;
const HEADER_SIZE: u32 = 0x20;

/// The store of `records`, in Finder's order. Fails when they do not fit
/// one leaf node, or a name or code repeats.
pub(crate) fn encode(records: &[Record]) -> Result<Vec<u8>> {
    let mut sorted = records.to_vec();
    sorted.sort_by(order);
    if sorted
        .windows(2)
        .any(|pair| order(&pair[0], &pair[1]).is_eq())
    {
        return Err("a .DS_Store record repeats".into());
    }

    // Block numbers: the bookkeeping block, the master block, the leaf.
    let blocks = [
        (BOOKKEEPING, BOOKKEEPING_SIZE),
        (MASTER, 0x20),
        (LEAF, LEAF_SIZE),
    ];
    let mut leaf = Vec::new();
    leaf.extend_from_slice(&0_u32.to_be_bytes()); // A leaf has no children.
    leaf.extend_from_slice(&(sorted.len() as u32).to_be_bytes());
    for record in &sorted {
        record.encode(&mut leaf);
    }
    if leaf.len() > LEAF_SIZE as usize {
        return Err("the .DS_Store records do not fit one node".into());
    }

    let mut master = Vec::new();
    for value in [2_u32, 0, sorted.len() as u32, 1, 0x1000] {
        master.extend_from_slice(&value.to_be_bytes());
    }

    let mut bookkeeping = Vec::new();
    bookkeeping.extend_from_slice(&(blocks.len() as u32).to_be_bytes());
    bookkeeping.extend_from_slice(&0_u32.to_be_bytes());
    // Block addresses, padded to a multiple of 256 entries. An address is
    // the offset with the block's size, a power of two, in its low bits.
    for (offset, size) in blocks {
        bookkeeping.extend_from_slice(&(offset | size.trailing_zeros()).to_be_bytes());
    }
    bookkeeping.resize(8 + 256 * 4, 0);
    // The directory: the B-tree's name and its master block.
    bookkeeping.extend_from_slice(&1_u32.to_be_bytes());
    bookkeeping.push(4);
    bookkeeping.extend_from_slice(b"DSDB");
    bookkeeping.extend_from_slice(&1_u32.to_be_bytes());
    let mut used = vec![(0, HEADER_SIZE)];
    used.extend(blocks);
    for list in free_lists(&used) {
        bookkeeping.extend_from_slice(&(list.len() as u32).to_be_bytes());
        for offset in list {
            bookkeeping.extend_from_slice(&offset.to_be_bytes());
        }
    }
    assert!(bookkeeping.len() <= BOOKKEEPING_SIZE as usize);

    let end = blocks
        .iter()
        .map(|(offset, size)| offset + size)
        .max()
        .unwrap_or(HEADER_SIZE);
    let mut file = vec![0_u8; 4 + end as usize];
    file[..4].copy_from_slice(&1_u32.to_be_bytes());
    let header = &mut file[4..4 + HEADER_SIZE as usize];
    header[..4].copy_from_slice(b"Bud1");
    header[4..8].copy_from_slice(&BOOKKEEPING.to_be_bytes());
    header[8..12].copy_from_slice(&BOOKKEEPING_SIZE.to_be_bytes());
    header[12..16].copy_from_slice(&BOOKKEEPING.to_be_bytes());
    for (offset, content) in [
        (MASTER, &master),
        (BOOKKEEPING, &bookkeeping),
        (LEAF, &leaf),
    ] {
        let start = 4 + offset as usize;
        file[start..start + content.len()].copy_from_slice(content);
    }
    Ok(file)
}

/// The buddy allocator's free blocks around the `used` ones, by size: list
/// `n` holds the offsets of free blocks of 2^n bytes in the 2 GiB space.
fn free_lists(used: &[(u32, u32)]) -> Vec<Vec<u32>> {
    fn visit(offset: u64, level: u32, used: &[(u32, u32)], lists: &mut [Vec<u32>]) {
        let size = 1_u64 << level;
        let overlapping = used.iter().any(|&(start, length)| {
            u64::from(start) < offset + size && offset < u64::from(start) + u64::from(length)
        });
        if !overlapping {
            lists[level as usize].push(offset as u32);
        } else if !used
            .iter()
            .any(|&(start, length)| u64::from(start) == offset && u64::from(length) == size)
            && level > 5
        {
            visit(offset, level - 1, used, lists);
            visit(offset + size / 2, level - 1, used, lists);
        }
    }
    let mut lists = vec![Vec::new(); 32];
    visit(0, 31, used, &mut lists);
    for list in &mut lists {
        list.sort_unstable();
    }
    lists
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records() -> Vec<Record> {
        vec![
            Record::new("ArcForge.app", b"Iloc", icon_location(160, 190)),
            Record::new(".", b"vSrn", Data::Long(1)),
            Record::new("Applications", b"Iloc", icon_location(480, 190)),
            Record::new(".", b"bwsp", Data::Blob(b"bplist00".to_vec())),
            Record::new(".", b"vstl", Data::Type(*b"icnv")),
        ]
    }

    #[test]
    fn records_are_sorted_as_finder_sorts_them() -> Result<()> {
        let mut sorted = records();
        sorted.sort_by(order);
        let keys: Vec<(&str, &[u8; 4])> = sorted
            .iter()
            .map(|record| (record.name.as_str(), &record.code))
            .collect();
        assert_eq!(
            keys,
            [
                (".", b"bwsp"),
                (".", b"vSrn"),
                (".", b"vstl"),
                ("Applications", b"Iloc"),
                ("ArcForge.app", b"Iloc"),
            ]
        );
        // Case does not order names.
        let mut mixed = [
            Record::new("b", b"Iloc", Data::Long(0)),
            Record::new("A", b"Iloc", Data::Long(0)),
        ];
        mixed.sort_by(order);
        assert_eq!(mixed[0].name, "A");
        let mut repeated = records();
        repeated.push(Record::new("arcforge.APP", b"Iloc", icon_location(1, 1)));
        assert!(encode(&repeated).is_err());
        Ok(())
    }

    #[test]
    fn the_store_has_the_buddy_layout_finder_reads() -> Result<()> {
        let file = encode(&records())?;
        assert_eq!(file.len(), 4 + 0x2000);
        assert_eq!(&file[..8], b"\0\0\0\x01Bud1");
        let word =
            |address: usize| u32::from_be_bytes(file[4 + address..8 + address].try_into().unwrap());
        assert_eq!((word(4), word(8), word(12)), (0x800, 0x800, 0x800));
        // Three blocks: the bookkeeping block, the master and the leaf.
        assert_eq!(word(0x800), 3);
        assert_eq!(
            (word(0x808), word(0x80c), word(0x810)),
            (0x80b, 0x25, 0x100c)
        );
        // The directory names the master block, block 1.
        let directory = 0x800 + 8 + 1024;
        assert_eq!(word(directory), 1);
        assert_eq!(&file[4 + directory + 4..4 + directory + 9], b"\x04DSDB");
        assert_eq!(word(directory + 9), 1);
        // The master: root node 2, no internal levels, five records, one
        // node, 4 KiB pages.
        assert_eq!(
            [word(0x20), word(0x24), word(0x28), word(0x2c), word(0x30)],
            [2, 0, 5, 1, 0x1000]
        );
        // The leaf: no children and five records, the first `.` `bwsp`.
        assert_eq!((word(0x1000), word(0x1004)), (0, 5));
        assert_eq!(word(0x1008), 1);
        assert_eq!(&file[4 + 0x100c..4 + 0x1016], b"\0.bwspblob");
        Ok(())
    }

    #[test]
    fn free_lists_cover_exactly_the_unused_space() {
        let used = [(0, 0x20), (0x20, 0x20), (0x800, 0x800), (0x1000, 0x1000)];
        let lists = free_lists(&used);
        // The header and the master fill the first 64 bytes.
        assert!(lists[5].is_empty());
        for (level, list) in lists.iter().enumerate().take(11).skip(6) {
            assert_eq!(list, &[1 << level], "level {level}");
        }
        // The bookkeeping block and the leaf leave no buddy of their size.
        assert!(lists[11].is_empty() && lists[12].is_empty());
        assert_eq!(lists[13], [0x2000]);
        assert_eq!(lists[14], [0x4000]);
        assert_eq!(lists[30], [0x4000_0000]);
        assert!(lists[31].is_empty());
        // Free and used blocks tile the whole space.
        let free: u64 = lists
            .iter()
            .enumerate()
            .map(|(level, list)| list.len() as u64 * (1 << level))
            .sum();
        let taken: u64 = used.iter().map(|&(_, size)| u64::from(size)).sum();
        assert_eq!(free + taken, 1 << 31);
    }

    #[test]
    fn icon_locations_carry_finder_s_trailing_marker() {
        assert_eq!(
            icon_location(160, 190),
            Data::Blob(vec![
                0, 0, 0, 160, 0, 0, 0, 190, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0
            ])
        );
    }
}
