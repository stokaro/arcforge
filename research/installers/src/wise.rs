//! Wise installers whose payload is in ZIP form. The overlay header gives the
//! members in front of the script's file list; the script gives the installed
//! paths. By observation of the Python 1.5.2 to 2.3.5 installers; the names of
//! the header fields are those of the MIT notes in SpecterShell/Dumplings.

use std::collections::HashMap;

use crate::bytes::{Cursor, at, latin1, u16_at};
use crate::sink::Sink;
use crate::{Error, Result, damaged, pe, zip};

pub fn unpack(data: &[u8], sink: &mut Sink) -> Result<()> {
    let image = pe::image(data)?;
    let payload = at(data, 0, image.end)?;
    // The segments and resources of a 16-bit program are measured in units of
    // 16 bytes, and Wise starts inside the last unit.
    let slack = if image.sections.is_empty() { 15 } else { 0 };
    let Some(header) =
        (0..=slack).find_map(|back| Header::parse(payload, image.overlay.checked_sub(back)?).ok())
    else {
        return Err(Error::Unsupported("this Wise overlay header".into()));
    };
    let script_size = header.script_size;
    let entries = zip::directory(payload)?;
    let mut position = header.end;
    let mut script = None;
    for length in header.lengths {
        // Some slots are unused and hold other values, so a slot counts only
        // when an entry of exactly that length is at the cursor.
        let Ok(entry) = zip::local(payload, position) else {
            break;
        };
        if entry.end() - position != length {
            continue;
        }
        position = entry.end();
        if script.is_none() && entry.size == script_size {
            script = Some(entry);
        }
    }
    let Some(script) = script else {
        return damaged("no Wise script where the header puts it");
    };
    let script = script.read(payload, sink)?;

    // Join the script's records with the directory: a record states start and
    // end from `position`, the date, the time and the size.
    let paths = paths(&script);
    let mut unnamed = 0;
    for entry in &entries {
        let key = entry.header.checked_sub(position).map(|start| Key {
            start,
            end: entry.end() - position,
            date: entry.date,
            time: entry.time,
            size: entry.size,
        });
        let body = entry.read(payload, sink)?;
        match key.and_then(|key| paths.get(&key)) {
            Some(path) => sink.put(&path.replace('%', ""), &body, "crc32")?,
            None => {
                unnamed += 1;
                let name = format!("installer/{:08x}-{}", entry.header, entry.name);
                sink.put(&name, &body, "crc32")?;
            }
        }
    }
    sink.note(format!(
        "{} members, {unnamed} without a path in the script",
        entries.len()
    ));
    sink.put("installer/script.bin", &script, "crc32")
}

struct Header {
    script_size: u64,
    /// The members in front of the installed files, in their order.
    lengths: Vec<u64>,
    end: u64,
}

impl Header {
    fn parse(payload: &[u8], start: u64) -> Result<Header> {
        let mut row = Cursor::new(payload, start);
        if row.u8()? != 0 {
            return Err(Error::Unsupported("a Wise overlay with a DLL name".into()));
        }
        row.take(24)?;
        let script_size = u64::from(row.u32()?);
        // Ten sizes in the oldest header, fourteen later. The file's own
        // length ends the list, after the unpacked size of the last member.
        let mut lengths = Vec::new();
        loop {
            match u64::from(row.u32()?) {
                end if end == payload.len() as u64 => break,
                _ if lengths.len() == 13 => return damaged("no file length in the Wise header"),
                length => lengths.push(length),
            }
        }
        lengths.pop();
        // Later versions put a bitmap first, then up to two values, a marker
        // and the texts of the first window.
        if !at(payload, row.pos, 2)?.starts_with(b"PK") {
            lengths.insert(0, u64::from(row.u32()?));
            row.u32()?;
            while !matches!(u16_at(payload, row.pos)?, 0x0008 | 0x0800) {
                row.u32()?;
                if row.pos > start + 160 {
                    return damaged("no end of the Wise header");
                }
            }
            row.u16()?;
            let text = row.u8()?;
            row.take(u64::from(text))?;
        }
        if !at(payload, row.pos, 4)?.starts_with(b"PK\x03\x04") {
            return Err(Error::Unsupported(
                "a Wise payload that is not in ZIP form".into(),
            ));
        }
        Ok(Header {
            script_size,
            lengths,
            end: row.pos,
        })
    }
}

#[derive(PartialEq, Eq, Hash)]
struct Key {
    start: u64,
    end: u64,
    date: u16,
    time: u16,
    size: u64,
}

/// Every place in the script that could be a file record. Sixteen bytes must
/// equal an entry of the directory before one of these is used.
fn paths(script: &[u8]) -> HashMap<Key, String> {
    let mut found = HashMap::new();
    for start in 0..script.len().saturating_sub(40) as u64 {
        let mut row = Cursor::new(script, start);
        let mut read = || -> Result<(Key, String)> {
            let (start, end) = (u64::from(row.u32()?), u64::from(row.u32()?));
            let (date, time) = (row.u16()?, row.u16()?);
            let size = u64::from(row.u32()?);
            if end <= start {
                return damaged("not a file record");
            }
            // Twenty zero bytes and a CRC-32, except in the oldest scripts.
            if at(script, row.pos, 20)?.iter().all(|&b| b == 0) {
                row.take(24)?;
            }
            let path = latin1(row.cstr(512)?);
            Ok((
                Key {
                    start,
                    end,
                    date,
                    time,
                    size,
                },
                path,
            ))
        };
        if let Ok((key, path)) = read()
            && path.starts_with('%')
        {
            found.entry(key).or_insert(path);
        }
    }
    found
}
