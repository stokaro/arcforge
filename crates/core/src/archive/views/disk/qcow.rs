//! QEMU standalone disks. Version 1 stores its own L2 width. Versions
//! 2 and 3 use a cluster for each table and count every allocated cluster.
use super::super::index::Ranges;
use super::{ArchiveError, Index, Mapping, Span, bad, be16, be32, be64};
use std::collections::BTreeMap;

pub(super) fn read(ix: &mut Index<'_>, image: Span, h: &[u8]) -> Result<(), ArchiveError> {
    let version = be32(h, 4);
    let minimum = match version {
        1 => 48,
        2 => 72,
        3 => 104,
        _ => return Err(ArchiveError::Unsupported("Unknown QCOW version.".into())),
    };
    if (h.len() as u64) < minimum {
        return Err(bad("short QCOW header"));
    }
    let backing = be64(h, 8);
    let length = be32(h, 16);
    if backing != 0 || length != 0 {
        if backing < minimum || length == 0 || image.part(backing, length).is_err() {
            return Err(bad("invalid QCOW backing file reference"));
        }
        return Err(ArchiveError::Unsupported(
            "ArcForge cannot open a QCOW backing chain. Choose a standalone image.".into(),
        ));
    }
    let size = be64(h, 24);
    if size == 0 || !size.is_multiple_of(512) {
        return Err(bad("invalid QCOW logical size"));
    }
    if be32(h, if version == 1 { 36 } else { 32 }) != 0 {
        return Err(ArchiveError::Unsupported(
            "Encrypted QCOW images are not supported.".into(),
        ));
    }
    let (shift, entries) = match version {
        1 if (9..=16).contains(&h[32]) && (6..=13).contains(&h[33]) => {
            (u64::from(h[32]), 1u64 << h[33])
        }
        2 | 3 if (9..=21).contains(&be32(h, 20)) => (be32(h, 20), 1u64 << (be32(h, 20) - 3)),
        _ => return Err(bad("invalid QCOW cluster or table width")),
    };
    let unit = 1u64 << shift;
    let group = unit * entries;
    let count = size.div_ceil(group);
    let (l1, mut allocation) = if version == 1 {
        let table = image.table(be64(h, 40), count, 8)?;
        let mut data = Ranges::default();
        data.add(image.part(0, 48)?)?;
        data.add(table)?;
        (table, Allocation::Legacy(data))
    } else {
        let capacity = be32(h, 36);
        if count > capacity || !be64(h, 40).is_multiple_of(unit) {
            return Err(bad("invalid QCOW2 level-one table"));
        }
        let table = image.table(be64(h, 40), capacity, 8)?;
        if be32(h, 60) != 0 || be64(h, 64) != 0 {
            return Err(ArchiveError::Unsupported(
                "QCOW2 images with snapshots are not supported.".into(),
            ));
        }
        if version == 3 && (h[72..96].iter().any(|b| *b != 0) || be32(h, 96) != 4) {
            return Err(ArchiveError::Unsupported("ArcForge reads clean, self-contained QCOW2 images with standard 16-bit reference counts.".into()));
        }
        let start = if version == 2 { 72 } else { be32(h, 100) };
        if version == 3 && (start < 104 || start > unit || !start.is_multiple_of(8)) {
            return Err(bad("invalid QCOW2 header length"));
        }
        ix.with_scratch(unit, |ix| {
            let head = ix.read(image.part(0, unit)?)?;
            extensions(&head, start as usize, version)
        })?;
        let mut alloc = references(ix, image, h, unit)?;
        alloc.claim(ix, image.part(0, unit)?)?;
        alloc.claim(ix, table)?;
        (table, alloc)
    };
    let mut map = Mapping::new();
    ix.with_scratch(4096 + entries * 8, |ix| {
        for at in (0..l1.len).step_by(4096) {
            let data = ix.read(l1.part(at, (l1.len - at).min(4096))?)?;
            for pointer in data.as_chunks::<8>().0 {
                let field = be64(pointer, 0);
                if field == 0 {
                    map.hole(ix, group.min(size - map.len))?;
                    continue;
                }
                if map.len == size {
                    return Err(bad("QCOW table past the logical disk"));
                }
                let offset = pointer_offset(field, version, unit)?;
                let area = image.table(offset, entries, 8)?;
                allocation.claim(ix, area)?;
                let level = ix.read(area)?;
                for (i, p) in level.as_chunks::<8>().0.iter().enumerate() {
                    if i % 1024 == 0 {
                        ix.check()?
                    }
                    let entry = be64(p, 0);
                    if map.len == size {
                        if entry != 0 {
                            return Err(bad("QCOW allocation past the logical disk"));
                        }
                        continue;
                    }
                    let len = (size - map.len).min(unit);
                    if entry == 0 || version == 3 && entry == 1 {
                        map.hole(ix, len)?;
                        continue;
                    }
                    if entry & (if version == 1 { 1 << 63 } else { 1 << 62 }) != 0 {
                        return Err(ArchiveError::Unsupported(
                            "This QCOW disk contains compressed clusters.".into(),
                        ));
                    }
                    let zero = version == 3 && entry & 1 != 0;
                    let physical = pointer_offset(entry - u64::from(zero), version, unit)?;
                    let storage = image.part(physical, unit)?;
                    allocation.claim(ix, storage)?;
                    if zero {
                        map.hole(ix, len)?
                    } else {
                        map.data(ix, storage.part(0, len)?)?
                    }
                }
            }
        }
        Ok(())
    })?;
    if let Allocation::Counted { remaining, .. } = allocation
        && remaining != 0
    {
        return Err(bad("unreferenced QCOW2 allocation in reference counts"));
    }
    map.publish(
        ix,
        size,
        match version {
            1 => "QCOW version 1",
            2 => "QCOW2 version 2",
            _ => "QCOW2 version 3",
        },
    )
}

fn pointer_offset(field: u64, version: u64, unit: u64) -> Result<u64, ArchiveError> {
    let at = if version == 1 {
        field
    } else {
        field & 0x00ff_ffff_ffff_fe00
    };
    if at == 0 || !at.is_multiple_of(unit) || version != 1 && field != at | (1 << 63) {
        return Err(bad("invalid QCOW table or data pointer"));
    }
    Ok(at)
}

fn extensions(header: &[u8], start: usize, version: u64) -> Result<(), ArchiveError> {
    if version == 3 && header[104..start].iter().any(|b| *b != 0) {
        return Err(ArchiveError::Unsupported(
            "Extended QCOW2 header fields are not supported.".into(),
        ));
    }
    let mut rest = &header[start..];
    while rest.len() >= 8 {
        match be32(rest, 0) {
            0 if be32(rest, 4) == 0 => return Ok(()),
            0x6803_f857 => {} // Names of feature bits, not their values.
            _ => {
                return Err(ArchiveError::Unsupported(
                    "This QCOW2 image uses an unsupported header extension.".into(),
                ));
            }
        }
        let n = 8 + be32(rest, 4).div_ceil(8) * 8;
        if n > rest.len() as u64 {
            return Err(bad("short QCOW2 header extension"));
        }
        rest = &rest[n as usize..];
    }
    Err(bad("missing QCOW2 extension terminator"))
}

enum Allocation {
    Legacy(Ranges),
    Counted {
        unit: u64,
        pages: BTreeMap<u64, Vec<u8>>,
        remaining: u64,
    },
}

impl Allocation {
    fn claim(&mut self, ix: &mut Index<'_>, area: Span) -> Result<(), ArchiveError> {
        match self {
            Self::Legacy(ranges) => {
                ix.retain(128)?;
                ranges.add(area)
            }
            Self::Counted {
                unit,
                pages,
                remaining,
            } => {
                let width = *unit / 2;
                for i in area.at / *unit..area.end().div_ceil(*unit) {
                    if i % 4096 == 0 {
                        ix.check()?
                    }
                    let byte = pages
                        .get_mut(&(i / width))
                        .map(|p| &mut p[(i % width) as usize]);
                    match byte {
                        Some(value) if *value == 1 => {
                            *value = 2;
                            *remaining -= 1
                        }
                        Some(2) => return Err(bad("overlapping QCOW2 allocations")),
                        _ => return Err(bad("missing QCOW2 reference count")),
                    }
                }
                Ok(())
            }
        }
    }
}

/// Retain only the reference pages present in the file. A missing page
/// means every cluster it covers is free. Check the pages themselves too.
fn references(
    ix: &mut Index<'_>,
    image: Span,
    h: &[u8],
    unit: u64,
) -> Result<Allocation, ArchiveError> {
    let offset = be64(h, 48);
    let clusters = be32(h, 56);
    if !offset.is_multiple_of(unit) || clusters == 0 {
        return Err(bad("invalid QCOW2 reference table"));
    }
    let table = image.table(offset, clusters, unit)?;
    let mut pages = BTreeMap::new();
    let mut remaining = 0;
    let mut blocks = Vec::new();
    ix.with_scratch(4096 + unit, |ix| {
        for pos in (0..table.len).step_by(4096) {
            let slice = ix.read(table.part(pos, 4096.min(table.len - pos))?)?;
            for (i, word) in slice.as_chunks::<8>().0.iter().enumerate() {
                let physical = be64(word, 0);
                if physical == 0 {
                    continue;
                }
                if !physical.is_multiple_of(unit) {
                    return Err(bad("misaligned QCOW2 reference block"));
                }
                let block = image.part(physical, unit)?;
                ix.retain(256 + unit / 2)?;
                let counts = ix.read(block)?;
                let mut values = Vec::with_capacity((unit / 2) as usize);
                for (i, p) in counts.as_chunks::<2>().0.iter().enumerate() {
                    if i % 4096 == 0 {
                        ix.check()?
                    }
                    let count = be16(p, 0);
                    if count > 1 {
                        return Err(bad(
                            "inconsistent QCOW2 reference count for a standalone disk",
                        ));
                    }
                    remaining += count;
                    values.push(count as u8);
                }
                pages.insert(pos / 8 + i as u64, values);
                blocks.push(block);
            }
        }
        Ok(())
    })?;
    let mut allocation = Allocation::Counted {
        unit,
        pages,
        remaining,
    };
    allocation.claim(ix, table)?;
    for area in blocks {
        allocation.claim(ix, area)?
    }
    Ok(allocation)
}
