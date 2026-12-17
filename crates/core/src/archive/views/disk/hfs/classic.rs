//! HFS volumes (Mac OS Standard), read only, as Inside Macintosh: Files
//! describes them. The catalog is read leaf by leaf, as for HFS+, with
//! 512-byte nodes, short keys, 16-bit extents and Mac OS Roman names.
//! HFS keeps no owners, permissions, links or extended attributes; a file's
//! resource fork and Finder info become an AppleDouble member `._name`.
//! An HFS volume that only wraps an HFS+ volume opens as that volume.
use super::super::super::index::{Index, Span, bad};
use super::super::{filesystem, mac};
use super::btree::Tree;
use super::{DATA, EPOCH, Overflow, RESOURCE, Volume, be16, be32};
use crate::archive::{ArchiveError, FormatDetail, ModifiedTime};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

pub(in super::super) const HFS: &str = "hfs";
/// The volume's name in messages.
pub(super) const NAME: &str = "HFS";

const ROOT_PARENT: u32 = 1;
const ROOT: u32 = 2;
const EXTENTS_FILE: u32 = 3;
const CATALOG_FILE: u32 = 4;
/// Catalog node IDs below this one belong to the volume's own files.
const FIRST_USER_ID: u32 = 16;
const SECTOR: u64 = 512;

/// The master directory block, 1024 bytes into the volume.
pub(super) fn identify(s: &[u8]) -> Option<&'static str> {
    if s.len() < 64 || !s.starts_with(b"BD") {
        return None;
    }
    let block = be32(s, 20);
    let (bitmap, first) = (be16(s, 14), be16(s, 28));
    let plausible = block != 0
        && block.is_multiple_of(SECTOR)
        && block <= 1 << 25
        && be16(s, 18) > 0
        && bitmap >= 3
        && first > bitmap
        && (1..=27).contains(&s[36]);
    if !plausible {
        return None;
    }
    let wrapper = s.len() >= 130 && &s[124..126] == b"H+" && be16(s, 128) > 0;
    Some(if wrapper { super::HFSPLUS } else { HFS })
}

pub(super) fn read(
    ix: &mut Index<'_>,
    image: Span,
    m: &[u8],
) -> Result<&'static str, ArchiveError> {
    let format = identify(m).ok_or_else(|| bad("missing HFS master directory block"))?;
    let block = be32(m, 20);
    let blocks = be16(m, 18);
    let first = be16(m, 28) * SECTOR;
    if format != HFS {
        // Mac OS 8.1 to 9 kept an HFS+ volume inside an HFS volume that
        // older systems could still mount.
        let inner = image.part(first + be16(m, 126) * block, be16(m, 128) * block)?;
        let header = ix.read(inner.part(1024, 512)?)?;
        if !header.starts_with(b"H+") {
            return Err(bad("HFS wrapper without its HFS+ volume"));
        }
        let found = super::read_plus(ix, inner, &header)?;
        ix.fact("Wrapper", "HFS, as Mac OS 8.1 to 9 made for HFS+ volumes");
        return Ok(found);
    }
    let attributes = be16(m, 10);
    if attributes & (1 << 8) == 0 {
        return Err(ArchiveError::Unsupported(
            "This HFS volume was not unmounted cleanly. ArcForge reads only consistent volumes."
                .into(),
        ));
    }
    if attributes & (1 << 11) != 0 {
        return Err(ArchiveError::Unsupported(
            "This HFS volume is marked inconsistent. Repair it first.".into(),
        ));
    }
    let area = image.table(first, blocks, block)?;
    let (at, bytes) = (be16(m, 14) * SECTOR, blocks.div_ceil(8));
    if at + bytes > first {
        return Err(bad("HFS volume bitmap overlaps the allocation blocks"));
    }
    ix.retain(2 * bytes)?;
    let bitmap = ix.read(image.part(at, bytes)?)?;
    let volume = Volume {
        name: NAME,
        image: area,
        block,
        blocks,
        claimed: RefCell::new(vec![0; bitmap.len()]),
        bitmap,
        owners: RefCell::default(),
    };
    let extents = overflow(ix, &volume, m)?;
    let size = be32(m, 146);
    let fork = volume.mapped(
        size,
        size.div_ceil(block),
        &m[150..162],
        CATALOG_FILE,
        DATA,
        &extents,
    )?;
    let catalog = Tree::open(ix, fork, true)?;
    ix.fact("File system", "HFS (Mac OS Standard)");
    ix.fact("Block size", block.to_string());
    ix.fact("Names", "Mac OS Roman");
    ix.fact("Times", "Local time; HFS keeps no time zone");
    publish(ix, m, &volume, &extents, &catalog)?;
    Ok(HFS)
}

/// Extents past the three in a catalog record, by fork type, file ID and
/// the first block they map.
fn overflow(ix: &mut Index<'_>, volume: &Volume, m: &[u8]) -> Result<Overflow, ArchiveError> {
    let size = be32(m, 130);
    let fork = volume.mapped(
        size,
        size.div_ceil(volume.block),
        &m[134..146],
        EXTENTS_FILE,
        DATA,
        &Overflow::default(),
    )?;
    let tree = Tree::open(ix, fork, true)?;
    let mut map = BTreeMap::new();
    tree.leaves(ix, |ix, key, data, _| {
        if key.len() < 7 || data.len() < 12 {
            return Err(bad("short HFS extents overflow record"));
        }
        ix.retain(64)?;
        let id = (key[0], be32(key, 1) as u32, be16(key, 5) as u32);
        if map.insert(id, data[..12].to_vec()).is_some() {
            return Err(bad("repeated HFS extents overflow record"));
        }
        Ok(())
    })?;
    Ok(Overflow(map))
}

/// Mac OS Roman from 0x80 up.
const UPPER: [char; 128] = [
    '\u{00c4}', '\u{00c5}', '\u{00c7}', '\u{00c9}', '\u{00d1}', '\u{00d6}', '\u{00dc}', '\u{00e1}',
    '\u{00e0}', '\u{00e2}', '\u{00e4}', '\u{00e3}', '\u{00e5}', '\u{00e7}', '\u{00e9}', '\u{00e8}',
    '\u{00ea}', '\u{00eb}', '\u{00ed}', '\u{00ec}', '\u{00ee}', '\u{00ef}', '\u{00f1}', '\u{00f3}',
    '\u{00f2}', '\u{00f4}', '\u{00f6}', '\u{00f5}', '\u{00fa}', '\u{00f9}', '\u{00fb}', '\u{00fc}',
    '\u{2020}', '\u{00b0}', '\u{00a2}', '\u{00a3}', '\u{00a7}', '\u{2022}', '\u{00b6}', '\u{00df}',
    '\u{00ae}', '\u{00a9}', '\u{2122}', '\u{00b4}', '\u{00a8}', '\u{2260}', '\u{00c6}', '\u{00d8}',
    '\u{221e}', '\u{00b1}', '\u{2264}', '\u{2265}', '\u{00a5}', '\u{00b5}', '\u{2202}', '\u{2211}',
    '\u{220f}', '\u{03c0}', '\u{222b}', '\u{00aa}', '\u{00ba}', '\u{03a9}', '\u{00e6}', '\u{00f8}',
    '\u{00bf}', '\u{00a1}', '\u{00ac}', '\u{221a}', '\u{0192}', '\u{2248}', '\u{2206}', '\u{00ab}',
    '\u{00bb}', '\u{2026}', '\u{00a0}', '\u{00c0}', '\u{00c3}', '\u{00d5}', '\u{0152}', '\u{0153}',
    '\u{2013}', '\u{2014}', '\u{201c}', '\u{201d}', '\u{2018}', '\u{2019}', '\u{00f7}', '\u{25ca}',
    '\u{00ff}', '\u{0178}', '\u{2044}', '\u{20ac}', '\u{2039}', '\u{203a}', '\u{fb01}', '\u{fb02}',
    '\u{2021}', '\u{00b7}', '\u{201a}', '\u{201e}', '\u{2030}', '\u{00c2}', '\u{00ca}', '\u{00c1}',
    '\u{00cb}', '\u{00c8}', '\u{00cd}', '\u{00ce}', '\u{00cf}', '\u{00cc}', '\u{00d3}', '\u{00d4}',
    '\u{f8ff}', '\u{00d2}', '\u{00da}', '\u{00db}', '\u{00d9}', '\u{0131}', '\u{02c6}', '\u{02dc}',
    '\u{00af}', '\u{02d8}', '\u{02d9}', '\u{02da}', '\u{00b8}', '\u{02dd}', '\u{02db}', '\u{02c7}',
];

fn mac_roman(raw: &[u8]) -> String {
    raw.iter()
        .map(|&b| match b {
            0..0x80 => char::from(b),
            _ => UPPER[usize::from(b - 0x80)],
        })
        .collect()
}

/// A local clock time, from seconds since 1904 on that clock.
fn local_time(date: u64) -> (ModifiedTime, Option<String>) {
    let seconds = (date != 0).then(|| date as i64 - EPOCH as i64);
    let text = seconds
        .and_then(|s| jiff::Timestamp::from_second(s).ok())
        .map(|t| {
            jiff::tz::TimeZone::UTC
                .to_datetime(t)
                .strftime("%Y-%m-%d %H:%M:%S")
                .to_string()
        });
    (
        ModifiedTime {
            utc_seconds: None,
            dos_seconds: text.is_some().then_some(seconds).flatten(),
        },
        text,
    )
}

/// A four-character type or creator code, when it is set.
fn code(raw: &[u8]) -> Option<String> {
    if raw == [0; 4] {
        None
    } else if raw.iter().all(|&b| b >= 0x20 && b != 0x7f) {
        Some(mac_roman(raw))
    } else {
        Some(format!("0x{:08X}", be32(raw, 0)))
    }
}

struct Record {
    parent: u32,
    raw: Vec<u8>,
    name: String,
    data: Vec<u8>,
}

impl Record {
    fn folder(&self) -> bool {
        self.data[0] == 1
    }
    fn id(&self) -> u32 {
        be32(&self.data, if self.folder() { 6 } else { 20 }) as u32
    }
    /// The Finder's 32 bytes: FInfo and FXInfo, or DInfo and DXInfo.
    fn finder_info(&self) -> [u8; 32] {
        let mut info = [0; 32];
        if self.folder() {
            info.copy_from_slice(&self.data[22..54]);
        } else {
            info[..16].copy_from_slice(&self.data[4..20]);
            info[16..].copy_from_slice(&self.data[56..72]);
        }
        info
    }
}

fn publish(
    ix: &mut Index<'_>,
    m: &[u8],
    volume: &Volume,
    overflow: &Overflow,
    catalog: &Tree,
) -> Result<(), ArchiveError> {
    let mut records = Vec::new();
    catalog.leaves(ix, |ix, key, data, _| {
        if key.len() < 6 {
            return Err(bad("short HFS catalog key"));
        }
        let length = usize::from(key[5]);
        let raw = key
            .get(6..6 + length)
            .filter(|_| length <= 31)
            .ok_or_else(|| bad("invalid HFS catalog name"))?;
        let size = match data.first() {
            Some(1) => 70,
            Some(2) => 102,
            Some(3 | 4) => return Ok(()), // Threads repeat the name and parent.
            _ => return Err(bad("unknown HFS catalog record")),
        };
        let data = data
            .get(..size)
            .ok_or_else(|| bad("short HFS catalog record"))?;
        ix.retain((size + 4 * raw.len() + 64) as u64)?;
        records.push(Record {
            parent: be32(key, 1) as u32,
            raw: raw.to_vec(),
            // A slash in an HFS name is a colon in macOS paths.
            name: mac_roman(raw).replace('/', ":"),
            data: data.to_vec(),
        });
        Ok(())
    })?;
    let mut children: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    let mut folders = HashMap::new();
    let mut ids = HashSet::new();
    for (i, record) in records.iter().enumerate() {
        children.entry(record.parent).or_default().push(i);
        let id = record.id();
        if id < FIRST_USER_ID && !(record.folder() && id == ROOT) {
            return Err(bad("HFS catalog record with a reserved ID"));
        }
        if !ids.insert(id) {
            return Err(bad("repeated HFS catalog node ID"));
        }
        if record.folder() {
            folders.insert(id, i);
        }
    }
    let root = match children.get(&ROOT_PARENT).map(Vec::as_slice) {
        Some(&[i]) if records[i].folder() && records[i].id() == ROOT => i,
        _ => return Err(bad("missing HFS root folder")),
    };
    ix.fact("Volume name", records[root].name.clone());
    let catalog = Catalog {
        records: &records,
        volume,
        overflow,
    };
    catalog.metadata(ix, "", ".", root)?;
    let (mut reached, mut files, mut subfolders) = (1, 0u64, 0u64);
    let mut visited = HashSet::from([ROOT]);
    let mut queue = VecDeque::from([(ROOT, String::new())]);
    while let Some((id, path)) = queue.pop_front() {
        ix.check()?;
        let inside = children.get(&id).map_or(&[][..], Vec::as_slice);
        if be16(&records[folders[&id]].data, 4) != inside.len() as u64 {
            return Err(bad("HFS folder valence disagrees with its catalog"));
        }
        if id == ROOT {
            let here = inside.iter().filter(|&&i| records[i].folder()).count() as u64;
            if be16(m, 82) != here || be16(m, 12) != inside.len() as u64 - here {
                return Err(bad("HFS root folder counts disagree with its catalog"));
            }
        }
        for &i in inside {
            reached += 1;
            let record = &records[i];
            let child = filesystem::unix_path(&path, &record.name)?;
            if record.folder() {
                if !visited.insert(record.id()) {
                    return Err(bad("HFS folder reached twice"));
                }
                subfolders += 1;
                catalog.folder(ix, &child, record)?;
                queue.push_back((record.id(), child));
            } else {
                files += 1;
                catalog.file(ix, &child, record)?;
            }
            catalog.metadata(ix, &path, &record.name, i)?;
        }
    }
    if reached != records.len() {
        return Err(bad("HFS catalog records out of reach of the root folder"));
    }
    if be32(m, 84) != files || be32(m, 88) != subfolders {
        return Err(bad(
            "HFS volume file and folder counts disagree with its catalog",
        ));
    }
    Ok(())
}

struct Catalog<'a> {
    records: &'a [Record],
    volume: &'a Volume,
    overflow: &'a Overflow,
}

impl Catalog<'_> {
    fn folder(&self, ix: &mut Index<'_>, path: &str, record: &Record) -> Result<(), ArchiveError> {
        let (time, modified) = local_time(be32(&record.data, 14));
        filesystem::Node {
            path: path.to_owned(),
            original: &record.raw,
            at: 0,
            directory: true,
            time,
            modified,
            details: vec![FormatDetail::new("Folder ID", record.id().to_string())],
        }
        .publish(ix, Vec::new())
    }

    /// Fork `kind` of a file record: its logical and physical lengths and
    /// first extent record are at `at`, `at + 4` and `extents`.
    fn fork(
        &self,
        record: &Record,
        kind: u8,
        at: usize,
        extents: usize,
    ) -> Result<mac::Fork, ArchiveError> {
        let (size, physical) = (be32(&record.data, at), be32(&record.data, at + 4));
        if physical % self.volume.block != 0 {
            return Err(bad("HFS fork length is not a whole number of blocks"));
        }
        self.volume.mapped(
            size,
            physical / self.volume.block,
            &record.data[extents..extents + 12],
            record.id(),
            kind,
            self.overflow,
        )
    }

    fn file(&self, ix: &mut Index<'_>, path: &str, record: &Record) -> Result<(), ArchiveError> {
        if record.data[3] != 0 {
            return Err(bad("unknown HFS file record version"));
        }
        let pieces = self.fork(record, DATA, 26, 74)?.pieces()?;
        let (time, modified) = local_time(be32(&record.data, 48));
        let mut details = vec![FormatDetail::new("File ID", record.id().to_string())];
        if let Some(kind) = code(&record.data[4..8]) {
            details.push(FormatDetail::new("File type", kind));
        }
        if let Some(creator) = code(&record.data[8..12]) {
            details.push(FormatDetail::new("Creator", creator));
        }
        if record.data[2] & 1 != 0 {
            details.push(FormatDetail::new("Locked", "Yes".into()));
        }
        filesystem::Node {
            path: path.to_owned(),
            original: &record.raw,
            at: mac::first_byte(&pieces),
            directory: false,
            time,
            modified,
            details,
        }
        .publish(ix, pieces)
    }

    /// The AppleDouble member `._name` in `parent` for the Finder info and
    /// resource fork of record `i`, when it has either.
    fn metadata(
        &self,
        ix: &mut Index<'_>,
        parent: &str,
        name: &str,
        i: usize,
    ) -> Result<(), ArchiveError> {
        let record = &self.records[i];
        let fork = if record.folder() {
            None
        } else {
            Some(self.fork(record, RESOURCE, 36, 86)?)
        };
        mac::metadata(
            ix,
            parent,
            name,
            &record.raw,
            mac::Extras {
                finder_info: record.finder_info(),
                resource: fork.as_ref(),
                attributes: &[],
            },
        )
    }
}
