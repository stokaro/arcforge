//! CreateInstall setups: the Gentee launcher states the length of everything
//! appended to it, and the last part is a GEA archive. Layout after the MIT
//! sources of gentee/c-gentee (launcher.c, geacommon.g, gead.g, geadfile.g);
//! those describe GEA 1, the 64-bit fields of GEA 2 are from observation.

use crate::bytes::{Cursor, at, latin1};
use crate::sink::Sink;
use crate::{Error, Result, damaged, lzge, pe};

const SIGNATURE: &[u8] = b"Gentee Launcher\0";
const FOLDER: u16 = 0x10;

pub fn unpack(data: &[u8], sink: &mut Sink) -> Result<()> {
    let image = pe::image(data)?;
    let program = at(data, 0, image.overlay)?;
    // The record states its own position, so a stray copy of the text fails.
    let found = program
        .windows(SIGNATURE.len())
        .enumerate()
        .find(|(start, text)| {
            let own = Cursor::new(program, *start as u64 + 45).u32();
            *text == SIGNATURE && own.is_ok_and(|own| own as usize == *start)
        });
    let Some((start, _)) = found else {
        return damaged("no Gentee launcher record");
    };
    let start = start as u64;
    let mut row = Cursor::new(program, start + 16);
    let (program_size, whole) = (u64::from(row.u32()?), u64::from(row.u32()?));
    let parts = Cursor::new(program, start + 25).u8()?;
    if parts == 0 || parts > 8 || program_size != image.overlay {
        return damaged("the launcher record");
    }
    let mut row = Cursor::new(program, start + 49);
    let mut position = program_size;
    let mut archive = position;
    for _ in 0..parts {
        archive = position;
        position = position.saturating_add(row.u64()?);
    }
    if position != whole || whole > image.end {
        return damaged("the appended parts do not add up to the file length");
    }
    self::archive(at(data, 0, whole)?, archive, sink)
}

struct File {
    name: String,
    size: u64,
    packed: u64,
    crc: u32,
    password: u32,
}

/// The archive at `start`; the file ends where the archive ends.
pub fn archive(data: &[u8], start: u64, sink: &mut Sink) -> Result<()> {
    let mut row = Cursor::new(data, start);
    if row.take(4)? != b"GEA\0" || row.u16()? != 0 {
        return damaged("no GEA main volume");
    }
    row.u32()?;
    let version = row.u16()?;
    if version != 1 && version != 2 {
        return Err(Error::Unsupported(format!("GEA version word {version:#x}")));
    }
    row.u64()?;
    let flags = row.u32()?;
    if row.u16()? != 1 {
        return Err(Error::Unsupported("a GEA archive in volumes".into()));
    }
    let header = u64::from(row.u32()?);
    let packed = row.u64()?;
    let table = row.u32()? as usize;
    let whole = row.u64()?;
    row.take(16)?;
    let moved = u64::from(row.u32()?);
    row.u8()?;
    let (block, solid) = (row.u8()?, row.u8()?);
    let (block, solid) = (usize::from(block) << 18, usize::from(solid) << 18);
    row.cstr(260)?;
    if flags & 1 != 0 {
        let count = row.u16()?;
        row.take(u64::from(count) * 4)?;
    }
    let body = start + header;
    if row.pos > body
        || whole != data.len() as u64
        || body.saturating_add(packed) != whole
        || moved > packed
    {
        return damaged("the GEA header does not match the file length");
    }
    let stored = at(data, row.pos, body - row.pos)?;
    let mut unpacked = Vec::new();
    let table = if flags & 2 != 0 {
        if table > 64 << 20 {
            return Err(Error::Limit);
        }
        lzge::decode(stored, &mut unpacked, table)?;
        &unpacked[..]
    } else {
        at(stored, 0, table as u64)?
    };
    let files = files(table, version)?;

    // The end of the data is stored first, so that a small header read gets
    // it; put the two pieces back in order.
    let mut stream = at(data, body + moved, packed - moved)?.to_vec();
    stream.extend_from_slice(at(data, body, moved)?);
    let mut position = 0;
    let mut window = Vec::new();
    for file in files {
        let members = at(&stream, position, file.packed)?;
        position += file.packed;
        if file.password != 0 {
            sink.note(format!("{}: needs a password", file.name));
            continue;
        }
        match blocks(members, version, &file, block, solid, &mut window, sink)? {
            Some(body) if !crc32fast::hash(&body) != file.crc => {
                return damaged(format!("CRC-32 of {:?}", file.name));
            }
            Some(body) => sink.put(&file.name, &body, "crc32")?,
            None => sink.note(format!("{}: PPMd, {} bytes", file.name, file.size)),
        }
    }
    Ok(())
}

/// A field that a record leaves out keeps its value from the record before.
fn files(table: &[u8], version: u16) -> Result<Vec<File>> {
    let mut row = Cursor::new(table, 0);
    let (mut password, mut folder) = (0, String::new());
    let mut files = Vec::new();
    while row.pos < table.len() as u64 {
        let flags = row.u16()?;
        row.u64()?;
        let mut size = || match version {
            1 => row.u32().map(u64::from),
            _ => row.u64(),
        };
        let (size, packed) = (size()?, size()?);
        let crc = row.u32()?;
        for (bit, length) in [(0x01, 4), (0x20, 8), (0x40, 4)] {
            if flags & bit != 0 {
                row.take(length)?;
            }
        }
        if flags & 0x80 != 0 {
            password = row.u32()?;
        }
        let name = latin1(row.cstr(1024)?);
        if flags & FOLDER != 0 {
            folder = latin1(row.cstr(1024)?);
        }
        let name = format!("{folder}/{name}");
        files.push(File {
            name,
            size,
            packed,
            crc,
            password,
        });
    }
    Ok(files)
}

/// The blocks of one file, or `None` when one uses PPMd.
fn blocks(
    stored: &[u8],
    version: u16,
    file: &File,
    block: usize,
    solid: usize,
    window: &mut Vec<u8>,
    sink: &mut Sink,
) -> Result<Option<Vec<u8>>> {
    let mut row = Cursor::new(stored, 0);
    let mut body = Vec::new();
    while (body.len() as u64) < file.size {
        sink.check_canceled()?;
        let order = row.u8()? & 0x7f;
        let length = match version {
            1 => u64::from(row.u32()?),
            _ => row.u64()?,
        };
        let packed = row.take(length)?;
        let left = file.size - body.len() as u64;
        let size = usize::try_from(left).map_or(block, |left| left.min(block));
        if order != 0x10 {
            window.clear();
        } else if window.len() + size > block + solid {
            window.drain(..window.len().saturating_sub(solid));
        }
        match order >> 4 {
            0 if length <= left => body.extend_from_slice(packed),
            0 => return damaged("a stored GEA block is too long"),
            1 => {
                let start = window.len();
                lzge::decode(packed, window, start + size)?;
                body.extend_from_slice(&window[start..]);
            }
            2 => return Ok(None),
            other => return Err(Error::Unsupported(format!("GEA method {other}"))),
        }
    }
    Ok(Some(body))
}
