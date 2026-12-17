//! APFS containers (Apple File System Reference), read only. The newest
//! valid checkpoint superblock names the container's object map, which
//! finds each volume; a volume's own object map finds the nodes of its
//! file-system tree. ArcForge walks that tree whole, checks every node's
//! checksum, type and level, and reaches each record from the root folder.
//! Encrypted and sealed volumes and Fusion containers are refused, and
//! snapshots are named; none is read in part.
mod btree;
mod files;

use super::super::index::{Index, Span, bad, le32, le64};
use crate::archive::{ArchiveError, FormatDetail};
use std::collections::BTreeMap;

pub(super) const APFS: &str = "apfs";

const ENCRYPTED: u64 = 0x1000_0000;
const TYPE_MASK: u64 = 0xffff;
const NX_SUPERBLOCK: u64 = 1;
const BTREE: u64 = 2;
const BTREE_NODE: u64 = 3;
const OMAP: u64 = 0x0b;
const FS: u64 = 0x0d;
const FSTREE: u64 = 0x0e;
/// Container features ArcForge reads: version 1 and 2 layouts.
const KNOWN_CONTAINER: u64 = 0x3;
const FUSION: u64 = 0x100;
/// Volume features: case and normalization insensitivity.
const CASE_INSENSITIVE: u64 = 0x1;
const NORMALIZATION_INSENSITIVE: u64 = 0x8;
const SEALED: u64 = 0x20;
const KNOWN_VOLUME: u64 = CASE_INSENSITIVE | 0x2 | NORMALIZATION_INSENSITIVE;
const UNENCRYPTED: u64 = 0x1;

/// The container superblock: "NXSB" 32 bytes in, after a plausible block
/// size and count.
pub(super) fn identify(s: &[u8]) -> bool {
    s.len() >= 48 && &s[32..36] == b"NXSB" && {
        let block = le32(s, 36);
        block.is_power_of_two() && (4096..=65536).contains(&block) && le64(s, 40) > 0
    }
}

/// Fletcher-64 over an object but its checksum field.
fn checksum(block: &[u8]) -> u64 {
    const M: u64 = 0xffff_ffff;
    let (mut a, mut b) = (0u64, 0u64);
    for word in block[8..].as_chunks::<4>().0 {
        a = (a + u64::from(u32::from_le_bytes(*word))) % M;
        b = (b + a) % M;
    }
    let low = M - (a + b) % M;
    let high = M - (a + low) % M;
    (high << 32) | low
}

pub(super) struct Container {
    image: Span,
    block: u64,
    blocks: u64,
    /// The transaction of the checkpoint read.
    xid: u64,
}

impl Container {
    /// The image bytes of `count` blocks from `start`.
    fn blocks(&self, start: u64, count: u64) -> Result<Span, ArchiveError> {
        if start
            .checked_add(count)
            .is_none_or(|end| start == 0 || end > self.blocks)
        {
            return Err(bad("APFS block outside the container"));
        }
        self.image.table(start * self.block, count, self.block)
    }

    /// The object at physical block `addr`, with a valid checksum, the
    /// expected type and subtype, and no newer than the checkpoint.
    fn object(
        &self,
        ix: &mut Index<'_>,
        addr: u64,
        kind: u64,
        subtype: u64,
    ) -> Result<(Vec<u8>, Span), ArchiveError> {
        let span = self.blocks(addr, 1)?;
        let b = ix.read(span)?;
        if checksum(&b) != le64(&b, 0) {
            return Err(bad("APFS object checksum mismatch"));
        }
        let t = le32(&b, 24);
        if t & ENCRYPTED != 0 {
            return Err(ArchiveError::Unsupported(
                "This APFS volume is encrypted. ArcForge does not unlock APFS volumes.".into(),
            ));
        }
        if t & TYPE_MASK != kind || le32(&b, 28) != subtype {
            return Err(bad("unexpected APFS object type"));
        }
        if le64(&b, 16) > self.xid {
            return Err(bad("APFS object newer than its checkpoint"));
        }
        Ok((b, span))
    }
}

/// The physical address of each virtual object, by object ID and the
/// transaction that wrote it.
struct Omap(BTreeMap<(u64, u64), u64>);

impl Omap {
    fn read(ix: &mut Index<'_>, c: &Container, addr: u64) -> Result<Self, ArchiveError> {
        let (o, _) = c.object(ix, addr, OMAP, 0)?;
        if le64(&o, 8) != addr {
            return Err(bad("APFS object map at the wrong address"));
        }
        let mut map = BTreeMap::new();
        btree::walk(
            ix,
            c,
            le64(&o, 48),
            OMAP,
            &|oid| Ok(oid),
            true,
            &mut |ix, key, value, _| {
                if key.len() != 16 || value.len() != 16 {
                    return Err(bad("invalid APFS object map record"));
                }
                ix.retain(64)?;
                let flags = le32(value, 0);
                if flags & 0x4 != 0 {
                    return Err(ArchiveError::Unsupported(
                        "This APFS volume is encrypted. ArcForge does not unlock APFS volumes."
                            .into(),
                    ));
                }
                // A deleted mapping hides older ones of the same object.
                let addr = if flags & 0x1 != 0 { 0 } else { le64(value, 8) };
                if map.insert((le64(key, 0), le64(key, 8)), addr).is_some() {
                    return Err(bad("repeated APFS object map record"));
                }
                Ok(())
            },
        )?;
        Ok(Self(map))
    }

    fn find(&self, oid: u64, xid: u64) -> Result<u64, ArchiveError> {
        match self.0.range((oid, 0)..=(oid, xid)).next_back() {
            Some((_, &addr)) if addr != 0 => Ok(addr),
            _ => Err(bad("APFS object missing from its object map")),
        }
    }
}

/// The newest container superblock with a valid checksum among the copy in
/// block zero and those in the checkpoint area.
fn checkpoint(ix: &mut Index<'_>, image: Span) -> Result<(Container, Vec<u8>), ArchiveError> {
    let head = ix.read(image.part(0, 4096)?)?;
    if !identify(&head) {
        return Err(bad("missing APFS container superblock"));
    }
    let block = le32(&head, 36);
    let blocks = le64(&head, 40);
    let first = ix.read(image.part(0, block)?)?;
    if checksum(&first) != le64(&first, 0) {
        return Err(bad("APFS container superblock checksum mismatch"));
    }
    let image = image
        .table(0, blocks, block)
        .map_err(|_| bad("APFS container longer than its image"))?;
    let count = le32(&first, 104);
    if count & 0x8000_0000 != 0 {
        return Err(ArchiveError::Unsupported(
            "This APFS container keeps its checkpoints in a tree, which ArcForge does not read."
                .into(),
        ));
    }
    let base = le64(&first, 112);
    if base.checked_add(count).is_none_or(|end| end > blocks) {
        return Err(bad("APFS checkpoint area outside the container"));
    }
    let mut newest = first;
    for i in 0..count {
        ix.check()?;
        let b = ix.read(image.part((base + i) * block, block)?)?;
        if le32(&b, 24) & TYPE_MASK == NX_SUPERBLOCK
            && identify(&b)
            && checksum(&b) == le64(&b, 0)
            && le64(&b, 16) > le64(&newest, 16)
        {
            newest = b;
        }
    }
    let nx = newest;
    if le32(&nx, 36) != block || le64(&nx, 40) != blocks {
        return Err(bad("APFS checkpoint disagrees with the container size"));
    }
    let features = le64(&nx, 64);
    if features & FUSION != 0 {
        return Err(ArchiveError::Unsupported(
            "This is a Fusion APFS container, which spans two disks. ArcForge does not read it."
                .into(),
        ));
    }
    if features & !KNOWN_CONTAINER != 0 {
        return Err(ArchiveError::Unsupported(
            "This APFS container uses features that ArcForge does not read yet.".into(),
        ));
    }
    let container = Container {
        image,
        block,
        blocks,
        xid: le64(&nx, 16),
    };
    Ok((container, nx))
}

/// A volume of the container, with the object map and tree of its files.
struct Volume {
    name: String,
    features: u64,
    omap: Omap,
    root: u64,
    snapshots: u64,
}

impl Volume {
    fn read(
        ix: &mut Index<'_>,
        c: &Container,
        omap: &Omap,
        oid: u64,
    ) -> Result<Result<Self, (String, String)>, ArchiveError> {
        let addr = omap.find(oid, c.xid)?;
        let (v, _) = c.object(ix, addr, FS, 0)?;
        if le64(&v, 8) != oid || &v[32..36] != b"APSB" {
            return Err(bad("invalid APFS volume superblock"));
        }
        let raw = &v[704..960];
        let raw = &raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len())];
        let name = std::str::from_utf8(raw)
            .map_err(|_| bad("invalid APFS volume name"))?
            .to_owned();
        let features = le64(&v, 56);
        let refusal = if le64(&v, 264) & UNENCRYPTED == 0 {
            Some("is encrypted. ArcForge does not unlock APFS volumes.")
        } else if features & SEALED != 0 {
            Some("is a sealed system volume, which ArcForge does not read yet.")
        } else if features & !KNOWN_VOLUME != 0 {
            Some("uses features that ArcForge does not read yet.")
        } else {
            None
        };
        if let Some(reason) = refusal {
            return Ok(Err((
                name.clone(),
                format!("The APFS volume “{name}” {reason}"),
            )));
        }
        if le32(&v, 116) != BTREE || le32(&v, 120) != (0x4000_0000 | BTREE) {
            return Err(bad("unexpected APFS volume tree types"));
        }
        let omap = Omap::read(ix, c, le64(&v, 128))?;
        Ok(Ok(Self {
            name,
            features,
            omap,
            root: le64(&v, 136),
            snapshots: le64(&v, 216),
        }))
    }
}

pub(super) fn read(ix: &mut Index<'_>, image: Span) -> Result<(), ArchiveError> {
    let (c, nx) = checkpoint(ix, image)?;
    let omap = Omap::read(ix, &c, le64(&nx, 160))?;
    let most = le32(&nx, 180).min(100) as usize;
    let ids: Vec<u64> = (0..most)
        .map(|i| le64(&nx, 184 + 8 * i))
        .filter(|&oid| oid != 0)
        .collect();
    if ids.is_empty() {
        return Err(bad("APFS container without volumes"));
    }
    let mut volumes = Vec::new();
    for &oid in &ids {
        volumes.push(Volume::read(ix, &c, &omap, oid)?);
    }
    ix.fact("File system", "APFS");
    ix.fact("Block size", c.block.to_string());
    if let [Err((_, reason))] = volumes.as_slice() {
        return Err(ArchiveError::Unsupported(reason.clone()));
    }
    let single = volumes.len() == 1;
    let mut used = Vec::new();
    let mut names = Vec::new();
    for volume in &volumes {
        let (name, refusal) = match volume {
            Ok(volume) => (&volume.name, None),
            Err((name, reason)) => (name, Some(reason)),
        };
        let mut details = Vec::new();
        if let Ok(volume) = volume {
            let case = if volume.features & CASE_INSENSITIVE != 0 {
                "Case-insensitive"
            } else {
                "Case-sensitive"
            };
            details.push(("Names", case.to_owned()));
            if volume.snapshots > 0 {
                details.push((
                    "Snapshots",
                    format!(
                        "{}; ArcForge shows the current files only",
                        volume.snapshots
                    ),
                ));
            }
        }
        if single {
            ix.fact("Volume name", name.clone());
            for (label, value) in details {
                ix.fact(label, value);
            }
            files::publish(ix, &c, volume.as_ref().expect("checked above"), "")?;
            continue;
        }
        names.push(match refusal {
            None => name.clone(),
            Some(_) => format!("{name} (not read)"),
        });
        if let Some(reason) = refusal {
            details.push(("Not read", reason.clone()));
        }
        let details = details
            .into_iter()
            .map(|(label, value)| FormatDetail::new(label, value))
            .collect();
        let folder = files::volume_folder(ix, name, &mut used, details, refusal.is_some())?;
        if let Ok(volume) = volume {
            files::publish(ix, &c, volume, &folder)?;
        }
    }
    if !single {
        ix.fact("APFS volumes", names.join(", "));
    }
    Ok(())
}
