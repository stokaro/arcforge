//! Where the program of a Windows executable ends and its payload starts.

use crate::bytes::{Cursor, at, u16_at, u32_at};
use crate::{Result, damaged};

pub struct Section {
    pub name: [u8; 8],
    pub offset: u64,
    pub size: u64,
}

pub struct Image {
    pub sections: Vec<Section>,
    /// First byte after the last section or segment.
    pub overlay: u64,
    /// First byte of the certificate table, or the end of the file.
    pub end: u64,
}

pub fn image(data: &[u8]) -> Result<Image> {
    if !data.starts_with(b"MZ") {
        return damaged("not a Windows executable");
    }
    let header = u64::from(u32_at(data, 0x3c)?);
    match at(data, header, 4)? {
        b"PE\0\0" => portable(data, header),
        [b'N', b'E', ..] => new_executable(data, header),
        _ => damaged("neither a PE nor an NE executable"),
    }
}

fn portable(data: &[u8], pe: u64) -> Result<Image> {
    let count = u16_at(data, pe + 6)?;
    let optional = u64::from(u16_at(data, pe + 20)?);
    let mut table = Cursor::new(data, pe + 24 + optional);
    let mut sections = Vec::new();
    for _ in 0..count {
        let mut row = Cursor::new(table.take(40)?, 0);
        let name = row.take(8)?.try_into().unwrap_or_default();
        row.take(8)?;
        let size = u64::from(row.u32()?);
        let offset = u64::from(row.u32()?);
        sections.push(Section { name, offset, size });
    }
    let overlay = sections
        .iter()
        .filter(|s| s.size > 0)
        .map(|s| s.offset + s.size)
        .max()
        .unwrap_or(table.pos);
    // The certificate table is the fifth data directory. Its address is a file
    // offset, and it is the last thing in a signed file.
    let directories = match u16_at(data, pe + 24)? {
        0x10b => 96,
        0x20b => 112,
        other => return damaged(format!("optional header {other:#x}")),
    };
    let mut end = data.len() as u64;
    if optional >= directories + 5 * 8 {
        let mut row = Cursor::new(data, pe + 24 + directories + 4 * 8);
        let (offset, size) = (u64::from(row.u32()?), u64::from(row.u32()?));
        if size > 0 && offset >= overlay && offset + size == end {
            end = offset;
        }
    }
    at(data, overlay, 0)?;
    Ok(Image {
        sections,
        overlay,
        end,
    })
}

/// A 16-bit executable: the segments and the resources, each in units of an
/// alignment the header gives.
fn new_executable(data: &[u8], ne: u64) -> Result<Image> {
    let segments = u16_at(data, ne + 0x1c)?;
    let shift = u32::from(u16_at(data, ne + 0x32)?).min(16);
    let mut overlay = 0;
    let mut table = Cursor::new(data, ne + u64::from(u16_at(data, ne + 0x22)?));
    for _ in 0..segments {
        let offset = u64::from(table.u16()?) << shift;
        let length = match table.u16()? {
            0 => 0x10000,
            n => u64::from(n),
        };
        let flags = table.u16()?;
        table.u16()?;
        if offset == 0 {
            continue;
        }
        let mut end = offset + length;
        if flags & 0x100 != 0 {
            end += 2 + 8 * u64::from(u16_at(data, end)?);
        }
        overlay = overlay.max(end);
    }
    let resources = ne + u64::from(u16_at(data, ne + 0x24)?);
    let names = ne + u64::from(u16_at(data, ne + 0x26)?);
    if resources < names {
        let mut table = Cursor::new(data, resources);
        let shift = u32::from(table.u16()?).min(16);
        while table.u16()? != 0 {
            let count = table.u16()?;
            table.take(4)?;
            for _ in 0..count {
                let offset = u64::from(table.u16()?) << shift;
                let length = u64::from(table.u16()?) << shift;
                table.take(8)?;
                overlay = overlay.max(offset + length);
            }
        }
    }
    at(data, overlay, 0)?;
    Ok(Image {
        sections: Vec::new(),
        overlay,
        end: data.len() as u64,
    })
}
