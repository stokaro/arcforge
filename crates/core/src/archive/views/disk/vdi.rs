//! VirtualBox VDI 1.1. Only a base image can own unallocated blocks
//! without consulting another disk.
use super::super::index::le64;
use super::{ArchiveError, Guest, Index, Mapping, Span, bad, le32};

pub(super) fn read(ix: &mut Index<'_>, image: Span, h: &[u8]) -> Result<Guest, ArchiveError> {
    if le32(h, 68) != 0x0001_0001 || !matches!(le32(h, 72), 384 | 400) {
        return Err(ArchiveError::Unsupported(
            "ArcForge reads VDI version 1.1.".into(),
        ));
    }
    let kind = le32(h, 76);
    if matches!(kind, 3 | 4) || h[424..456].iter().any(|b| *b != 0) {
        return Err(ArchiveError::Unsupported(
            "A linked VDI needs its parent disk. ArcForge reads standalone images.".into(),
        ));
    }
    if !matches!(kind, 1 | 2) || le32(h, 80) != 0 || le32(h, 360) != 512 || le32(h, 380) != 0 {
        return Err(ArchiveError::Unsupported(
            "Unsupported VDI flags, sectors or per-block metadata.".into(),
        ));
    }
    let start = le32(h, 340);
    let offset = le32(h, 344);
    let size = le64(h, 368);
    let unit = le32(h, 376);
    let count = le32(h, 384);
    let allocated = le32(h, 388);
    if !unit.is_power_of_two()
        || unit < 512
        || size == 0
        || !size.is_multiple_of(512)
        || size.div_ceil(unit) != count
        || allocated > count
        || kind == 2 && allocated != count
    {
        return Err(bad("invalid VDI block geometry"));
    }
    let table = image.table(start, count, 4)?;
    if start < 512
        || !start.is_multiple_of(512)
        || offset < start + table.len
        || !offset.is_multiple_of(512)
    {
        return Err(bad("invalid VDI block table"));
    }
    let storage = image.table(offset, allocated, unit)?;
    let memory = allocated.div_ceil(8);
    let mut map = Mapping::new();
    ix.with_scratch(memory + 4096, |ix| {
        let mut claimed = vec![0; memory as usize];
        let mut used = 0;
        for pos in (0..table.len).step_by(4096) {
            let data = ix.read(table.part(pos, 4096.min(table.len - pos))?)?;
            for chunk in data.as_chunks::<4>().0 {
                let block = le32(chunk, 0);
                let length = unit.min(size - map.len);
                if block == 0xffff_ffff || block == 0xffff_fffe {
                    if kind == 2 {
                        return Err(bad("missing block in a fixed VDI"));
                    }
                    map.hole(ix, length)?;
                } else {
                    if block >= allocated {
                        return Err(bad("invalid VDI block number"));
                    }
                    let byte = &mut claimed[(block / 8) as usize];
                    let bit = 1 << (block % 8);
                    if *byte & bit != 0 {
                        return Err(bad("overlapping VDI blocks"));
                    }
                    *byte |= bit;
                    used += 1;
                    map.data(ix, storage.part(block * unit, length)?)?;
                }
            }
        }
        if used != allocated {
            return Err(bad("inconsistent VDI block count"));
        }
        Ok(())
    })?;
    Ok(Guest {
        map,
        size,
        variant: if kind == 2 {
            "VDI 1.1 fixed"
        } else {
            "VDI 1.1 dynamic"
        },
    })
}
