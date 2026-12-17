//! GPT 1.0, 128-byte entries. Both headers and both complete entry
//! arrays must agree. Neither a damaged copy nor a hybrid is authoritative.
use super::super::index::{Ranges, guid};
use super::{ArchiveError, FormatDetail, Index, Partition, Span, bad, blocks, le32};
use std::collections::BTreeSet;

fn field(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight-byte field"))
}

#[derive(PartialEq)]
struct Geometry {
    first: u64,
    last: u64,
    guid: [u8; 16],
    count: u64,
    checksum: u32,
}

fn header(
    ix: &mut Index<'_>,
    image: Span,
    sector: u64,
    primary: bool,
) -> Result<(Geometry, Span), ArchiveError> {
    let end = image.len / sector - 1;
    let (here, other) = if primary { (1, end) } else { (end, 1) };
    let mut bytes = ix.read(blocks(image, here, 1, sector)?)?;
    if &bytes[..8] != b"EFI PART" {
        return Err(bad("missing GPT header"));
    }
    if le32(&bytes, 8) != 0x10000 || le32(&bytes, 12) != 92 {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads GPT 1.0 headers of 92 bytes.".into(),
        ));
    }
    let crc = le32(&bytes, 16);
    bytes[16..20].fill(0);
    if u64::from(crc32fast::hash(&bytes[..92])) != crc {
        return Err(bad("GPT header checksum mismatch"));
    }
    if le32(&bytes, 20) != 0 || field(&bytes, 24) != here || field(&bytes, 32) != other {
        return Err(bad("incorrect GPT header positions or reserved fields"));
    }
    let geometry = Geometry {
        first: field(&bytes, 40),
        last: field(&bytes, 48),
        guid: bytes[56..72].try_into().expect("GUID"),
        count: le32(&bytes, 80),
        checksum: le32(&bytes, 88) as u32,
    };
    if le32(&bytes, 84) != 128 {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads 128-byte GPT entries.".into(),
        ));
    }
    let sectors = (geometry.count * 128).div_ceil(sector);
    if geometry.count < 128
        || geometry.guid == [0; 16]
        || geometry.first > geometry.last
        || geometry.first < 2 + sectors
        || geometry.last >= end.saturating_sub(sectors)
    {
        return Err(bad("invalid GPT usable range or partition table length"));
    }
    let start = field(&bytes, 72);
    if (primary && !(2..=geometry.first - sectors).contains(&start))
        || (!primary && !(geometry.last + 1..=end - sectors).contains(&start))
    {
        return Err(bad("GPT table is outside its reserved area"));
    }
    let region = image.table(start * sector, geometry.count, 128)?;
    Ok((geometry, region))
}

fn name(b: &[u8]) -> Result<(String, &[u8]), ArchiveError> {
    let text: Vec<_> = b
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .take_while(|v| *v != 0)
        .collect();
    let label =
        String::from_utf16(&text).map_err(|_| bad("invalid UTF-16 in GPT partition label"))?;
    Ok((label, &b[..2 * text.len()]))
}

const SECTORS: [u64; 2] = [512, 4096];

/// Some tools overwrite only the protective record. Do not silently
/// promote its replacement to the sole geometry while either header
/// remains. The signature alone could be ordinary partition data.
pub(super) fn check_legacy(ix: &mut Index<'_>, image: Span) -> Result<(), ArchiveError> {
    for sector in SECTORS {
        if ix.logical_sector().is_some_and(|s| s != sector) {
            continue;
        }
        let count = image.len / sector;
        if count <= 2 {
            continue;
        }
        for block in [1, count - 1] {
            let prefix = ix.read(image.part(block * sector, 32)?)?;
            if prefix.starts_with(b"EFI PART")
                && (le32(&prefix, 8) == 0x10000 || field(&prefix, 24) == block)
            {
                return Err(bad("conflicting MBR and GPT headers"));
            }
        }
    }
    Ok(())
}

fn protective(ix: &mut Index<'_>, image: Span, head: &[u8]) -> Result<u64, ArchiveError> {
    let mut occupied = head[446..510]
        .as_chunks::<16>()
        .0
        .iter()
        .filter(|s| **s != [0; 16]);
    let first = occupied.next().ok_or_else(|| bad("no protective MBR"))?;
    if occupied.next().is_some() {
        return Err(bad("hybrid MBR and GPT would give different partitions"));
    }
    if first[0] != 0 || first[4] != 0xee || le32(first, 8) != 1 {
        return Err(bad("invalid protective MBR"));
    }
    let mut found = None;
    for sector in SECTORS {
        if ix.logical_sector().is_none_or(|s| s == sector)
            && image.len.is_multiple_of(sector)
            && image.len / sector > 2
            && le32(first, 12) == (image.len / sector - 1).min(u64::from(u32::MAX))
            && ix.read(image.part(sector, 8)?)? == b"EFI PART"
            && found.replace(sector).is_some()
        {
            return Err(bad("ambiguous GPT sector size"));
        }
    }
    found.ok_or_else(|| bad("protective MBR length or GPT signature does not match the disk"))
}

pub(super) fn read(ix: &mut Index<'_>, image: Span, head: &[u8]) -> Result<(), ArchiveError> {
    let sector = protective(ix, image, head)?;
    let (g, a) = header(ix, image, sector, true)?;
    let (backup, b) = header(ix, image, sector, false)?;
    if g != backup {
        return Err(bad("primary and backup GPT headers disagree"));
    }
    ix.fact("Sector size", sector.to_string());
    ix.fact("Disk GUID", guid(&g.guid));
    // Walk the tables in bounded pairs. Even vacant slots count for
    // both CRCs. Do not retain an attacker-controlled array of empty rows.
    let mut same = true;
    let mut crc_a = crc32fast::Hasher::new();
    let mut crc_b = crc32fast::Hasher::new();
    let mut used = Ranges::default();
    let mut ids = BTreeSet::<[u8; 16]>::new();
    let mut position = 0;
    ix.retain(a.len.min(16384))?;
    while position < a.len {
        let size = (a.len - position).min(16384);
        let chunk = ix.read(a.part(position, size)?)?;
        let other = ix.read(b.part(position, size)?)?;
        crc_a.update(&chunk);
        crc_b.update(&other);
        same &= chunk == other;
        drop(other);
        for slot in chunk.as_chunks::<128>().0 {
            let number = position / 128 + 1;
            position += 128;
            if slot[..16] == [0; 16] {
                continue;
            }
            let key: [u8; 16] = slot[16..32].try_into().expect("GUID");
            let (start, end) = (field(slot, 32), field(slot, 40));
            if start < g.first || end > g.last || end < start {
                return Err(bad("GPT partition outside usable sectors"));
            }
            let span = blocks(image, start, end - start + 1, sector)?;
            ix.retain(128)?;
            if key == [0; 16] || !ids.insert(key) {
                return Err(bad("missing or duplicate partition GUID"));
            }
            used.add(span)?;
            let (label, original) = name(&slot[56..])?;
            Partition {
                number,
                span,
                sector,
                label: &label,
                original,
                kind: guid(slot),
            }
            .publish(
                ix,
                vec![
                    FormatDetail::new("Partition GUID", guid(&key)),
                    FormatDetail::new("Partition flags", format!("0x{:016X}", field(slot, 48))),
                ],
            )?;
        }
    }
    if crc_a.finalize() != g.checksum || crc_b.finalize() != g.checksum {
        return Err(bad("GPT partition table checksum mismatch"));
    }
    if !same {
        return Err(bad("GPT partition tables disagree"));
    }
    Ok(())
}
