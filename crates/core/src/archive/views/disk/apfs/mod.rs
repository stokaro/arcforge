//! APFS containers (Apple File System Reference), read only. The newest
//! valid checkpoint superblock names the container's object map, which
//! finds each volume; a volume's own object map finds the nodes of its
//! file-system tree. ArcForge walks that tree whole, checks every node's
//! checksum, type and level, and reaches each record from the root folder.
//! Encrypted and sealed volumes and Fusion containers are refused; none is
//! read in part. A volume's snapshots are a view of their own, and a volume
//! marked to go back to one of them shows the files of that snapshot.
mod btree;
mod files;
mod snapshots;

use super::super::index::{Index, Span, bad, le32, le64};
use crate::archive::{ArchiveError, FormatDetail};
use std::cmp::Ordering;
use std::collections::BTreeMap;

pub(super) use snapshots::{has as has_snapshots, read as read_snapshots};

pub(super) const APFS: &str = "apfs";
pub(in super::super) const SNAPSHOTS: &str = "apfs-snapshots";
/// A snapshot image holds every block, so it can give away more than it
/// shows.
pub(in super::super) const COPY_NOTE: &str = "A snapshot image is a copy of the whole container. Newer files and other volumes in it are hidden, not erased.";

const ENCRYPTED: u64 = 0x1000_0000;
const TYPE_MASK: u64 = 0xffff;
const NX_SUPERBLOCK: u64 = 1;
const BTREE: u64 = 2;
const BTREE_NODE: u64 = 3;
const OMAP: u64 = 0x0b;
const FS: u64 = 0x0d;
const FSTREE: u64 = 0x0e;
const SNAPSHOT_TREE: u64 = 0x10;
/// An object found by its block and not through an object map.
const PHYSICAL: u64 = 0x4000_0000;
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

/// A container superblock and the block that holds it.
type Checkpoint = (u64, Vec<u8>);

/// The most superblocks of one transaction. macOS writes one in the
/// checkpoint area and a copy in block zero.
const MAX_COPIES: usize = 4;

/// The newest container superblock with a valid checksum among the copy in
/// block zero and those in the checkpoint area. A container unmounted
/// cleanly has two of the same transaction, which differ in their counters.
fn checkpoint(
    ix: &mut Index<'_>,
    image: Span,
) -> Result<(Container, Vec<Checkpoint>), ArchiveError> {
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
    let mut newest = vec![(0, first)];
    for addr in base..base + count {
        ix.check()?;
        let b = ix.read(image.part(addr * block, block)?)?;
        if le32(&b, 24) & TYPE_MASK != NX_SUPERBLOCK || !identify(&b) || checksum(&b) != le64(&b, 0)
        {
            continue;
        }
        match le64(&b, 16).cmp(&le64(&newest[0].1, 16)) {
            Ordering::Greater => newest = vec![(addr, b)],
            Ordering::Equal if newest.len() == MAX_COPIES => {
                return Err(bad("APFS container superblock repeated in its checkpoints"));
            }
            Ordering::Equal => newest.push((addr, b)),
            Ordering::Less => {}
        }
    }
    let nx = &newest[0].1;
    if le32(nx, 36) != block || le64(nx, 40) != blocks {
        return Err(bad("APFS checkpoint disagrees with the container size"));
    }
    let features = le64(nx, 64);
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
        xid: le64(nx, 16),
    };
    Ok((container, newest))
}

/// The most volumes a container has, and where their object IDs start in
/// its superblock.
const MAX_VOLUMES: u64 = 100;
const VOLUMES: usize = 184;

/// The superblock of a volume, or of one of its snapshots.
struct Superblock {
    /// The block that holds it.
    addr: u64,
    data: Vec<u8>,
    name: String,
    /// Why ArcForge does not read the volume's files.
    refusal: Option<String>,
}

impl Superblock {
    /// The superblock at `addr` with object ID `oid`.
    fn read(ix: &mut Index<'_>, c: &Container, addr: u64, oid: u64) -> Result<Self, ArchiveError> {
        let (data, _) = c.object(ix, addr, FS, 0)?;
        if le64(&data, 8) != oid || &data[32..36] != b"APSB" {
            return Err(bad("invalid APFS volume superblock"));
        }
        let raw = &data[704..960];
        let raw = &raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len())];
        let name = std::str::from_utf8(raw)
            .map_err(|_| bad("invalid APFS volume name"))?
            .to_owned();
        let features = le64(&data, 56);
        let refusal = if le64(&data, 264) & UNENCRYPTED == 0 {
            Some("is encrypted. ArcForge does not unlock APFS volumes.")
        } else if features & SEALED != 0 {
            Some("is a sealed system volume, which ArcForge does not read yet.")
        } else if features & !KNOWN_VOLUME != 0 {
            Some("uses features that ArcForge does not read yet.")
        } else {
            None
        }
        .map(|reason| format!("The APFS volume “{name}” {reason}"));
        Ok(Self {
            addr,
            data,
            name,
            refusal,
        })
    }

    /// The superblocks of every volume, in the order the container `nx`
    /// lists them.
    fn all(ix: &mut Index<'_>, c: &Container, nx: &[u8]) -> Result<Vec<Self>, ArchiveError> {
        let omap = Omap::read(ix, c, le64(nx, 160))?;
        let mut volumes = Vec::new();
        for i in 0..le32(nx, 180).min(MAX_VOLUMES) as usize {
            let oid = le64(nx, VOLUMES + 8 * i);
            if oid != 0 {
                volumes.push(Self::read(ix, c, omap.find(oid, c.xid)?, oid)?);
            }
        }
        if volumes.is_empty() {
            return Err(bad("APFS container without volumes"));
        }
        Ok(volumes)
    }

    fn snapshots(&self) -> u64 {
        le64(&self.data, 216)
    }
}

/// A volume whose files are read, with the object map and tree of them.
struct Volume {
    name: String,
    features: u64,
    omap: Omap,
    /// The transaction whose files are read.
    xid: u64,
    root: u64,
    snapshots: u64,
    /// The snapshot the volume is marked to go back to. macOS shows its
    /// files from the next mount on, and so does ArcForge.
    reverts: Option<String>,
}

impl Volume {
    /// The files of the volume with superblock `live`, or the reason why
    /// they are not read. A mark that names a damaged snapshot is such a
    /// reason next to `other` volumes, which stay readable.
    fn read(
        ix: &mut Index<'_>,
        c: &Container,
        live: &Superblock,
        other: bool,
    ) -> Result<Result<Self, String>, ArchiveError> {
        if let Some(reason) = &live.refusal {
            return Ok(Err(reason.clone()));
        }
        // A snapshot keeps a superblock without an object map: the live
        // map holds the objects of every snapshot.
        let omap = le64(&live.data, 128);
        let (target, past) = match snapshots::target(ix, c, live) {
            Ok(found) => found.unzip(),
            Err(ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason))
                if other =>
            {
                return Ok(Err(format!(
                    "The volume is marked to go back to a snapshot that cannot be read: {reason}"
                )));
            }
            Err(error) => return Err(error),
        };
        let shown = past.as_ref().unwrap_or(live);
        if let Some(reason) = &shown.refusal {
            return Ok(Err(reason.clone()));
        }
        if le32(&shown.data, 116) != BTREE || le32(&shown.data, 120) != (PHYSICAL | BTREE) {
            return Err(bad("unexpected APFS volume tree types"));
        }
        Ok(Ok(Self {
            name: shown.name.clone(),
            features: le64(&shown.data, 56),
            omap: Omap::read(ix, c, omap)?,
            xid: target.as_ref().map_or(c.xid, |snapshot| snapshot.xid),
            root: le64(&shown.data, 136),
            snapshots: live.snapshots(),
            reverts: target.map(|snapshot| snapshot.name),
        }))
    }
}

pub(super) fn read(ix: &mut Index<'_>, image: Span) -> Result<(), ArchiveError> {
    let (c, newest) = checkpoint(ix, image)?;
    let mut volumes = Vec::new();
    let superblocks = Superblock::all(ix, &c, &newest[0].1)?;
    let several = superblocks.len() > 1;
    for live in superblocks {
        let volume = Volume::read(ix, &c, &live, several)?;
        volumes.push(volume.map_err(|reason| (live.name, reason)));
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
                    format!("{}; see APFS snapshots in Open As", volume.snapshots),
                ));
            }
            if let Some(name) = &volume.reverts {
                details.push((
                    "Goes back to",
                    format!("The snapshot “{name}”, whose files are shown"),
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
