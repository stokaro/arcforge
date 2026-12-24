//! The snapshots of APFS volumes, as a view next to the current files. A
//! volume keeps a tree with two records for each snapshot: its time, flags
//! and superblock by transaction, and its transaction by name.
//!
//! Each snapshot is listed as an image of the whole container, with the
//! stored blocks but for two changes in the superblocks: the snapshot's
//! volume is the only one, and it is marked to go back to the snapshot.
//! macOS mounts such an image with the files of that time, and ArcForge
//! opens it the same way.
use super::super::super::index::{Index, Piece, Span, bad, le16, le32, le64};
use super::super::filesystem;
use super::super::image::Mapping;
use super::{
    BTREE, COPY_NOTE, Checkpoint, Container, MAX_VOLUMES, PHYSICAL, SNAPSHOT_TREE, Superblock,
    VOLUMES, btree, checkpoint, checksum, files,
};
use crate::archive::{ArchiveError, FormatDetail};
use std::collections::BTreeMap;
use std::sync::Arc;

const ID_MASK: u64 = 0x0fff_ffff_ffff_ffff;
const METADATA: u64 = 1;
const NAME: u64 = 11;
/// The snapshot's files are gone, or its removal is not finished.
const INCOMPLETE: u64 = 0x1 | 0x2;
/// Where a volume superblock keeps the transaction of the snapshot to go
/// back to, followed by the block of the snapshot's superblock.
const REVERT: usize = 160;
/// The longest file name, in bytes, that file systems take.
const LONGEST: usize = 255;

pub(super) struct Snapshot {
    pub xid: u64,
    pub name: String,
    superblock: u64,
    /// Nanoseconds since 1970.
    created: u64,
    flags: u64,
}

impl Snapshot {
    /// The volume's superblock as it was for this snapshot.
    pub fn superblock(
        &self,
        ix: &mut Index<'_>,
        c: &Container,
        live: &Superblock,
    ) -> Result<Superblock, ArchiveError> {
        if self.flags & INCOMPLETE != 0 {
            return Err(ArchiveError::Unsupported(format!(
                "The snapshot “{}” is being removed, so its files are not complete.",
                self.name
            )));
        }
        let past = Superblock::read(ix, c, self.superblock, self.superblock)?;
        if le64(&past.data, 16) > self.xid || past.data[240..256] != live.data[240..256] {
            return Err(bad("APFS snapshot of another volume or time"));
        }
        Ok(past)
    }
}

/// The snapshots of the volume with superblock `live`, oldest first.
fn list(
    ix: &mut Index<'_>,
    c: &Container,
    live: &Superblock,
) -> Result<Vec<Snapshot>, ArchiveError> {
    if live.snapshots() == 0 {
        return Ok(Vec::new());
    }
    if le32(&live.data, 124) != (PHYSICAL | BTREE) {
        return Err(bad("unexpected APFS snapshot tree type"));
    }
    let mut found = Vec::new();
    let mut names = BTreeMap::new();
    btree::walk(
        ix,
        c,
        le64(&live.data, 152),
        SNAPSHOT_TREE,
        &|oid| Ok(oid),
        true,
        &mut |ix, key, value, _| {
            if key.len() < 8 {
                return Err(bad("short APFS snapshot key"));
            }
            let header = le64(key, 0);
            ix.retain((key.len() + value.len() + 128) as u64)?;
            match header >> 60 {
                METADATA => {
                    if value.len() < 50 {
                        return Err(bad("short APFS snapshot record"));
                    }
                    let (_, name) = files::name(&value[50..], le16(value, 48) as usize)?;
                    found.push(Snapshot {
                        xid: header & ID_MASK,
                        name: name.to_owned(),
                        superblock: le64(value, 8),
                        created: le64(value, 16),
                        flags: le32(value, 44),
                    });
                }
                NAME => {
                    if key.len() < 10 || value.len() < 8 {
                        return Err(bad("short APFS snapshot name"));
                    }
                    let (_, name) = files::name(&key[10..], le16(key, 8) as usize)?;
                    names.insert(name.to_owned(), le64(value, 0));
                }
                _ => return Err(bad("unknown APFS snapshot record")),
            }
            Ok(())
        },
    )?;
    if found.len() as u64 != live.snapshots()
        || found.len() != names.len()
        || found.iter().any(|s| names.get(&s.name) != Some(&s.xid))
    {
        return Err(bad("APFS snapshot records disagree with each other"));
    }
    Ok(found)
}

/// The snapshot the volume is marked to go back to at its next mount, with
/// the superblock it had then.
pub(super) fn target(
    ix: &mut Index<'_>,
    c: &Container,
    live: &Superblock,
) -> Result<Option<(Snapshot, Superblock)>, ArchiveError> {
    let xid = le64(&live.data, REVERT);
    let superblock = le64(&live.data, REVERT + 8);
    if xid == 0 && superblock == 0 {
        return Ok(None);
    }
    // The transaction decides when both are set.
    let snapshot = list(ix, c, live)?
        .into_iter()
        .find(|s| {
            if xid != 0 {
                s.xid == xid
            } else {
                s.superblock == superblock
            }
        })
        .ok_or_else(|| bad("APFS volume goes back to a snapshot it does not have"))?;
    let past = snapshot.superblock(ix, c, live)?;
    Ok(Some((snapshot, past)))
}

/// Whether a volume that ArcForge reads has snapshots.
pub(in super::super) fn has(ix: &mut Index<'_>, image: Span) -> Result<bool, ArchiveError> {
    let (c, newest) = checkpoint(ix, image)?;
    Ok(Superblock::all(ix, &c, &newest[0].1)?
        .iter()
        .any(|volume| volume.refusal.is_none() && volume.snapshots() > 0))
}

/// List an image of each snapshot. Those of several volumes are in a folder
/// named after their volume.
pub(in super::super) fn read(ix: &mut Index<'_>, image: Span) -> Result<(), ArchiveError> {
    let (c, newest) = checkpoint(ix, image)?;
    let volumes = Superblock::all(ix, &c, &newest[0].1)?;
    ix.fact("File system", "APFS");
    let single = volumes.len() == 1;
    let mut used = Vec::new();
    let mut total = 0;
    let mut damaged = false;
    for live in &volumes {
        if live.snapshots() == 0 {
            continue;
        }
        // One volume that is not read does not hide the others.
        let found = match &live.refusal {
            Some(reason) if single => return Err(ArchiveError::Unsupported(reason.clone())),
            Some(reason) => Err(reason.clone()),
            None => match list(ix, &c, live) {
                Err(ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason))
                    if !single =>
                {
                    damaged = true;
                    Err(reason)
                }
                found => Ok(found?),
            },
        };
        let folder = if single {
            String::new()
        } else {
            let details = found
                .as_ref()
                .err()
                .map(|reason| FormatDetail::new("Not read", reason.clone()))
                .into_iter()
                .collect();
            files::volume_folder(ix, &live.name, &mut used, details, found.is_err())?
        };
        for snapshot in found.unwrap_or_default() {
            total += 1;
            publish(ix, &c, &newest, live, &snapshot, &folder)?;
        }
    }
    if total == 0 && !damaged {
        return Err(ArchiveError::Unsupported(
            "This APFS container has no snapshots that ArcForge reads.".into(),
        ));
    }
    ix.fact("Snapshots", total.to_string());
    if total > 0 {
        ix.warnings.push(COPY_NOTE.into());
    }
    Ok(())
}

fn publish(
    ix: &mut Index<'_>,
    c: &Container,
    newest: &[Checkpoint],
    live: &Superblock,
    snapshot: &Snapshot,
    folder: &str,
) -> Result<(), ArchiveError> {
    let named = format!("{}.img", snapshot.name);
    let path = if named.len() > LONGEST {
        filesystem::unix_path(folder, &format!("Snapshot {}.img", snapshot.xid))?
    } else {
        filesystem::unix_path(folder, &named)
            .or_else(|_| filesystem::unix_path(folder, &format!("Snapshot {}.img", snapshot.xid)))?
    };
    // One damaged snapshot does not hide the others.
    let piece = match snapshot.superblock(ix, c, live) {
        Ok(past) => match past.refusal {
            Some(reason) => Err((reason, false)),
            None => Ok(Piece::Disk(Arc::new(image_of(
                ix, c, newest, live, snapshot,
            )?))),
        },
        Err(ArchiveError::InvalidArchive(reason)) => Err((reason, true)),
        Err(ArchiveError::Unsupported(reason)) => Err((reason, false)),
        Err(error) => return Err(error),
    };
    let size = c.image.len;
    let piece = piece.unwrap_or_else(|(reason, damaged)| Piece::NotRead {
        reason,
        size: Some(size),
        damaged,
    });
    let details = vec![
        FormatDetail::new("Volume", live.name.clone()),
        FormatDetail::new("Snapshot", snapshot.name.clone()),
        FormatDetail::new("Transaction ID", snapshot.xid.to_string()),
    ];
    let id = ix.add(path, snapshot.name.as_bytes(), 0, vec![piece], details)?;
    let row = ix.row_mut(id);
    row.modified_time.utc_seconds = i64::try_from(snapshot.created / 1_000_000_000).ok();
    row.modified = row.modified_time.in_zone(&jiff::tz::TimeZone::UTC);
    Ok(())
}

/// The container with the volume of `live` alone, marked to go back to
/// `snapshot`.
fn image_of(
    ix: &mut Index<'_>,
    c: &Container,
    newest: &[Checkpoint],
    live: &Superblock,
    snapshot: &Snapshot,
) -> Result<Mapping, ArchiveError> {
    let mut map = Mapping::with_sector(c.block);
    map.data(ix, c.image)?;
    let mut volume = live.data.clone();
    volume[REVERT..REVERT + 8].copy_from_slice(&snapshot.xid.to_le_bytes());
    volume[REVERT + 8..REVERT + 16].copy_from_slice(&snapshot.superblock.to_le_bytes());
    let mut changes = vec![(live.addr, sealed(volume), REVERT..REVERT + 16)];
    let ids = VOLUMES..VOLUMES + 8 * MAX_VOLUMES as usize;
    for (addr, superblock) in newest {
        let mut container = superblock.clone();
        for id in container[ids.clone()].as_chunks_mut::<8>().0 {
            if u64::from_le_bytes(*id) != le64(&live.data, 8) {
                *id = [0; 8];
            }
        }
        if container != *superblock {
            changes.push((*addr, sealed(container), ids.clone()));
        }
    }
    changes.sort_by_key(|(addr, _, _)| *addr);
    for (addr, block, changed) in changes {
        let at = addr * c.block;
        map.patch(ix, at, &block[..8])?;
        map.patch(ix, at + changed.start as u64, &block[changed])?;
    }
    Ok(map)
}

/// Store the checksum of a changed object.
fn sealed(mut object: Vec<u8>) -> Vec<u8> {
    let sum = checksum(&object);
    object[..8].copy_from_slice(&sum.to_le_bytes());
    object
}
