//! Big-endian VHD 1.0. Validate both copies of the footer before
//! trusting a dynamic block allocation table.
use super::super::index::Ranges;
use super::{ArchiveError, Guest, Index, Mapping, Span, bad, be32, be64};

fn valid(data: &[u8], field: usize) -> bool {
    let sum = data[..field]
        .iter()
        .chain(&data[field + 4..])
        .map(|b| u32::from(*b))
        .sum::<u32>();
    u64::from(!sum) == be32(data, field)
}

pub(super) fn read(ix: &mut Index<'_>, image: Span, first: &[u8]) -> Result<Guest, ArchiveError> {
    if image.len < 1024 || !image.len.is_multiple_of(512) {
        return Err(bad("short VHD footer"));
    }
    let body = image.part(0, image.len - 512)?;
    let f = ix.read(image.part(body.len, 512)?)?;
    if &f[..8] != b"conectix" || !valid(&f, 64) {
        return Err(bad("invalid VHD footer or checksum"));
    }
    if be32(&f, 12) != 0x10000 || be32(&f, 8) != 2 || f[84..].iter().any(|b| *b != 0) {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads VHD 1.0 without a saved state or extensions.".into(),
        ));
    }
    let size = be64(&f, 48);
    if !size.is_multiple_of(512) || size == 0 {
        return Err(bad("invalid VHD logical size"));
    }
    let next = be64(&f, 16);
    match be32(&f, 60) {
        2 => {
            if body.len != size || next != u64::MAX {
                return Err(bad("fixed VHD length or footer mismatch"));
            }
            let mut map = Mapping::new();
            map.data(ix, body)?;
            Ok(Guest {
                map,
                size,
                variant: "VHD 1.0 fixed",
            })
        }
        3 => {
            if first != f {
                return Err(bad("conflicting VHD footer copies"));
            }
            dynamic(ix, body, next, size)
        }
        4 => Err(ArchiveError::Unsupported(
            "A differencing VHD needs its parent disk. ArcForge reads standalone images.".into(),
        )),
        _ => Err(ArchiveError::Unsupported(
            "Unsupported VHD disk type.".into(),
        )),
    }
}

fn dynamic(ix: &mut Index<'_>, body: Span, offset: u64, size: u64) -> Result<Guest, ArchiveError> {
    if offset < 512 || !offset.is_multiple_of(512) {
        return Err(bad("invalid VHD header offset"));
    }
    let header = body.part(offset, 1024)?;
    let h = ix.read(header)?;
    if &h[..8] != b"cxsparse"
        || !valid(&h, 36)
        || be64(&h, 8) != u64::MAX
        || be32(&h, 24) != 0x10000
    {
        return Err(bad("invalid VHD dynamic header"));
    }
    if h[40..].iter().any(|b| *b != 0) {
        return Err(ArchiveError::Unsupported(
            "VHD parent locators and header extensions are unsupported.".into(),
        ));
    }
    let table = be64(&h, 16);
    let count = be32(&h, 28);
    let unit = be32(&h, 32);
    if !unit.is_power_of_two()
        || unit < 512
        || size.div_ceil(unit) != count
        || !table.is_multiple_of(512)
    {
        return Err(bad("invalid VHD allocation table"));
    }
    let mut ranges = Ranges::default();
    ranges.add(body.part(0, 512)?)?;
    ranges.add(header)?;
    let directory = body.table(table, count, 4)?;
    ranges.add(body.table(table, directory.len.div_ceil(512), 512)?)?;
    let bitmap = (unit / 512).div_ceil(4096) * 512;
    let mut map = Mapping::new();
    ix.with_scratch(4096 + bitmap, |ix| {
        for pos in (0..directory.len).step_by(4096) {
            let data = ix.read(directory.part(pos, 4096.min(directory.len - pos))?)?;
            for slot in data.as_chunks::<4>().0 {
                let sector = be32(slot, 0);
                let bytes = unit.min(size - map.len);
                if sector == 0xffff_ffff {
                    map.hole(ix, bytes)?;
                    continue;
                }
                let storage = body.part(sector * 512, bitmap + unit)?;
                ix.retain(128)?;
                ranges.add(storage)?;
                let bits = ix.read(storage.part(0, bitmap)?)?;
                sectors(ix, &mut map, storage.part(bitmap, bytes)?, &bits)?;
            }
        }
        Ok(())
    })?;
    Ok(Guest {
        map,
        size,
        variant: "VHD 1.0 dynamic",
    })
}

/// Sector bits run from the high bit down. Keep a long empty or full
/// run as a single interval, including across adjacent bitmap bytes.
fn sectors(
    ix: &mut Index<'_>,
    map: &mut Mapping,
    storage: Span,
    bits: &[u8],
) -> Result<(), ArchiveError> {
    let count = storage.len / 512;
    let present = |i: u64| bits[(i / 8) as usize] & (0x80 >> (i % 8)) != 0;
    let mut at = 0;
    while at < count {
        let start = at;
        let stored = present(start);
        while at < count && present(at) == stored {
            if at.is_multiple_of(4096) {
                ix.check()?
            }
            let full = if stored { 255 } else { 0 };
            at += if at.is_multiple_of(8) && count - at >= 8 && bits[(at / 8) as usize] == full {
                8
            } else {
                1
            };
        }
        let len = (at - start) * 512;
        if stored {
            map.data(ix, storage.part(start * 512, len)?)?
        } else {
            map.hole(ix, len)?
        }
    }
    Ok(())
}
