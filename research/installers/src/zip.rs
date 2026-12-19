//! As much of ZIP as the payloads here need: the central directory is the
//! authority, and every member's CRC-32 is checked.

use crate::bytes::{Cursor, at, latin1};
use crate::sink::Sink;
use crate::{Error, Result, damaged};

pub struct Entry {
    pub name: String,
    pub method: u16,
    pub date: u16,
    pub time: u16,
    pub crc: u32,
    pub packed: u64,
    pub size: u64,
    /// Start of the local header.
    pub header: u64,
    /// Start of the data.
    pub data: u64,
}

impl Entry {
    pub fn end(&self) -> u64 {
        self.data + self.packed
    }

    pub fn read(&self, file: &[u8], sink: &mut Sink) -> Result<Vec<u8>> {
        let packed = at(file, self.data, self.packed)?;
        let data = match self.method {
            0 => sink.decode(packed, Some(self.size))?,
            8 => sink.decode(flate2::read::DeflateDecoder::new(packed), Some(self.size))?,
            other => return Err(Error::Unsupported(format!("ZIP method {other}"))),
        };
        if crc32fast::hash(&data) != self.crc {
            return damaged(format!("CRC-32 of {:?}", self.name));
        }
        Ok(data)
    }
}

/// The entry whose local header is at `header`.
pub fn local(file: &[u8], header: u64) -> Result<Entry> {
    let mut row = Cursor::new(file, header);
    if row.take(4)? != b"PK\x03\x04" {
        return damaged(format!("no ZIP entry at {header:#x}"));
    }
    row.take(4)?;
    let (method, time, date) = (row.u16()?, row.u16()?, row.u16()?);
    let (crc, packed, size) = (row.u32()?, row.u32()?, row.u32()?);
    let (name, extra) = (row.u16()?, row.u16()?);
    let name = latin1(row.take(u64::from(name))?);
    row.take(u64::from(extra))?;
    at(file, row.pos, u64::from(packed))?;
    Ok(Entry {
        name,
        method,
        date,
        time,
        crc,
        packed: u64::from(packed),
        size: u64::from(size),
        header,
        data: row.pos,
    })
}

/// The central directory of `file`, whose end record is its last bytes.
pub fn directory(file: &[u8]) -> Result<Vec<Entry>> {
    let len = file.len() as u64;
    let lowest = len.saturating_sub(22 + 0xffff);
    let mut end = None;
    for start in (lowest..=len.saturating_sub(22)).rev() {
        let mut row = Cursor::new(file, start);
        if row.take(4)? == b"PK\x05\x06" {
            let comment = u64::from(Cursor::new(file, start + 20).u16()?);
            if start + 22 + comment == len {
                end = Some(start);
                break;
            }
        }
    }
    let Some(end) = end else {
        return damaged("no ZIP end record at the end");
    };
    let mut row = Cursor::new(file, end + 8);
    let count = row.u32()? >> 16;
    let (size, start) = (u64::from(row.u32()?), u64::from(row.u32()?));
    if start + size != end {
        return damaged("the ZIP directory does not end at its end record");
    }
    let mut entries = Vec::new();
    let mut row = Cursor::new(file, start);
    for _ in 0..count {
        if row.take(4)? != b"PK\x01\x02" {
            return damaged("ZIP directory entry");
        }
        row.take(12)?;
        let (crc, packed, size) = (row.u32()?, row.u32()?, row.u32()?);
        let (name, extra, comment) = (row.u16()?, row.u16()?, row.u16()?);
        row.take(8)?;
        let header = u64::from(row.u32()?);
        let name = latin1(row.take(u64::from(name))?);
        row.take(u64::from(extra) + u64::from(comment))?;
        let mut entry = local(file, header)?;
        if (entry.crc, entry.packed, entry.size) != (crc, u64::from(packed), u64::from(size)) {
            // A streamed entry leaves its sizes to the directory.
            entry.crc = crc;
            entry.packed = u64::from(packed);
            entry.size = u64::from(size);
        }
        entry.name = name;
        entries.push(entry);
    }
    if row.pos != end {
        return damaged("the ZIP directory has bytes left over");
    }
    Ok(entries)
}
