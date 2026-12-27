//! exFAT 1.0, single FAT. Check the directory sets before their names
//! or streams can become entries. Check the allocation bitmap even when
//! the stream does not use a FAT chain.
mod directory;
mod system;

use super::super::index::{Index, Span, bad, le16, le32, le64};
use super::ArchiveError;
use super::fat::links::{Layout, Links};
use directory::Directory;
use std::collections::VecDeque;
use system::Tables;

pub(super) fn read(ix: &mut Index<'_>, image: Span, b: &[u8]) -> Result<(), ArchiveError> {
    if !(9..=12).contains(&b[108]) || b[109] > 25 - b[108] {
        return Err(bad("invalid exFAT cluster or sector size"));
    }
    let sector = 1u64 << b[108];
    let unit = sector << b[109];
    ix.with_scratch(12 * sector, |ix| check_boot(ix, image, sector))?;
    if b[..3] != [0xeb, 0x76, 0x90]
        || b[11..64] != [0; 53]
        || b[510..512] != [0x55, 0xaa]
        || b[113..120] != [0; 7]
        || (b[112] > 100 && b[112] != 255)
    {
        return Err(bad("invalid exFAT boot fields"));
    }
    if le16(b, 104) != 0x100 || b[110] != 1 {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads exFAT 1.0 with one allocation table.".into(),
        ));
    }
    let flags = le16(b, 106);
    if flags & 1 != 0 {
        return Err(bad("exFAT volume with a table that does not exist"));
    }
    let volume = image.table(0, le64(b, 72), sector)?;
    let table = volume.table(le32(b, 80) * sector, le32(b, 84), sector)?;
    let count = le32(b, 92);
    let heap = volume.table(le32(b, 88) * sector, count, unit)?;
    if table.at < 24 * sector
        || heap.at < table.end()
        || volume.len < 1 << 20
        || volume.len - heap.end() >= unit
    {
        return Err(bad("invalid exFAT volume layout"));
    }
    let mut links = Links::new(ix, Layout::ExFat, heap, table, None, unit, image.end())?;
    if links.reserved(ix)? != (0xffff_fff8, 0xffff_ffff) {
        return Err(bad("invalid reserved exFAT table entries"));
    }
    let root = links.chain(ix, le32(b, 96), None)?;
    let mut pending = VecDeque::new();
    let mut tables = ix.with_scratch(length(&root), |ix| {
        let dir = Directory::load(ix, String::new(), root)?;
        let mut tables = Tables::load(ix, &dir, heap, unit, links)?;
        dir.publish(ix, &mut tables, &mut pending)?;
        Ok(tables)
    })?;
    ix.fact("File system", "exFAT 1.0");
    ix.fact("Sector size", sector.to_string());
    ix.fact("Cluster size", unit.to_string());
    super::fat::state(ix, flags & 2 != 0, flags & 4 != 0);
    while let Some((path, spans)) = pending.pop_front() {
        ix.with_scratch(length(&spans), |ix| {
            Directory::load(ix, path, spans)?.publish(ix, &mut tables, &mut pending)
        })?;
    }
    Ok(())
}

fn check_boot(ix: &mut Index<'_>, image: Span, sector: u64) -> Result<(), ArchiveError> {
    let len = 12 * sector;
    let main = ix.read(image.part(0, len)?)?;
    let backup = ix.read(image.part(len, len)?)?;
    for data in [&main, &backup] {
        let (region, checks) = data.split_at(11 * sector as usize);
        let mut sum = 0u32;
        for (i, &byte) in region.iter().enumerate() {
            // These counters and status bits can change independently of the copy.
            if !matches!(i, 106 | 107 | 112) {
                sum = sum.rotate_right(1).wrapping_add(u32::from(byte));
            }
        }
        if checks
            .as_chunks::<4>()
            .0
            .iter()
            .any(|s| *s != sum.to_le_bytes())
        {
            return Err(bad("exFAT boot checksum mismatch"));
        }
        if region
            .chunks_exact(sector as usize)
            .skip(1)
            .take(8)
            .any(|block| block[block.len() - 4..] != [0, 0, 0x55, 0xaa])
        {
            return Err(bad("missing exFAT extended boot signature"));
        }
    }
    if main
        .iter()
        .zip(&backup)
        .enumerate()
        .any(|(i, (a, b))| !matches!(i, 106 | 107 | 112) && a != b)
    {
        return Err(bad("exFAT boot regions disagree"));
    }
    Ok(())
}

fn length(areas: &[Span]) -> u64 {
    // All runs are disjoint and inside one heap.
    areas.iter().map(|a| a.len).sum()
}

/// Materialize only metadata. The caller budgets either a retained
/// allocation bitmap or a temporary table or directory.
fn metadata(ix: &mut Index<'_>, areas: &[Span]) -> Result<Vec<u8>, ArchiveError> {
    let len = length(areas);
    let limit = || ArchiveError::LimitExceeded("exFAT metadata bytes".into());
    if len > ix.remaining_metadata() {
        return Err(limit());
    }
    let mut data = Vec::new();
    data.try_reserve_exact(usize::try_from(len).map_err(|_| limit())?)
        .map_err(|_| limit())?;
    for &span in areas {
        let mut pos = 0;
        while pos < span.len {
            let n = (span.len - pos).min(32768);
            data.extend_from_slice(&ix.read(span.part(pos, n)?)?);
            pos += n;
        }
    }
    Ok(data)
}
