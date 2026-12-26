//! Clean, standalone VHDX version 1. Only the current header tells
//! whether log replay is needed. Never reconstruct it from an older one.
use super::super::index::{Ranges, guid, le16, le64};
use super::{ArchiveError, Guest, Index, Mapping, Span, bad, le32};

const MIB: u64 = 1 << 20;
const PAGE: u64 = 64 << 10;
const BAT: &str = "2DC27766-F623-4200-9D64-115E9BFD4A08";
const METADATA: &str = "8B7CA206-4790-4B9A-B8FE-575F050F886E";

fn valid(b: &[u8], magic: &[u8]) -> bool {
    let mut state = super::crc32c(u32::MAX, &b[..4]);
    state = super::crc32c(state, &[0; 4]);
    b.starts_with(magic) && le32(b, 4) == u64::from(!super::crc32c(state, &b[8..]))
}

fn log(ix: &mut Index<'_>, image: Span) -> Result<Span, ArchiveError> {
    let a = ix.read(image.part(PAGE, 4096)?)?;
    let b = ix.read(image.part(2 * PAGE, 4096)?)?;
    let h = match (valid(&a, b"head"), valid(&b, b"head")) {
        (true, false) => a,
        (false, true) => b,
        (true, true) if le64(&a, 8) > le64(&b, 8) => a,
        (true, true) if le64(&a, 8) < le64(&b, 8) => b,
        _ => return Err(bad("no current VHDX header")),
    };
    if le16(&h, 66) != 1 {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads VHDX version 1.".into(),
        ));
    }
    if h[48..64].iter().any(|b| *b != 0) {
        return Err(ArchiveError::Unsupported(
            "This VHDX needs log replay. Open a clean copy of the disk.".into(),
        ));
    }
    region(image, le64(&h, 72), le32(&h, 68))
}

fn region(image: Span, start: u64, len: u64) -> Result<Span, ArchiveError> {
    if !start.is_multiple_of(MIB) || !len.is_multiple_of(MIB) || len == 0 {
        return Err(bad("invalid VHDX region alignment or length"));
    }
    image.part(start, len)
}

fn regions(
    ix: &mut Index<'_>,
    image: Span,
    used: &mut Ranges,
) -> Result<(Span, Span), ArchiveError> {
    let a = ix.read(image.part(3 * PAGE, PAGE)?)?;
    let b = ix.read(image.part(4 * PAGE, PAGE)?)?;
    let page = match (valid(&a, b"regi"), valid(&b, b"regi")) {
        (true, true) if a != b => return Err(bad("conflicting VHDX region tables")),
        (true, _) => a,
        (false, true) => b,
        _ => return Err(bad("invalid VHDX region tables")),
    };
    let count = le32(&page, 8);
    if count > 2047 {
        return Err(bad("invalid VHDX region count"));
    }
    let mut bat = None;
    let mut meta = None;
    let mut ids = std::collections::BTreeSet::new();
    for row in page[16..].as_chunks::<32>().0.iter().take(count as usize) {
        ix.retain(256)?;
        if !ids.insert(&row[..16]) {
            return Err(bad("duplicate VHDX region"));
        }
        let span = region(image, le64(row, 16), le32(row, 24))?;
        used.add(span)?;
        match guid(row).as_str() {
            BAT => bat = Some(span),
            METADATA => meta = Some(span),
            _ if le32(row, 28) & 1 != 0 => {
                return Err(ArchiveError::Unsupported(
                    "This VHDX needs an unknown region type.".into(),
                ));
            }
            _ => {}
        }
    }
    Ok((
        bat.ok_or_else(|| bad("missing VHDX block table"))?,
        meta.ok_or_else(|| bad("missing VHDX metadata region"))?,
    ))
}

struct Geometry {
    size: u64,
    block: u64,
    logical: u64,
    fixed: bool,
}

fn geometry(ix: &mut Index<'_>, meta: Span) -> Result<Geometry, ArchiveError> {
    let header = meta.part(0, PAGE)?;
    let table = ix.read(header)?;
    let count = le16(&table, 10);
    if !table.starts_with(b"metadata") || count > 2047 {
        return Err(bad("invalid VHDX metadata table"));
    }
    let mut items = Ranges::default();
    items.add(header)?;
    let mut ids = std::collections::BTreeSet::new();
    let mut size = 0;
    let mut block = 0;
    let mut logical = 0;
    let mut physical = 0;
    let mut fixed = false;
    let mut disk_id = false;
    for row in table[32..].as_chunks::<32>().0.iter().take(count as usize) {
        ix.retain(256)?;
        if !ids.insert(&row[..16]) {
            return Err(bad("duplicate VHDX metadata item"));
        }
        let area = meta.part(le32(row, 16), le32(row, 20))?;
        let flags = le32(row, 24) & 7;
        items.add(area)?;
        let check = |bytes, expected| {
            if area.len == bytes && flags == expected {
                Ok(())
            } else {
                Err(bad("invalid VHDX metadata item size or flags"))
            }
        };
        match guid(row).as_str() {
            "CAA16737-FA36-4D43-B3B6-33F0AA44E76B" => {
                check(8, 4)?;
                let file = ix.read(area)?;
                block = le32(&file, 0);
                if le32(&file, 4) & 2 != 0 {
                    return Err(parent());
                }
                fixed = le32(&file, 4) & 1 != 0;
            }
            "2FA54224-CD1B-4876-B211-5DBED83BF4B8" => {
                check(8, 6)?;
                size = le64(&ix.read(area)?, 0)
            }
            "BECA12AB-B2E6-4523-93EF-C309E000C746" => {
                check(16, 6)?;
                disk_id = true
            }
            "8141BF1D-A96F-4709-BA47-F233A8FAAB5F" => {
                check(4, 6)?;
                logical = le32(&ix.read(area)?, 0)
            }
            "CDA348C7-445D-4471-9CC9-E9885251C556" => {
                check(4, 6)?;
                physical = le32(&ix.read(area)?, 0)
            }
            "A8D35F2D-B30B-454D-ABF7-D3D84834AB0C" => return Err(parent()),
            _ if flags & 4 != 0 => {
                return Err(ArchiveError::Unsupported(
                    "This VHDX has unrecognized required metadata.".into(),
                ));
            }
            _ => {}
        }
    }
    if !matches!(logical, 512 | 4096) || !matches!(physical, 512 | 4096) {
        return Err(bad("invalid VHDX sector size"));
    }
    if !disk_id
        || !block.is_power_of_two()
        || !(MIB..=256 * MIB).contains(&block)
        || size == 0
        || size > 64 << 40
        || !size.is_multiple_of(logical)
    {
        return Err(bad("invalid VHDX disk geometry"));
    }
    Ok(Geometry {
        size,
        block,
        logical,
        fixed,
    })
}

fn parent() -> ArchiveError {
    ArchiveError::Unsupported(
        "This VHDX needs a parent disk. ArcForge reads standalone images.".into(),
    )
}

pub(super) fn read(ix: &mut Index<'_>, image: Span) -> Result<Guest, ArchiveError> {
    let mut used = Ranges::default();
    used.add(image.part(0, MIB)?)?;
    used.add(ix.with_scratch(4096, |ix| log(ix, image))?)?;
    let (bat, meta) = ix.with_scratch(PAGE, |ix| regions(ix, image, &mut used))?;
    let g = ix.with_scratch(PAGE, |ix| geometry(ix, meta))?;
    // The bitmap after every complete chunk except the last occupies
    // a slot in the BAT, even though a base disk has no allocated bitmap.
    let payloads = g.size.div_ceil(g.block);
    let ratio = (1 << 23) * g.logical / g.block;
    let slots = payloads + (payloads - 1) / ratio;
    let entries = bat.table(0, slots, 8)?;
    let mut map = Mapping::with_sector(g.logical);
    for at in (0..entries.len).step_by(4096) {
        let page = ix.read(entries.part(at, (entries.len - at).min(4096))?)?;
        for (i, p) in page.as_chunks::<8>().0.iter().enumerate() {
            let item = le64(p, 0);
            if (at / 8 + i as u64) % (ratio + 1) == ratio {
                if item != 0 {
                    return Err(bad("unexpected VHDX sector bitmap block"));
                }
                continue;
            }
            let len = g.block.min(g.size - map.len);
            let start = item & !(MIB - 1);
            let state = item & 7;
            if item & (MIB - 8) != 0 || !matches!(state, 0..=3 | 6) || state == 6 && start == 0 {
                return Err(bad("invalid VHDX payload block"));
            }
            if start != 0 {
                ix.retain(128)?;
                used.add(image.part(start, g.block)?)?;
            }
            if state == 6 {
                map.data(ix, image.part(start, len)?)?
            } else {
                map.hole(ix, len)?
            }
        }
    }
    ix.fact("Logical sector bytes", g.logical.to_string());
    Ok(Guest {
        map,
        size: g.size,
        variant: if g.fixed {
            "VHDX version 1 fixed"
        } else {
            "VHDX version 1 dynamic"
        },
    })
}
