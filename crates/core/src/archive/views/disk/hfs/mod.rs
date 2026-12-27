//! HFS Plus and HFSX volumes (Apple Technical Note TN1150), read only.
//! The catalog is read leaf by leaf, and the extents overflow and
//! attributes B-trees complete the forks and the metadata. A file keeps its
//! data fork; its resource fork, Finder info and extended attributes become
//! an AppleDouble member `._name` beside it, as macOS writes one on a file
//! system without them, so extraction applies or keeps them as chosen.
//! HFS volumes, and HFS+ volumes inside an HFS wrapper, are in `classic`.
mod btree;
mod catalog;
mod classic;

use super::super::index::{Index, Span, bad};
use super::mac::{Fork, Run, Value};
use super::{be16, be32, be64};
use crate::archive::ArchiveError;
use crate::archive::views::mac::EPOCH;
use btree::Tree;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};

pub(super) const HFSPLUS: &str = "hfsplus";
pub(super) const HFSX: &str = "hfsx";
pub(super) use classic::HFS;

const EXTENTS_FILE: u32 = 3;
const CATALOG_FILE: u32 = 4;
const ATTRIBUTES_FILE: u32 = 8;
const DATA: u8 = 0;
const RESOURCE: u8 = 0xff;
/// The fork kind of an extended attribute's value, which HFS+ keeps in the
/// attributes file rather than in the extents overflow file.
const ATTRIBUTE: u8 = 1;

/// The volume header, 1024 bytes into the volume. An HFS wrapper around
/// an HFS+ volume is identified as HFS+ when `s` reaches its fields.
pub(super) fn identify(s: &[u8]) -> Option<&'static str> {
    if s.starts_with(b"BD") {
        return classic::identify(s);
    }
    if s.len() < 48 {
        return None;
    }
    let format = match (&s[..2], be16(s, 2)) {
        (b"H+", 4) => HFSPLUS,
        (b"HX", 5) => HFSX,
        _ => return None,
    };
    let block = be32(s, 40);
    (block.is_power_of_two() && (512..=1 << 20).contains(&block) && be32(s, 44) > 0)
        .then_some(format)
}

pub(super) fn is_hfs(format: &str) -> bool {
    matches!(format, HFS | HFSPLUS | HFSX)
}

/// The kind of the HFS volume that `image` is.
pub(super) fn find(ix: &mut Index<'_>, image: Span) -> Result<Option<&'static str>, ArchiveError> {
    let Ok(place) = image.part(1024, 130) else {
        return Ok(None);
    };
    Ok(identify(&ix.read(place)?))
}

/// A Unix time from an HFS+ date, which counts seconds from 1904 in UTC.
fn unix_time(date: u64) -> Option<u32> {
    date.checked_sub(EPOCH)
        .filter(|&t| t > 0)
        .and_then(|t| u32::try_from(t).ok())
}

pub(super) fn read(ix: &mut Index<'_>, image: Span) -> Result<&'static str, ArchiveError> {
    let header = ix.read(image.part(1024, 512)?)?;
    if header.starts_with(b"BD") {
        return classic::read(ix, image, &header);
    }
    read_plus(ix, image, &header)
}

fn read_plus(ix: &mut Index<'_>, image: Span, header: &[u8]) -> Result<&'static str, ArchiveError> {
    let format = match &header[..2] {
        b"H+" | b"HX" => identify(header),
        _ => None,
    }
    .ok_or_else(|| bad("missing HFS+ volume header"))?;
    let volume = Volume::read(ix, image, header)?;
    let extents = Overflow::read(ix, &volume, header)?;
    let catalog = Tree::open(
        ix,
        volume.fork(&header[272..352], CATALOG_FILE, DATA, &extents)?,
        false,
    )?;
    if format == HFSX && catalog.compare != 0xbc && catalog.compare != 0xcf {
        return Err(bad("unknown HFSX catalog name order"));
    }
    let attributes = if be32(header, 352 + 12) == 0 {
        Attributes::default()
    } else {
        let fork = volume.fork(&header[352..432], ATTRIBUTES_FILE, DATA, &extents)?;
        let tree = Tree::open(ix, fork, false)?;
        Attributes::read(ix, &volume, tree)?
    };
    ix.fact(
        "File system",
        if format == HFSX {
            "HFSX (case-sensitive HFS+)"
        } else {
            "HFS+"
        },
    );
    ix.fact("Block size", volume.block.to_string());
    let journaled = be32(header, 4) & (1 << 13) != 0;
    catalog::publish(ix, journaled, &volume, &extents, &catalog, &attributes)?;
    Ok(format)
}

pub(super) struct Volume {
    /// "HFS" or "HFS+", for messages.
    name: &'static str,
    /// The allocation blocks.
    image: Span,
    block: u64,
    blocks: u64,
    /// The allocation file: one bit for each block, set when it is in use.
    bitmap: Vec<u8>,
    /// The blocks a fork was found in so far, one bit each: two forks
    /// never share a block.
    claimed: RefCell<Vec<u8>>,
    /// The forks mapped so far, by fork kind and owner. The file behind a
    /// hard link is mapped again for each link, and claims its blocks once.
    owners: RefCell<HashSet<(u8, u32)>>,
}

impl Volume {
    fn read(ix: &mut Index<'_>, image: Span, h: &[u8]) -> Result<Self, ArchiveError> {
        let block = be32(h, 40);
        let blocks = be32(h, 44);
        let image = image.table(0, blocks, block)?;
        let attributes = be32(h, 4);
        if attributes & (1 << 15) != 0 && attributes & (1 << 8) == 0 {
            return Err(bad("HFS+ volume locked while mounted"));
        }
        if attributes & (1 << 13) != 0 {
            journal(ix, image, block, be32(h, 12))?;
        } else if attributes & (1 << 8) == 0 {
            return Err(ArchiveError::Unsupported(
                "This HFS+ volume was not unmounted cleanly. ArcForge reads only consistent volumes.".into(),
            ));
        }
        if attributes & (1 << 11) != 0 {
            return Err(ArchiveError::Unsupported(
                "This HFS+ volume is marked inconsistent. Repair it with Disk Utility first."
                    .into(),
            ));
        }
        let mut volume = Self {
            name: "HFS+",
            image,
            block,
            blocks,
            bitmap: Vec::new(),
            claimed: RefCell::default(),
            owners: RefCell::default(),
        };
        // The allocation file has no overflow extents in practice; one
        // that needs them is refused rather than trusted half read.
        let fork = volume.fork(&h[112..192], 6, DATA, &Overflow::default())?;
        let bytes = blocks.div_ceil(8);
        if fork.size < bytes {
            return Err(bad("HFS+ allocation file shorter than the volume"));
        }
        ix.retain(2 * bytes)?;
        let mut bitmap = Vec::new();
        for span in fork.spans(0, bytes)? {
            bitmap.extend_from_slice(&ix.read(span)?);
        }
        volume.claimed = RefCell::new(vec![0; bitmap.len()]);
        volume.bitmap = bitmap;
        // The allocation file's own blocks, now that they can be claimed.
        volume.fork(&h[112..192], 6, DATA, &Overflow::default())?;
        // The volume header and its copy near the end are in use, and in no
        // fork.
        let last = image
            .len
            .checked_sub(1024)
            .ok_or_else(|| bad("HFS+ volume shorter than its header"))?
            / block;
        for header in [1024 / block, last] {
            if !volume.allocated(header, 1) {
                return Err(bad("HFS+ volume header block not allocated"));
            }
            volume.claim(header, 1)?;
        }
        Ok(volume)
    }

    /// Record that blocks `start..start + count` belong to one fork.
    fn claim(&self, start: u64, count: u64) -> Result<(), ArchiveError> {
        let mut claimed = self.claimed.borrow_mut();
        for n in start..start + count {
            let (byte, bit) = ((n / 8) as usize, 0x80 >> (n % 8));
            let slot = claimed
                .get_mut(byte)
                .ok_or_else(|| self.bad("extent in unallocated or missing blocks"))?;
            if *slot & bit != 0 {
                return Err(self.bad("forks share allocation blocks"));
            }
            *slot |= bit;
        }
        Ok(())
    }

    fn allocated(&self, start: u64, count: u64) -> bool {
        if self.bitmap.is_empty() {
            return true; // The allocation file itself, before it is read.
        }
        (start..start + count).all(|n| {
            self.bitmap
                .get((n / 8) as usize)
                .is_some_and(|byte| byte & (0x80 >> (n % 8)) != 0)
        })
    }

    fn bad(&self, what: &str) -> ArchiveError {
        bad(&format!("{} {what}", self.name))
    }

    /// A fork from its 80-byte record, with its overflow extents.
    pub(super) fn fork(
        &self,
        record: &[u8],
        file: u32,
        kind: u8,
        overflow: &Overflow,
    ) -> Result<Fork, ArchiveError> {
        let (size, total) = (be64(record, 0), be32(record, 12));
        self.mapped(size, total, &record[16..80], file, kind, overflow)
    }

    /// A fork of `size` bytes in `total` blocks, from the first extent
    /// record and those in the overflow file. HFS+ extents are 8 bytes, HFS
    /// extents 4.
    fn mapped(
        &self,
        size: u64,
        total: u64,
        first: &[u8],
        file: u32,
        kind: u8,
        overflow: &Overflow,
    ) -> Result<Fork, ArchiveError> {
        let mut runs = Vec::new();
        let mut have = 0;
        // The allocation file is mapped once before its bitmap is read, and
        // claims its blocks when it is mapped again.
        let claim = !self.bitmap.is_empty() && self.owners.borrow_mut().insert((kind, file));
        self.extents(first, &mut runs, &mut have, total, claim)?;
        while have < total {
            let more = overflow
                .0
                .get(&(kind, file, have as u32))
                .ok_or_else(|| self.bad("fork without its extents overflow record"))?;
            let before = have;
            self.extents(more, &mut runs, &mut have, total, claim)?;
            if have == before {
                return Err(self.bad("extents overflow record is empty"));
            }
        }
        if size > total * self.block {
            return Err(self.bad("fork larger than its blocks"));
        }
        Fork::new(size, runs.into_iter().map(Run::Data).collect())
    }

    fn extents(
        &self,
        list: &[u8],
        runs: &mut Vec<Span>,
        have: &mut u64,
        total: u64,
        claim: bool,
    ) -> Result<(), ArchiveError> {
        let wide = self.name != classic::NAME;
        let mut ended = false;
        for extent in list.chunks_exact(if wide { 8 } else { 4 }) {
            let (start, count) = if wide {
                (be32(extent, 0), be32(extent, 4))
            } else {
                (be16(extent, 0), be16(extent, 2))
            };
            if count == 0 {
                ended = true;
                continue;
            }
            if ended || *have + count > total {
                return Err(self.bad("extents disagree with the block count"));
            }
            if start + count > self.blocks || !self.allocated(start, count) {
                return Err(self.bad("extent in unallocated or missing blocks"));
            }
            if claim {
                self.claim(start, count)?;
            }
            runs.push(self.image.table(start * self.block, count, self.block)?);
            *have += count;
        }
        Ok(())
    }
}

/// A clean journal has nothing to replay. ArcForge never replays one.
fn journal(ix: &mut Index<'_>, image: Span, block: u64, info: u64) -> Result<(), ArchiveError> {
    let b = ix.read(image.part(info * block, 52)?)?;
    let flags = be32(&b, 0);
    if flags & 2 != 0 {
        return Err(ArchiveError::Unsupported(
            "This HFS+ volume keeps its journal on another device.".into(),
        ));
    }
    if flags & 1 == 0 || flags & 4 != 0 {
        return Ok(()); // No journal in use, or one that was never written.
    }
    let header = ix.read(image.part(be64(&b, 36), 32)?)?;
    let (start, end) = match &header[..8] {
        [0x4a, 0x4e, 0x4c, 0x78, 0x12, 0x34, 0x56, 0x78] => (be64(&header, 8), be64(&header, 16)),
        [0x78, 0x4c, 0x4e, 0x4a, 0x78, 0x56, 0x34, 0x12] => (
            u64::from_le_bytes(header[8..16].try_into().expect("eight bytes")),
            u64::from_le_bytes(header[16..24].try_into().expect("eight bytes")),
        ),
        _ => return Err(bad("invalid HFS+ journal header")),
    };
    if start != end {
        return Err(ArchiveError::Unsupported(
            "This HFS+ volume has journal transactions that were not written to it. Mount it once on a Mac to complete them; ArcForge does not replay journals.".into(),
        ));
    }
    Ok(())
}

/// Extents beyond the eight in a fork record, by fork type, file ID and
/// the first block they map.
#[derive(Default)]
pub(super) struct Overflow(BTreeMap<(u8, u32, u32), Vec<u8>>);

impl Overflow {
    fn read(ix: &mut Index<'_>, volume: &Volume, h: &[u8]) -> Result<Self, ArchiveError> {
        if be32(h, 192 + 12) == 0 {
            return Ok(Self::default());
        }
        let fork = volume.fork(&h[192..272], EXTENTS_FILE, DATA, &Self::default())?;
        let tree = Tree::open(ix, fork, false)?;
        let mut map = BTreeMap::new();
        tree.leaves(ix, |ix, key, data, _| {
            if key.len() < 10 || data.len() < 64 {
                return Err(bad("short HFS+ extents overflow record"));
            }
            ix.retain(96)?;
            let id = (key[0], be32(key, 2) as u32, be32(key, 6) as u32);
            if map.insert(id, data[..64].to_vec()).is_some() {
                return Err(bad("repeated HFS+ extents overflow record"));
            }
            Ok(())
        })?;
        Ok(Self(map))
    }
}

/// The extended attributes of each catalog node, by its ID, in name order.
#[derive(Default)]
pub(super) struct Attributes(BTreeMap<u32, Vec<(String, Value)>>);

impl Attributes {
    fn read(ix: &mut Index<'_>, volume: &Volume, tree: Tree) -> Result<Self, ArchiveError> {
        let mut found: BTreeMap<u32, Vec<(String, Value)>> = BTreeMap::new();
        let mut forks = Vec::new();
        // Extents past the eight of a large value's fork record, by owner,
        // name and the first fork block they map.
        let mut more: BTreeMap<(u32, String, u32), Vec<u8>> = BTreeMap::new();
        let spans = |at: u64, len: u64| tree.fork().spans(at, len);
        tree.leaves(ix, |ix, key, data, at| {
            if key.len() < 12 || data.len() < 16 {
                return Err(bad("short HFS+ attribute record"));
            }
            let file = be32(key, 2) as u32;
            let start = be32(key, 6) as u32;
            let units = be16(key, 10) as usize;
            let raw = key
                .get(12..12 + 2 * units)
                .ok_or_else(|| bad("short HFS+ attribute name"))?;
            let name = catalog::utf16(raw).ok_or_else(|| bad("invalid HFS+ attribute name"))?;
            ix.retain((name.len() + 96) as u64)?;
            match be32(data, 0) {
                0x10 if start == 0 => {
                    let size = be32(data, 12) as usize;
                    let value = data
                        .get(16..16 + size)
                        .ok_or_else(|| bad("short HFS+ inline attribute"))?;
                    ix.retain(size as u64)?;
                    let place = spans(at + 16, size as u64)?;
                    found
                        .entry(file)
                        .or_default()
                        .push((name, Value::Inline(value.to_vec(), place)));
                }
                0x20 if start == 0 && data.len() >= 88 => {
                    forks.push((file, name, data[8..88].to_vec()));
                }
                0x30 if start > 0 && data.len() >= 72 => {
                    more.insert((file, name, start), data[8..72].to_vec());
                }
                _ => return Err(bad("unknown HFS+ attribute record")),
            }
            Ok(())
        })?;
        for (n, (file, name, record)) in forks.into_iter().enumerate() {
            // Each attribute fork owns its blocks: `owner` numbers them.
            let owner = u32::try_from(n).map_err(|_| bad("too many HFS+ attribute forks"))?;
            let mut extra = Overflow::default();
            let keys: Vec<_> = more
                .range((file, name.clone(), 0)..=(file, name.clone(), u32::MAX))
                .map(|(key, _)| key.clone())
                .collect();
            for key in keys {
                let extents = more.remove(&key).expect("listed key");
                extra.0.insert((ATTRIBUTE, owner, key.2), extents);
            }
            let fork = volume.fork(&record, owner, ATTRIBUTE, &extra)?;
            found
                .entry(file)
                .or_default()
                .push((name, Value::Fork(fork)));
        }
        if !more.is_empty() {
            return Err(bad("HFS+ attribute extents without their value"));
        }
        for list in found.values_mut() {
            list.sort_by(|a, b| a.0.cmp(&b.0));
            if list.windows(2).any(|pair| pair[0].0 == pair[1].0) {
                return Err(bad("repeated HFS+ attribute"));
            }
        }
        Ok(Self(found))
    }

    pub(super) fn of(&self, id: u32) -> &[(String, Value)] {
        self.0.get(&id).map_or(&[], Vec::as_slice)
    }
}
