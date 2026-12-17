//! Single-extent VMware monolithicSparse. The descriptor names the
//! embedded extent. It never grants access to a file by that name.
use super::super::index::{Ranges, le64};
use super::{ArchiveError, Index, Mapping, Span, bad, le32};

const SECTOR: u64 = 512;
const SLOTS: u64 = 512;
fn external() -> ArchiveError {
    ArchiveError::Unsupported(
        "ArcForge reads one embedded VMDK extent. Split and external extents are not supported."
            .into(),
    )
}
fn descriptor(data: &[u8], sectors: u64) -> Result<(), ArchiveError> {
    let end = data.iter().position(|b| *b == 0).unwrap_or(data.len());
    if data[end..].iter().any(|b| *b != 0) {
        return Err(bad("data after VMDK descriptor"));
    }
    let text =
        std::str::from_utf8(&data[..end]).map_err(|_| bad("invalid VMDK descriptor text"))?;
    let mut keys = 0u8;
    for line in text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        let key = if let Some((key, value)) = line.split_once('=').filter(|(k, _)| !k.contains('"'))
        {
            let value = value.trim();
            match key.trim() {
                "version" if value == "1" => 1,
                "CID"
                    if (1..=8).contains(&value.len())
                        && value.bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    2
                }
                "parentCID" if value.eq_ignore_ascii_case("ffffffff") => 4,
                "parentCID"
                    if !(1..=8).contains(&value.len())
                        || !value.bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    return Err(bad("invalid VMDK parent identifier"));
                }
                "parentCID" | "parentFileNameHint" => {
                    return Err(ArchiveError::Unsupported(
                        "This VMDK needs a parent disk.".into(),
                    ));
                }
                "createType" if value == "\"monolithicSparse\"" => 8,
                "createType" => return Err(external()),
                "encoding" if value.eq_ignore_ascii_case("\"UTF-8\"") => continue,
                name if name.starts_with("ddb.") => continue,
                _ => return Err(bad("unrecognized VMDK descriptor field")),
            }
        } else {
            let (prefix, tail) = line.split_once('"').ok_or_else(external)?;
            let name = tail.strip_suffix('"').ok_or_else(external)?;
            if name.is_empty()
                || matches!(name, "." | "..")
                || name.contains(['/', '\\', ':', '"'])
                || keys & 16 != 0
            {
                return Err(external());
            }
            let mut fields = prefix.split_whitespace();
            if fields.next() != Some("RW") {
                return Err(external());
            }
            if fields.next().and_then(|v| v.parse::<u64>().ok()) != Some(sectors) {
                return Err(bad("VMDK extent length disagrees with the header"));
            }
            if fields.next() != Some("SPARSE") || fields.next().is_some() {
                return Err(external());
            }
            16
        };
        if keys & key != 0 {
            return Err(bad("duplicate VMDK descriptor field"));
        }
        keys |= key;
    }
    if keys != 31 {
        return Err(bad("incomplete VMDK descriptor"));
    }
    Ok(())
}

fn offset(sector: u64) -> Result<u64, ArchiveError> {
    sector
        .checked_mul(SECTOR)
        .ok_or_else(|| bad("VMDK sector offset overflow"))
}
pub(super) fn read(ix: &mut Index<'_>, image: Span, h: &[u8]) -> Result<(), ArchiveError> {
    if le32(h, 4) != 1 || le32(h, 8) != 3 || h[77..].iter().any(|b| *b != 0) {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads VMDK version 1 with two grain directories and uncompressed data."
                .into(),
        ));
    }
    if h[72] != 0 {
        return Err(ArchiveError::Unsupported(
            "This VMDK has an unclean shutdown flag.".into(),
        ));
    }
    if &h[73..77] != b"\n \r\n" {
        return Err(bad("VMDK line ending check failed"));
    }
    let sectors = le64(h, 12);
    let grain = le64(h, 20);
    let start = le64(h, 64);
    if sectors == 0
        || !grain.is_power_of_two()
        || grain < 8
        || le32(h, 44) != SLOTS
        || !start.is_multiple_of(grain)
    {
        return Err(bad("invalid VMDK grain geometry"));
    }
    let size = offset(sectors)?;
    let unit = offset(grain)?;
    let header = image.part(0, offset(start)?)?;
    let mut used = Ranges::default();
    used.add(header.part(0, SECTOR)?)?;
    let descriptor_sector = le64(h, 28);
    let count = le64(h, 36);
    if count == 0 || descriptor_sector == 0 {
        return Err(external());
    }
    let area = header
        .table(
            offset(descriptor_sector).map_err(|_| bad("VMDK descriptor offset overflow"))?,
            count,
            SECTOR,
        )
        .map_err(|_| bad("invalid VMDK descriptor region"))?;
    used.add(area)?;
    if area.len > 1 << 20 {
        return Err(ArchiveError::Unsupported(
            "The VMDK descriptor exceeds 1 MiB.".into(),
        ));
    }
    descriptor(&ix.read(area)?, sectors)?;
    let tables = size.div_ceil(unit).div_ceil(SLOTS);
    let directory = |sector| header.table(offset(sector)?, (tables * 4).div_ceil(SECTOR), SECTOR);
    let first = directory(le64(h, 48))?;
    let second = directory(le64(h, 56))?;
    used.add(first)?;
    used.add(second)?;
    let mut map = Mapping::new();
    let mut storage = Ranges::default();
    ix.with_scratch(4096 * 2 + 2 * SLOTS * 4, |ix| {
        for at in (0..tables).step_by(1024) {
            let n = (tables - at).min(1024) * 4;
            let a = ix.read(first.part(at * 4, n)?)?;
            let b = ix.read(second.part(at * 4, n)?)?;
            for (p, q) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
                let mut read_table = |pointer: &[u8]| {
                    let sector = le32(pointer, 0);
                    if sector == 0 {
                        return Err(bad("missing VMDK grain table"));
                    }
                    let span = header.table(offset(sector)?, SLOTS, 4)?;
                    ix.retain(128)?;
                    used.add(span)?;
                    ix.read(span)
                };
                let block = read_table(p)?;
                if block != read_table(q)? {
                    return Err(bad("conflicting VMDK grain table copies"));
                }
                for slot in block.as_chunks::<4>().0 {
                    let sector = le32(slot, 0);
                    if map.len == size && sector != 0 {
                        return Err(bad("VMDK grain past the disk"));
                    }
                    let length = (size - map.len).min(unit);
                    if sector == 0 {
                        map.hole(ix, length)?;
                        continue;
                    }
                    if sector < start || !sector.is_multiple_of(grain) {
                        return Err(bad("invalid VMDK grain offset"));
                    }
                    let area = image.part(offset(sector)?, unit)?;
                    ix.retain(128)?;
                    storage.add(area)?;
                    map.data(ix, area.part(0, length)?)?;
                }
            }
        }
        Ok(())
    })?;
    map.publish(ix, size, "VMDK monolithicSparse version 1")
}
