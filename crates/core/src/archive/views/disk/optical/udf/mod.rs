//! UDF 1.02 to 2.60 (ECMA-167 with the OSTA profile) on type 1
//! partitions, including the UDF 2.50 metadata partition. Virtual (VAT)
//! and sparable partitions are refused rather than read wrongly.
mod entry;

use super::super::super::index::{Index, Piece, Span, bad, le16, le32};
use super::super::filesystem::{self, apart};
use super::{Item, Kind, LINK_LIMIT};
use crate::archive::{ArchiveError, EntryId, FormatDetail};
use entry::{Address, Entry};
use std::collections::{HashSet, VecDeque};

/// Pointers between volume descriptor sequences cannot loop.
const POINTERS: usize = 8;
/// A volume descriptor sequence longer than this is corrupt.
const SEQUENCE: u64 = 256;

struct Partition {
    number: u64,
    start: u64,
    length: u64,
    access: u64,
}

enum Map {
    Physical(usize),
    /// Extents of the metadata file: byte length and physical block.
    Metadata {
        physical: usize,
        extents: Vec<(u64, u64)>,
    },
}

pub(super) struct Volume {
    disk: Span,
    block: u64,
    partitions: Vec<Partition>,
    maps: Vec<Map>,
}

impl Volume {
    /// The image bytes of `len` bytes at a logical block of a partition.
    fn spans(&self, map: u64, lbn: u64, len: u64) -> Result<Vec<Span>, ArchiveError> {
        let start = lbn
            .checked_mul(self.block)
            .ok_or_else(|| bad("UDF block number overflow"))?;
        match self.maps.get(map as usize) {
            Some(Map::Physical(p)) => Ok(vec![self.physical(*p, start, len)?]),
            Some(Map::Metadata { physical, extents }) => {
                let mut out = Vec::new();
                let (mut at, mut left, mut base) = (start, len, 0u64);
                for &(size, first) in extents {
                    if left == 0 {
                        break;
                    }
                    if at < base + size {
                        let n = left.min(base + size - at);
                        let offset = first * self.block + (at - base);
                        out.push(self.physical(*physical, offset, n)?);
                        at += n;
                        left -= n;
                    }
                    base += size;
                }
                if left > 0 {
                    return Err(bad("UDF metadata block outside the metadata file"));
                }
                Ok(out)
            }
            None => Err(bad("UDF partition reference without a partition map")),
        }
    }

    fn physical(&self, p: usize, offset: u64, len: u64) -> Result<Span, ArchiveError> {
        let part = &self.partitions[p];
        if offset > part.length * self.block || len > part.length * self.block - offset {
            return Err(bad("UDF extent outside its partition"));
        }
        self.disk.part(part.start * self.block + offset, len)
    }

    /// One whole block, for a descriptor.
    fn descriptor(&self, ix: &mut Index<'_>, at: Address) -> Result<Vec<u8>, ArchiveError> {
        let mut bytes = Vec::new();
        for span in self.spans(at.map, at.lbn, self.block)? {
            bytes.extend(ix.read(span)?);
        }
        Ok(bytes)
    }
}

/// `base` is the disc sector of the image's first 2048-byte sector, for a
/// data track of a CD image: descriptor tags and extents count sectors
/// from the start of the disc.
pub(super) fn read(ix: &mut Index<'_>, disk: Span, base: u64) -> Result<(), ArchiveError> {
    let (volume, lvd, root) = open(ix, disk, base)?;
    let revision = le16(&lvd, 216 + 24);
    list(ix, &volume, root)?;
    ix.fact(
        "File system",
        format!("UDF {}.{:02x}", revision >> 8, revision & 0xff),
    );
    if let Ok(name) = entry::dstring(&lvd[84..212])
        && !name.is_empty()
    {
        ix.fact("Volume name", name);
    }
    ix.fact("Block size", volume.block.to_string());
    if let Some(part) = volume.partitions.first() {
        let access = match part.access {
            1 => "Read-only",
            2 => "Write-once",
            3 => "Rewritable",
            4 => "Overwritable",
            _ => "Unspecified",
        };
        ix.fact("Partition access", access);
    }
    if volume
        .maps
        .iter()
        .any(|m| matches!(m, Map::Metadata { .. }))
    {
        ix.fact("Metadata partition", "Yes");
    }
    Ok(())
}

/// Whether the volume has a top folder.
pub(super) fn is_sound(ix: &mut Index<'_>, disk: Span, base: u64) -> Result<bool, ArchiveError> {
    let (volume, _, root) = open(ix, disk, base)?;
    Entry::read(ix, &volume, root).map(|entry| entry.kind == 4)
}

/// Read the descriptors of the volume: itself, the one of the logical volume
/// and the place of the top folder.
fn open(
    ix: &mut Index<'_>,
    disk: Span,
    base: u64,
) -> Result<(Volume, Vec<u8>, Address), ArchiveError> {
    let (block, anchor) = anchor(ix, disk, base)?;
    let base = base * 2048 / block;
    let sequence = match descriptors(ix, disk, block, base, le32(&anchor, 16), le32(&anchor, 20)) {
        Ok(found) => found,
        Err(_) => descriptors(ix, disk, block, base, le32(&anchor, 24), le32(&anchor, 28))?,
    };
    let lvd = sequence
        .logical
        .ok_or_else(|| bad("missing UDF logical volume descriptor"))?;
    if le32(&lvd, 212) != block {
        return Err(bad("UDF logical block size differs from the sector size"));
    }
    let mut volume = Volume {
        disk,
        block,
        partitions: sequence.partitions,
        maps: Vec::new(),
    };
    maps(ix, &mut volume, &lvd)?;
    let fsd_at = Address {
        lbn: le32(&lvd, 252),
        map: le16(&lvd, 256),
    };
    let fsd = volume.descriptor(ix, fsd_at)?;
    entry::tag(&fsd, 256, Some(fsd_at.lbn))?;
    let root = Address {
        lbn: le32(&fsd, 404),
        map: le16(&fsd, 408),
    };
    Ok((volume, lvd, root))
}

/// The Anchor Volume Descriptor Pointer at sector 256 or at the end.
fn anchor(ix: &mut Index<'_>, disk: Span, base: u64) -> Result<(u64, Vec<u8>), ArchiveError> {
    for block in [2048, 512, 4096, 1024] {
        let first = base * 2048 / block;
        let last = disk.len / block;
        for sector in [256, last.saturating_sub(1), last.saturating_sub(257)] {
            if sector < 256 || (sector + 1) * block > disk.len {
                continue;
            }
            let b = ix.read(disk.part(sector * block, 512)?)?;
            if entry::tag(&b, 2, Some(first + sector)).is_ok() {
                return Ok((block, b));
            }
        }
    }
    Err(bad("missing UDF anchor volume descriptor pointer"))
}

#[derive(Default)]
struct Sequence {
    logical: Option<Vec<u8>>,
    partitions: Vec<Partition>,
}

fn descriptors(
    ix: &mut Index<'_>,
    disk: Span,
    block: u64,
    base: u64,
    length: u64,
    start: u64,
) -> Result<Sequence, ArchiveError> {
    let before = || bad("UDF volume descriptors before their track");
    let mut start = start.checked_sub(base).ok_or_else(before)?;
    let mut found = Sequence::default();
    let mut numbers = (None, HashSet::new());
    let mut count = length / block;
    let mut pointers = 0;
    let mut i = 0;
    while i < count.min(SEQUENCE) {
        let at = start + i;
        let b = ix.read(disk.part(at * block, block)?)?;
        let id = le16(&b, 0);
        if id == 8 || b.iter().all(|&x| x == 0) {
            break;
        }
        entry::tag(&b, id, Some(base + at))?;
        match id {
            3 => {
                pointers += 1;
                if pointers > POINTERS {
                    return Err(bad("looping UDF volume descriptor pointers"));
                }
                (count, start, i) = (
                    le32(&b, 20) / block,
                    le32(&b, 24).checked_sub(base).ok_or_else(before)?,
                    0,
                );
                continue;
            }
            5 => {
                let number = le16(&b, 22);
                if !matches!(&b[25..31], b"+NSR02" | b"+NSR03") {
                    return Err(ArchiveError::Unsupported(
                        "ArcForge reads UDF partitions with NSR02 or NSR03 contents.".into(),
                    ));
                }
                if numbers.1.insert(number) {
                    found.partitions.push(Partition {
                        number,
                        start: le32(&b, 188)
                            .checked_sub(base)
                            .ok_or_else(|| bad("UDF partition before its track"))?,
                        length: le32(&b, 192),
                        access: le32(&b, 184),
                    });
                }
            }
            6 => {
                let sequence = le32(&b, 16);
                if numbers.0.is_none_or(|n| sequence > n) {
                    numbers.0 = Some(sequence);
                    found.logical = Some(b);
                }
            }
            _ => {}
        }
        i += 1;
    }
    Ok(found)
}

fn maps(ix: &mut Index<'_>, volume: &mut Volume, lvd: &[u8]) -> Result<(), ArchiveError> {
    let table = le32(lvd, 264) as usize;
    let count = le32(lvd, 268);
    let maps = lvd
        .get(440..440 + table)
        .ok_or_else(|| bad("UDF partition map table outside its descriptor"))?;
    let find = |volume: &Volume, number: u64| {
        volume
            .partitions
            .iter()
            .position(|p| p.number == number)
            .ok_or_else(|| bad("UDF partition map names a missing partition"))
    };
    let mut at = 0;
    let mut metadata = Vec::new();
    for _ in 0..count {
        let (kind, len) = match maps.get(at..at + 2) {
            Some(h) => (h[0], usize::from(h[1])),
            None => return Err(bad("truncated UDF partition map")),
        };
        let map = maps
            .get(at..at + len)
            .filter(|_| len >= 6)
            .ok_or_else(|| bad("truncated UDF partition map"))?;
        match (kind, len) {
            (1, 6) => {
                let p = find(volume, le16(map, 4))?;
                volume.maps.push(Map::Physical(p));
            }
            (2, 64) => match &map[5..28] {
                b"*UDF Metadata Partition" => {
                    let p = find(volume, le16(map, 38))?;
                    metadata.push((volume.maps.len(), p, le32(map, 40), le32(map, 44)));
                    volume.maps.push(Map::Physical(p));
                }
                b"*UDF Virtual Partition\0" => {
                    return Err(ArchiveError::Unsupported(
                        "ArcForge does not read UDF virtual partitions (VAT), as written to CD-R and DVD-R discs.".into(),
                    ));
                }
                b"*UDF Sparable Partition" => {
                    return Err(ArchiveError::Unsupported(
                        "ArcForge does not read UDF sparable partitions, as written to rewritable discs.".into(),
                    ));
                }
                _ => return Err(bad("unknown UDF partition map")),
            },
            _ => return Err(bad("unknown UDF partition map")),
        }
        at += len;
    }
    // The metadata file lives in the physical partition. Its mirror holds
    // the same extents if the main copy cannot be read.
    for (index, p, main, mirror) in metadata {
        let physical = volume
            .maps
            .iter()
            .position(|m| matches!(m, Map::Physical(q) if *q == p))
            .ok_or_else(|| bad("UDF metadata partition without its physical map"))?;
        let extents = [main, mirror]
            .into_iter()
            .find_map(|lbn| metadata_extents(ix, volume, physical, lbn).ok())
            .ok_or_else(|| bad("unreadable UDF metadata file"))?;
        volume.maps[index] = Map::Metadata {
            physical: p,
            extents,
        };
    }
    if volume.maps.is_empty() {
        return Err(bad("UDF logical volume without partition maps"));
    }
    Ok(())
}

fn metadata_extents(
    ix: &mut Index<'_>,
    volume: &Volume,
    map: usize,
    lbn: u64,
) -> Result<Vec<(u64, u64)>, ArchiveError> {
    let at = Address {
        lbn,
        map: map as u64,
    };
    let e = Entry::read(ix, volume, at)?;
    if !matches!(e.kind, 250 | 251) {
        return Err(bad("UDF metadata file of the wrong type"));
    }
    e.extents(ix, volume)
}

/// A folder whose names are to be read.
struct Folder {
    entry: Entry,
    path: String,
    /// Its own entry in the list. The root has none.
    id: Option<EntryId>,
}

/// List the tree. What is wrong with one item is said there, and the others
/// are read.
fn list(ix: &mut Index<'_>, volume: &Volume, root: Address) -> Result<(), ArchiveError> {
    let mut seen = HashSet::from([(root.map, root.lbn)]);
    let first = Entry::read(ix, volume, root)?;
    if first.kind != 4 {
        return Err(bad("UDF root is not a directory"));
    }
    let mut queue = VecDeque::from([Folder {
        entry: first,
        path: String::new(),
        id: None,
    }]);
    let mut lost = 0;
    while let Some(folder) = queue.pop_front() {
        let mut names = Vec::new();
        let found = folder
            .entry
            .data(ix, volume, u64::MAX)
            .and_then(|data| entry::identifiers(&data, &mut names));
        if let Err(problem) = apart(found)? {
            filesystem::damaged_folder(ix, &folder.path, folder.id, clause(&problem.reason));
        }
        let mut long = 0;
        for fid in names {
            ix.check_count(1)?;
            let name = entry::cs0(&fid.name).unwrap_or_else(|_| "\u{FFFD}".into());
            let name = filesystem::text_component(&name);
            let path = match filesystem::unix_path(&folder.path, &name) {
                Err(ArchiveError::Unsupported(_)) => {
                    long += 1;
                    continue;
                }
                path => path?,
            };
            let mut details = Vec::new();
            if fid.hidden {
                details.push(FormatDetail::new("Hidden", "Yes".to_owned()));
            }
            let found = Entry::read(ix, volume, fid.icb).and_then(|e| {
                let kind = match e.kind {
                    4 => Kind::Directory,
                    5 | 249 => Kind::File,
                    12 => Kind::Symlink,
                    6 | 7 | 9 | 10 => Kind::Special,
                    _ => return Err(bad("unknown UDF file type")),
                };
                if (kind == Kind::Directory) != fid.directory {
                    return Err(bad("UDF file identifier disagrees with its entry"));
                }
                Ok((e, kind))
            });
            let (e, kind) = match apart(found)? {
                Ok(found) => found,
                Err(problem) => {
                    lost += 1;
                    let kind = if fid.directory {
                        Kind::Directory
                    } else {
                        Kind::File
                    };
                    let item = Item {
                        path: path.clone(),
                        original: fid.name,
                        at: 0,
                        kind,
                        mode: None,
                        uid: None,
                        gid: None,
                        modified: None,
                        details,
                        undeclared: None,
                    };
                    if kind == Kind::Directory {
                        let id = item.publish(ix, folder.id, Vec::new())?;
                        let reason = clause(&problem.reason);
                        filesystem::damaged_folder(ix, &path, Some(id), reason);
                    } else {
                        item.publish(ix, folder.id, vec![problem.piece(None)])?;
                    }
                    continue;
                }
            };
            let parts = match kind {
                Kind::File => apart(e.pieces(ix, volume))?,
                Kind::Symlink => apart(
                    e.data(ix, volume, LINK_LIMIT)
                        .and_then(|data| Ok(vec![Piece::Ready(entry::link(&data)?)])),
                )?,
                _ => Ok(Vec::new()),
            };
            let mut at = e.at;
            let parts = parts.unwrap_or_else(|problem| {
                lost += 1;
                // The ISO tree of the same disc finds the file by this place.
                at = e.start(volume).unwrap_or(at);
                vec![problem.piece(Some(e.size()))]
            });
            let item = Item {
                path: path.clone(),
                original: fid.name,
                at,
                kind,
                mode: Some(e.mode(kind)),
                uid: (e.uid != u64::from(u32::MAX)).then_some(e.uid as u32),
                gid: (e.gid != u64::from(u32::MAX)).then_some(e.gid as u32),
                modified: e.modified,
                details,
                undeclared: None,
            };
            let id = item.publish(ix, folder.id, parts)?;
            if kind == Kind::Directory {
                if !seen.insert((fid.icb.map, fid.icb.lbn)) {
                    let reason = "it is a folder that the disc has in another place, too";
                    filesystem::damaged_folder(ix, &path, Some(id), reason);
                    continue;
                }
                queue.push_back(Folder {
                    entry: e,
                    path,
                    id: Some(id),
                });
            }
        }
        if long != 0 {
            filesystem::long_paths(ix, folder.id, long)?;
        }
    }
    if lost != 0 {
        ix.damaged(format!(
            "{lost} {} of the disc cannot be read. The image can be cut off or damaged.",
            if lost == 1 { "item" } else { "items" }
        ));
    }
    Ok(())
}

/// The reason of a problem as a part of a sentence.
fn clause(reason: &str) -> &str {
    reason.trim_start_matches("Damaged: ").trim_end_matches('.')
}
