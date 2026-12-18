//! Setup Factory 8 to 10. The overlay holds the runtime, a catalog of support
//! files, then the installed files, whose table is in `irsetup.dat`. Layout
//! after the MIT notes in SpecterShell/Dumplings, checked on one installer.

use std::io::Read;

use crate::bytes::{Cursor, at, latin1};
use crate::sink::Sink;
use crate::{Error, Result, damaged, pe};

const MAGIC: [u8; 16] = [
    0xe0, 0xe0, 0xe1, 0xe1, 0xe2, 0xe2, 0xe3, 0xe3, 0xe4, 0xe4, 0xe5, 0xe5, 0xe6, 0xe6, 0xe7, 0xe7,
];

pub fn unpack(data: &[u8], sink: &mut Sink) -> Result<()> {
    let image = pe::image(data)?;
    let data = at(data, 0, image.end)?;
    let mut row = Cursor::new(data, image.overlay);
    if row.take(16)? != MAGIC {
        return Err(Error::Unsupported(
            "another Setup Factory generation".into(),
        ));
    }
    row.take(10)?;
    let size = row.u64()?;
    let mut runtime = row.take(size)?.to_vec();
    for byte in runtime.iter_mut().take(2000) {
        *byte ^= 7;
    }
    if !runtime.starts_with(b"MZ") {
        return damaged("the Setup Factory runtime");
    }
    sink.put("installer/irsetup.exe", &runtime, "length")?;
    // Either the number of entries, or a second program and then the number.
    let mut peek = row.clone();
    let size = peek.u64()?;
    if let Ok(library) = peek.take(size)
        && library.starts_with(b"MZ")
    {
        sink.put("installer/lua.dll", library, "length")?;
        row = peek;
    }
    let mut table = None;
    for _ in 0..row.u32()? {
        let name = latin1(Cursor::new(row.take(264)?, 0).cstr(264)?);
        let size = row.u64()?;
        let crc = row.u32()?;
        row.u32()?;
        let body = expand(row.take(size)?, None, crc, sink)?;
        sink.put(&format!("installer/{name}"), &body, "crc32")?;
        if name.eq_ignore_ascii_case("irsetup.dat") {
            table = Some(body);
        }
    }
    let Some(table) = table else {
        return damaged("no irsetup.dat");
    };
    for file in files(&table, data.len() as u64 - row.pos)? {
        let packed = row.take(file.packed)?;
        let body = match file.stored {
            true => checked(sink.decode(packed, Some(file.size))?, file.crc)?,
            false => expand(packed, Some(file.size), file.crc, sink)?,
        };
        sink.put(&file.name.replace('%', ""), &body, "crc32")?;
    }
    let left = data.len() as u64 - row.pos;
    if left > 8 {
        sink.note(format!("{left} bytes after the last installed file"));
    }
    Ok(())
}

/// LZMA2 or LZMA with the size in front, or PKWARE DCL.
fn expand(packed: &[u8], size: Option<u64>, crc: u32, sink: &mut Sink) -> Result<Vec<u8>> {
    let mut row = Cursor::new(packed, 0);
    let body = match row.u8()? {
        0 | 1 => sink.decode(explode::ExplodeReader::new(packed), size)?,
        0x5d => {
            let reader = lzma_rust2::LzmaReader::new_mem_limit(packed, 256 * 1024, None)
                .or_else(|e| damaged(format!("LZMA header: {e}")))?;
            sink.decode(reader, size)?
        }
        properties @ 2..=40 => {
            let dictionary = (2 | u32::from(properties & 1)) << (properties / 2 + 11);
            if dictionary > 128 << 20 {
                return Err(Error::Limit);
            }
            let declared = row.u64()?;
            let data = &packed[9..];
            let reader = lzma_rust2::Lzma2Reader::new(data, dictionary, None);
            sink.decode(reader.take(declared.saturating_add(1)), Some(declared))?
        }
        other => return Err(Error::Unsupported(format!("compression byte {other:#x}"))),
    };
    checked(body, crc)
}

fn checked(body: Vec<u8>, crc: u32) -> Result<Vec<u8>> {
    match crc32fast::hash(&body) == crc {
        true => Ok(body),
        false => damaged("CRC-32 of a Setup Factory member"),
    }
}

struct File {
    name: String,
    size: u64,
    packed: u64,
    crc: u32,
    stored: bool,
}

/// The table of installed files in `irsetup.dat`: MFC objects of the class
/// `CSetupFileData`. Their policy fields differ between releases and are
/// skipped here up to the next object. What makes the result safe to use is
/// the rest: the packed sizes must fill `payload`, and every CRC-32 must hold.
fn files(table: &[u8], payload: u64) -> Result<Vec<File>> {
    const CLASS: &[u8] = b"\xff\xff\x01\0\x0e\0CSetupFileData";
    let Some(class) = table.windows(CLASS.len()).position(|text| text == CLASS) else {
        return damaged("no file table in irsetup.dat");
    };
    let class = class as u64;
    let Some(start) = class.checked_sub(2) else {
        return damaged("no file count in irsetup.dat");
    };
    let count = Cursor::new(table, start).u16()?;
    let mut row = Cursor::new(table, class + CLASS.len() as u64);
    let mut files: Vec<File> = Vec::new();
    let mut left = payload;
    let mut class_reference = None;
    for number in 1..=count {
        row.take(5)?;
        text(&mut row)?;
        let base = text(&mut row)?;
        for _ in 0..4 {
            text(&mut row)?;
        }
        row.take(2)?;
        let size = row.u64()?;
        row.u8()?;
        for _ in 0..3 {
            if row.u32()? != 0x8000_000a {
                return damaged("a date in a Setup Factory file record");
            }
            row.u64()?;
        }
        row.take(25)?;
        let folder = text(&mut row)?;
        // Packed size, CRC-32 and the stored flag end the record.
        let from = row.pos;
        let end = (from + 13..from + 4096).find(|&end| {
            if number == count {
                let packed = Cursor::new(table, end - 13).u64();
                packed.is_ok_and(|packed| packed <= left && left - packed <= 8)
            } else {
                // A reference to the class, the same in every record, and the
                // five bytes in front of each object.
                let next = at(table, end, 7);
                next.is_ok_and(|next| {
                    let same = class_reference.is_none_or(|known: &[u8]| *known == next[..2]);
                    same && next[1] & 0x80 != 0 && next[2..] == [1, 0, 0, 0, 0]
                })
            }
        });
        let Some(end) = end else {
            return damaged("a Setup Factory file record has no end");
        };
        if number < count {
            class_reference = Some(at(table, end, 2)?);
        }
        row.pos = end - 13;
        let (packed, crc, stored) = (row.u64()?, row.u32()?, row.u8()? != 0);
        row.pos = if number == count { end } else { end + 2 };
        left = left
            .checked_sub(packed)
            .map_or_else(|| damaged("packed sizes"), Ok)?;
        let name = format!("{folder}/{base}");
        files.push(File {
            name,
            size,
            packed,
            crc,
            stored,
        });
    }
    Ok(files)
}

/// A length byte, or 255 and a u16, then the text.
fn text(row: &mut Cursor<'_>) -> Result<String> {
    let length = match row.u8()? {
        255 => u64::from(row.u16()?),
        length => u64::from(length),
    };
    Ok(latin1(row.take(length)?))
}
