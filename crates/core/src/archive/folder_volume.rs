//! A folder index as a read-only HFS+ volume, for a system that can attach a
//! disk image but no folder of ours.
//!
//! Nothing here decodes a file or keeps the volume. Each read computes the
//! part it asks for, or names the file that the bytes come from. The layout
//! follows Apple's Technical Note TN1150, "HFS Plus Volume Format". Why it is
//! HFS+: `docs/decisions/finder-archive-volume.md`.

mod catalog;
mod names;
#[cfg(test)]
mod tests;

use super::folder_index::{FolderIndex, FolderItem, ItemId};
use super::{ArchiveError, CancellationToken, EntryKind};
use catalog::{Catalog, NODE, Record};

/// Spotlight leaves a volume with this file alone.
const NO_INDEXING: &str = ".metadata_never_index";

const SMALLEST_BLOCK: u32 = 4096;
/// Every version of macOS mounts blocks up to this size.
const LARGEST_BLOCK: u32 = 65_536;
/// The volume header lies here and, as a copy, as far from the end.
const HEADER_AT: usize = 1024;
const EXTENTS_NODE: usize = 4096;
/// macOS reads up to here, and up to 526,848 bytes from the end, to find out
/// what kind of disk it has. A file there would have to be decoded.
const NO_FILES_BEFORE: u32 = 2 << 20;
const NO_FILES_AT_END: u32 = 1 << 20;
/// The first number that a volume can give to a file or folder.
const FIRST_ID: u32 = 16;
/// Seconds from 1904 to 1970.
const EPOCH: i64 = 2_082_844_800;

/// What a read of the volume returns. It can be shorter than asked.
#[derive(Debug, Eq, PartialEq)]
pub enum VolumePart {
    Bytes(Vec<u8>),
    /// These bytes come from a file of the index.
    File {
        item: ItemId,
        offset: u64,
        length: usize,
    },
}

/// How the volume presents itself.
#[derive(Clone, Copy, Debug)]
pub struct VolumeLabel<'a> {
    /// The name in Finder.
    pub name: &'a str,
    /// Tells volumes apart. Finder keeps previews by volume, file number and
    /// date, so every archive needs its own value.
    pub identity: u64,
    /// For items without a date of their own, in seconds since 1970.
    pub modified: i64,
}

pub struct FolderVolume {
    rows: Rows,
    catalog: Catalog,
    identity: u64,
    omitted: u64,
    block: u32,
    /// In blocks. The allocation map, the catalog, the files and the extents
    /// tree follow each other from block 1. The last block is the end.
    map: u32,
    tree: u32,
    extents: u32,
    total: u32,
}

/// The items of the index in the order of the volume. Row 0 is the root and
/// the row after the last item the file that turns indexing off.
struct Rows {
    index: FolderIndex,
    label: Vec<u16>,
    modified: i64,
    /// The children of all folders, sorted by name.
    children: Vec<u32>,
    /// Where the children of each row begin, and the end of the last ones.
    begins: Vec<u32>,
    /// The first block of each row's data after the start of all data, and
    /// the end. Hidden rows and folders take none.
    starts: Vec<u32>,
    /// The first block of all data.
    data: u32,
    /// Rows that the volume has. A folder that is left out takes everything
    /// in it along.
    shown: Vec<bool>,
}

fn too_large() -> ArchiveError {
    ArchiveError::Unsupported("The archive is too large for a disk image.".into())
}

/// The name of an item that the volume can show. It leaves out locked files,
/// files whose size is unknown until somebody decodes them, and names that do
/// not fit.
fn name_of(item: &FolderItem) -> Option<Vec<u16>> {
    let known = match item.kind {
        EntryKind::Directory => true,
        EntryKind::File => !item.encrypted && item.size.is_some() && item.data_entry.is_some(),
        _ => item.link_target().is_some(),
    };
    names::on_volume(item.name()).filter(|_| known)
}

impl FolderVolume {
    /// Lay the volume out. This visits every item but reads no file.
    pub fn new(
        index: FolderIndex,
        label: &VolumeLabel<'_>,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let (mut rows, omitted, block) = Rows::new(index, label, cancel)?;
        let catalog = Catalog::new(&rows, cancel)?;
        let blocks = |bytes: u64| u32::try_from(bytes.div_ceil(block.into())).ok();
        let extents = NO_FILES_AT_END / block;
        let layout = || {
            let tree = blocks(u64::from(catalog.used_nodes()) * NODE as u64)?;
            let tree = tree.max(NO_FILES_BEFORE / block);
            let fixed = extents + tree;
            let rest = 2_u32.checked_add(fixed)?.checked_add(rows.blocks())?;
            // The map covers itself.
            let mut map = 1;
            loop {
                let total = rest.checked_add(map)?;
                let needed = blocks(u64::from(total).div_ceil(8))?;
                if needed <= map {
                    return Some((map, tree, total));
                }
                map = needed;
            }
        };
        let (map, tree, total) = layout().ok_or_else(too_large)?;
        rows.data = 1 + map + tree;
        Ok(Self {
            rows,
            catalog,
            identity: label.identity,
            omitted,
            block,
            map,
            tree,
            extents,
            total,
        })
    }

    /// The size of the disk image.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> u64 {
        u64::from(self.total) * u64::from(self.block)
    }

    pub fn index(&self) -> &FolderIndex {
        &self.rows.index
    }

    /// Items of the index that the volume leaves out.
    pub fn omitted(&self) -> u64 {
        self.omitted
    }

    /// The bytes at `offset`, at most `limit`. None at the end.
    pub fn part(&self, offset: u64, limit: usize) -> Option<VolumePart> {
        if offset >= self.len() || limit == 0 {
            return None;
        }
        let size = u64::from(self.block);
        let block = (offset / size) as u32;
        let from = |start: u32| offset - u64::from(start) * size;
        let tree = 1 + self.map;
        let data = self.rows.data;
        let end = self.total - 1;
        let bytes = if block == 0 {
            let mut bytes = vec![0; self.block as usize];
            bytes[HEADER_AT..HEADER_AT + 512].copy_from_slice(&self.header());
            piece(bytes, from(0), limit)
        } else if block <= self.map {
            self.map_part(from(1), limit)
        } else if block < data {
            let at = from(tree);
            let node = (at / NODE as u64) as u32;
            let nodes = (u64::from(self.tree) * size / NODE as u64) as u32;
            let bytes = self.catalog.node(&self.rows, node, nodes);
            piece(bytes, at % NODE as u64, limit)
        } else if block < end - self.extents {
            return Some(self.rows.data(from(data), size, limit));
        } else if block < end {
            let nodes = self.extents * self.block / EXTENTS_NODE as u32;
            let mut bytes = catalog::empty_tree(EXTENTS_NODE, nodes);
            bytes.resize((self.extents * self.block) as usize, 0);
            piece(bytes, from(end - self.extents), limit)
        } else {
            let mut bytes = vec![0; self.block as usize];
            let at = bytes.len() - HEADER_AT;
            bytes[at..at + 512].copy_from_slice(&self.header());
            piece(bytes, from(end), limit)
        };
        Some(VolumePart::Bytes(bytes))
    }

    /// Every block of the volume is in use, so the map is all ones up to the
    /// last block.
    fn map_part(&self, at: u64, limit: usize) -> Vec<u8> {
        let end = u64::from(self.map) * u64::from(self.block);
        let length = limit.min(NODE).min((end - at) as usize);
        let set = u64::from(self.total).saturating_sub(8 * at);
        catalog::bits(set.min(8 * NODE as u64) as usize, length).collect()
    }

    fn header(&self) -> [u8; 512] {
        let mut out = Vec::with_capacity(512);
        let mut put = |values: &[u32]| {
            for value in values {
                out.extend(value.to_be_bytes());
            }
        };
        let date = self.rows.date(None);
        let (files, folders) = self.rows.count();
        // "HX" version 5: names that differ only in case are different.
        // Unmounted cleanly and locked against writing.
        put(&[0x4858_0005, 1 << 8 | 1 << 15, 0x3130_2e30, 0]);
        put(&[date, date, 0, date, files, folders]);
        put(&[self.block, self.total, 0, 0, self.block, self.block]);
        put(&[self.rows.next_id(), 0, 0, 1]);
        put(&[0, 0, 0, 0, 0, 0]);
        put(&[(self.identity >> 32) as u32, self.identity as u32]);
        let size = u64::from(self.block);
        for (start, blocks) in [
            (1, self.map),
            (self.total - 1 - self.extents, self.extents),
            (1 + self.map, self.tree),
        ] {
            let length = u64::from(blocks) * size;
            out.extend(fork(length, start, blocks, self.block));
        }
        out.resize(512, 0);
        match out.try_into() {
            Ok(header) => header,
            Err(_) => unreachable!("resized above"),
        }
    }
}

fn piece(bytes: Vec<u8>, at: u64, limit: usize) -> Vec<u8> {
    let at = at as usize;
    let end = bytes.len().min(at.saturating_add(limit));
    bytes[at..end].to_vec()
}

/// A file in one piece.
fn fork(length: u64, start: u32, blocks: u32, clump: u32) -> [u8; 80] {
    let mut out = [0; 80];
    out[..8].copy_from_slice(&length.to_be_bytes());
    if blocks > 0 {
        out[8..12].copy_from_slice(&clump.to_be_bytes());
        out[12..16].copy_from_slice(&blocks.to_be_bytes());
        out[16..20].copy_from_slice(&start.to_be_bytes());
        out[20..24].copy_from_slice(&blocks.to_be_bytes());
    }
    out
}

impl Rows {
    fn new(
        index: FolderIndex,
        label: &VolumeLabel<'_>,
        cancel: &CancellationToken,
    ) -> Result<(Self, u64, u32), ArchiveError> {
        let items = index.items().count();
        u32::try_from(items)
            .ok()
            .filter(|&items| items < u32::MAX / 4)
            .ok_or_else(too_large)?;
        let marker = index.lookup(ItemId::ROOT, NO_INDEXING).is_none();
        let mut rows = Self {
            label: volume_name(label.name),
            modified: label.modified,
            children: Vec::with_capacity(items),
            begins: Vec::with_capacity(items + 2),
            starts: Vec::with_capacity(items + 2),
            data: 0,
            shown: vec![false; items + 1],
            index,
        };
        rows.shown[0] = true;
        rows.shown[items] = marker;
        rows.show(cancel)?;
        for row in 0..items as u32 {
            if row % 4096 == 0 {
                cancel.check()?;
            }
            rows.begins.push(rows.children.len() as u32);
            if !rows.shown[row as usize] {
                continue;
            }
            let children = rows.index.children(id_of(row)).unwrap_or_default();
            let mut named: Vec<(Vec<u16>, u32)> = children
                .iter()
                .map(|child| child.get() as u32 - 1)
                .chain((row == 0).then_some(items as u32))
                .filter(|&child| rows.shown[child as usize])
                .map(|child| (rows.name(child), child))
                .collect();
            named.sort_unstable();
            rows.children.extend(named.into_iter().map(|(_, row)| row));
        }
        // For the row after the items, which has no children either.
        rows.begins.extend([rows.children.len() as u32; 2]);
        let block = rows.place()?;
        let shown = rows.shown[..items].iter().filter(|&&shown| shown).count();
        Ok((rows, (items - shown) as u64, block))
    }

    /// Mark what the volume can show, from the root down.
    fn show(&mut self, cancel: &CancellationToken) -> Result<(), ArchiveError> {
        let mut folders = vec![ItemId::ROOT];
        while let Some(folder) = folders.pop() {
            cancel.check()?;
            for &child in self.index.children(folder).unwrap_or_default() {
                let Some(item) = self.index.item(child) else {
                    continue;
                };
                if name_of(item).is_some() {
                    self.shown[child.get() - 1] = true;
                    if item.kind == EntryKind::Directory {
                        folders.push(child);
                    }
                }
            }
        }
        Ok(())
    }

    /// Give every file its blocks, in the smallest size that has enough.
    fn place(&mut self) -> Result<u32, ArchiveError> {
        let mut block = SMALLEST_BLOCK;
        loop {
            self.starts.clear();
            let mut next = Some(0_u32);
            for row in 0..self.shown.len() as u32 {
                let Some(start) = next else { break };
                self.starts.push(start);
                let blocks = self.length(row).div_ceil(block.into());
                next = u32::try_from(blocks)
                    .ok()
                    .and_then(|blocks| start.checked_add(blocks))
                    // Keep room for the catalog and the map.
                    .filter(|&end| end < u32::MAX / 2);
            }
            if let Some(end) = next {
                self.starts.push(end);
                return Ok(block);
            }
            if block == LARGEST_BLOCK {
                return Err(too_large());
            }
            block *= 2;
        }
    }

    fn items(&self) -> u32 {
        self.shown.len() as u32 - 1
    }

    fn item(&self, row: u32) -> Option<&FolderItem> {
        self.index.item(id_of(row))
    }

    /// Bytes in the data area. The row for turning indexing off and folders
    /// have none.
    fn length(&self, row: u32) -> u64 {
        match self.item(row) {
            _ if !self.shown[row as usize] => 0,
            Some(item) => match item.link_target() {
                Some(target) => target.len() as u64,
                None if item.kind == EntryKind::Directory => 0,
                None => item.size.unwrap_or(0),
            },
            None => 0,
        }
    }

    fn blocks(&self) -> u32 {
        self.starts.last().copied().unwrap_or(0)
    }

    fn children(&self, row: u32) -> &[u32] {
        let at = row as usize;
        &self.children[self.begins[at] as usize..self.begins[at + 1] as usize]
    }

    /// The next row that is on the volume.
    fn after(&self, row: u32) -> Option<u32> {
        (row + 1..=self.items()).find(|&row| self.shown[row as usize])
    }

    fn id(&self, row: u32) -> u32 {
        if row == 0 { 2 } else { FIRST_ID + row - 1 }
    }

    fn next_id(&self) -> u32 {
        FIRST_ID + self.items()
    }

    fn parent(&self, row: u32) -> u32 {
        match self.item(row) {
            Some(item) => item
                .parent
                .map_or(1, |parent| self.id(parent.get() as u32 - 1)),
            None => 2,
        }
    }

    fn name(&self, row: u32) -> Vec<u16> {
        match self.item(row) {
            _ if row == 0 => self.label.clone(),
            Some(item) => names::on_volume(item.name()).unwrap_or_default(),
            None => NO_INDEXING.encode_utf16().collect(),
        }
    }

    fn is_folder(&self, row: u32) -> bool {
        self.item(row)
            .is_some_and(|item| item.kind == EntryKind::Directory)
    }

    /// Files and folders, without the root.
    fn count(&self) -> (u32, u32) {
        let folders = self.children.iter().filter(|&&row| self.is_folder(row));
        let folders = folders.count() as u32;
        (self.children.len() as u32 - folders, folders)
    }

    fn date(&self, item: Option<&FolderItem>) -> u32 {
        let own = item.and_then(|item| item.modified.utc_seconds);
        date(own.unwrap_or(self.modified))
    }

    fn key(&self, record: Record) -> (u32, Vec<u16>) {
        match record {
            Record::Entry(row) => (self.parent(row), self.name(row)),
            Record::Thread(row) => (self.id(row), Vec::new()),
        }
    }

    fn size_of(&self, record: Record) -> usize {
        match record {
            Record::Entry(row) => {
                8 + 2 * self.name(row).len() + if self.is_folder(row) { 88 } else { 248 }
            }
            Record::Thread(row) => 8 + 10 + 2 * self.name(row).len(),
        }
    }

    fn write_key(&self, record: Record, out: &mut Vec<u8>) {
        let (parent, name) = self.key(record);
        out.extend((6 + 2 * name.len() as u16).to_be_bytes());
        out.extend(parent.to_be_bytes());
        write_name(&name, out);
    }

    fn write(&self, record: Record, out: &mut Vec<u8>) {
        self.write_key(record, out);
        match record {
            Record::Thread(row) => {
                let kind: u16 = if self.is_folder(row) { 3 } else { 4 };
                out.extend(kind.to_be_bytes());
                out.extend([0; 2]);
                out.extend(self.parent(row).to_be_bytes());
                write_name(&self.name(row), out);
            }
            Record::Entry(row) => self.write_entry(row, out),
        }
    }

    fn write_entry(&self, row: u32, out: &mut Vec<u8>) {
        let item = self.item(row);
        let folder = self.is_folder(row);
        let link = item.is_some_and(|item| item.link_target().is_some());
        let date = self.date(item);
        let children = if folder { self.children(row) } else { &[] };
        // A file always has a thread. A folder says that it counts folders.
        let (kind, flags): (u16, u16) = if folder { (1, 0x10) } else { (2, 0x02) };
        out.extend(kind.to_be_bytes());
        out.extend(flags.to_be_bytes());
        out.extend((children.len() as u32).to_be_bytes());
        out.extend(self.id(row).to_be_bytes());
        for date in [date, date, date, date, 0] {
            out.extend(date.to_be_bytes());
        }
        // The volume ignores owners. This is "unknown" on macOS.
        out.extend(99_u32.to_be_bytes());
        out.extend(99_u32.to_be_bytes());
        out.extend([0; 2]);
        let run = item.and_then(|item| item.mode).unwrap_or(0) & 0o111;
        // Copies keep these. Nobody can write here anyway.
        let mode: u16 = match (folder, link) {
            (true, _) => 0o040_755,
            (_, true) => 0o120_755,
            _ => 0o100_644 | run as u16,
        };
        out.extend(mode.to_be_bytes());
        out.extend([0; 4]);
        // Finder info. The kernel knows a link by its type.
        out.extend(if link { *b"slnkrhap" } else { [0; 8] });
        out.extend([0; 24]);
        out.extend([0; 4]);
        let folders = children.iter().filter(|&&row| self.is_folder(row));
        out.extend((folders.count() as u32).to_be_bytes());
        if !folder {
            let start = self.starts[row as usize];
            let blocks = self.starts[row as usize + 1] - start;
            out.extend(fork(self.length(row), self.data + start, blocks, 0));
            out.extend([0; 80]);
        }
    }

    /// The part at `at` in the data area.
    fn data(&self, at: u64, block: u64, limit: usize) -> VolumePart {
        let number = (at / block) as u32;
        // The last row that starts here is the one with blocks.
        let row = self.starts.partition_point(|&start| start <= number) as u32 - 1;
        let offset = at - u64::from(self.starts[row as usize]) * block;
        let length = self.length(row);
        let most = |left: u64| limit.min(usize::try_from(left).unwrap_or(usize::MAX));
        if offset >= length {
            let end = length.div_ceil(block) * block;
            return VolumePart::Bytes(vec![0; most(end - offset)]);
        }
        match self.item(row).and_then(FolderItem::link_target) {
            Some(target) => VolumePart::Bytes(piece(target.into(), offset, limit)),
            None => VolumePart::File {
                item: id_of(row),
                offset,
                length: most(length - offset),
            },
        }
    }
}

fn id_of(row: u32) -> ItemId {
    match ItemId::new(row as usize + 1) {
        Some(id) => id,
        None => ItemId::ROOT,
    }
}

/// HFS+ counts from 1904 to 2040. Zero means no date.
fn date(unix: i64) -> u32 {
    unix.saturating_add(EPOCH).clamp(1, u32::MAX.into()) as u32
}

fn write_name(name: &[u16], out: &mut Vec<u8>) {
    out.extend((name.len() as u16).to_be_bytes());
    out.extend(name.iter().flat_map(|unit| unit.to_be_bytes()));
}

/// Finder shows this name. It comes from the archive's own name, which can
/// be anything.
fn volume_name(name: &str) -> Vec<u16> {
    let mut clean: String = name
        .chars()
        .map(|ch| match ch {
            '/' | ':' => '-',
            ch if ch.is_control() => ' ',
            ch => ch,
        })
        .collect();
    loop {
        match names::on_volume(clean.trim()) {
            Some(name) if name.is_empty() => return "Archive".encode_utf16().collect(),
            Some(name) => return name,
            None => clean.pop(),
        };
    }
}
