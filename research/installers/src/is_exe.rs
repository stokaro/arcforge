//! What InstallShield programs append to themselves. Five layouts, each read
//! from the end of the last section. The coded layouts are described by
//! lifenjoiner/ISx (MIT); the other three by observation.

use crate::bytes::{Cursor, at, latin1, u32_at};
use crate::sink::Sink;
use crate::{Error, Result, damaged, pe};

const CODED: u32 = 2;
const CODED_BLOCKS: u32 = 4;

pub fn unpack(data: &[u8], sink: &mut Sink) -> Result<()> {
    let image = pe::image(data)?;
    let overlay = at(data, image.overlay, image.end - image.overlay)?;
    if overlay.starts_with(b"ISSetupStream\0") {
        stream(overlay, true, sink)
    } else if overlay.starts_with(b"InstallShield\0") {
        stream(overlay, false, sink)
    } else if let Some((start, cabinet)) = package_for_the_web(overlay) {
        sink.note("PackageForTheWeb settings before the cabinet are coded and stay unread");
        sink.put("package.cab", cabinet, "length")?;
        sink.note(format!("Microsoft cabinet at {:#x}", image.overlay + start));
        Ok(())
    } else if let Some(members) = coded_list(overlay) {
        sink.note("the names of the members are coded and stay unread");
        for (number, member) in members.iter().enumerate() {
            sink.put(&format!("member-{}", number + 1), member, "length")?;
        }
        Ok(())
    } else if let Some(members) = plain_list(overlay) {
        for (path, member) in members {
            sink.put(&path, member, "length")?;
        }
        Ok(())
    } else {
        Err(Error::Unsupported("this data after the program".into()))
    }
}

/// `InstallShield` (312-byte records) and `ISSetupStream` (24-byte records
/// and a UTF-16 name).
fn stream(overlay: &[u8], wide: bool, sink: &mut Sink) -> Result<()> {
    let mut row = Cursor::new(overlay, 14);
    let count = row.u16()?;
    let kind = row.u32()?;
    if kind > 4 {
        return Err(Error::Unsupported(format!("stream type {kind}")));
    }
    row.take(26)?;
    for _ in 0..count {
        let (name, flags, length, inflate) = if wide {
            let name = row.u32()?;
            let flags = row.u32()?;
            row.take(2)?;
            let length = row.u32()?;
            row.take(8)?;
            let inflate = row.u16()?;
            if kind == 4 {
                row.take(24)?;
            }
            let units: Vec<u16> = row
                .take(u64::from(name))?
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| u16::from_le_bytes(pair))
                .collect();
            let name = String::from_utf16(&units).or_else(|_| damaged("a name is not UTF-16"))?;
            (
                name.trim_end_matches('\0').to_string(),
                flags,
                length,
                inflate,
            )
        } else {
            let mut record = Cursor::new(row.take(312)?, 0);
            let name = latin1(record.cstr(260)?);
            record.pos = 260;
            let flags = record.u32()?;
            record.u32()?;
            let length = record.u32()?;
            record.pos = 280;
            (name, flags, length, record.u16()?)
        };
        let stored = row.take(u64::from(length))?;
        let plain = decode(&name, stored, flags)?;
        let body = match inflate {
            0 => sink.decode(&plain[..], Some(u64::from(length)))?,
            _ => sink.decode(flate2::read::ZlibDecoder::new(&plain[..]), None)?,
        };
        let check = if inflate == 0 { "length" } else { "adler32" };
        sink.put(&name, &body, check)?;
    }
    if row.pos != overlay.len() as u64 {
        sink.note(format!(
            "{} bytes after the last member",
            overlay.len() as u64 - row.pos
        ));
    }
    Ok(())
}

/// Not encryption: the key is the member's own name.
fn decode(name: &str, stored: &[u8], flags: u32) -> Result<Vec<u8>> {
    if flags & (CODED | CODED_BLOCKS) == 0 {
        return Ok(stored.to_vec());
    }
    let name = name.as_bytes();
    if name.is_empty() {
        return damaged("a coded member has no name");
    }
    let key: Vec<u8> = name
        .iter()
        .zip([0x13, 0x35, 0x86, 0x07].iter().cycle())
        .map(|(a, b)| a ^ b)
        .collect();
    let block = match flags & CODED_BLOCKS {
        0 => stored.len().max(1),
        _ => 1024,
    };
    let mut plain = Vec::with_capacity(stored.len());
    for part in stored.chunks(block) {
        let coded = part.iter().zip(key.iter().cycle());
        plain.extend(coded.map(|(byte, key)| !(key ^ byte.rotate_left(4))));
    }
    Ok(plain)
}

/// A u32 length, that many bytes of coded settings, and a Microsoft cabinet
/// whose own length field ends exactly where the payload ends.
fn package_for_the_web(overlay: &[u8]) -> Option<(u64, &[u8])> {
    let start = 4 + u64::from(u32_at(overlay, 0).ok()?);
    let length = overlay.len() as u64;
    let cabinet = at(overlay, start, length.checked_sub(start)?).ok()?;
    let declared = u64::from(u32_at(cabinet, 8).ok()?);
    (cabinet.starts_with(b"MSCF") && declared == length - start).then_some((start, cabinet))
}

/// A u32 length, a coded name, four unknown bytes, a u32 size and the data.
/// A zero ends a group of members. The list must end with the payload.
fn coded_list(overlay: &[u8]) -> Option<Vec<&[u8]>> {
    let mut row = Cursor::new(overlay, 0);
    let mut members = Vec::new();
    while row.pos < overlay.len() as u64 {
        let name = row.u32().ok()?;
        if name == 0 && !members.is_empty() {
            continue;
        }
        if !(1..=520).contains(&name) {
            return None;
        }
        row.take(u64::from(name)).ok()?;
        // The start of the form with a cabinet, cut short.
        if row.take(4).ok()? == b"MSCF" {
            return None;
        }
        let size = row.u32().ok()?;
        members.push(row.take(u64::from(size)).ok()?);
    }
    (!members.is_empty()).then_some(members)
}

/// A name, a path, a version and a decimal size, each ended by a NUL, then the
/// data. The list must end with the payload.
fn plain_list(overlay: &[u8]) -> Option<Vec<(String, &[u8])>> {
    let mut row = Cursor::new(overlay, 0);
    let mut members = Vec::new();
    while row.pos < overlay.len() as u64 {
        row.cstr(260).ok()?;
        let path = latin1(row.cstr(520).ok()?);
        row.cstr(64).ok()?;
        let size = latin1(row.cstr(20).ok()?).parse().ok()?;
        members.push((path, row.take(size).ok()?));
    }
    (!members.is_empty()).then_some(members)
}
