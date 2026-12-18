//! Install4j media. Every offset comes from a table or from a length that the
//! launcher states, and the ranges have to meet exactly. By observation of
//! media from install4j 7 to 13.

use crate::bytes::{Cursor, at, latin1};
use crate::sink::Sink;
use crate::{Result, damaged, pe, zip};

const TABLE: u32 = 0xe8e4_13d5;
const NAMES: u32 = 2003;
/// The launcher of a Unix installer is a shell script of some 20 KB.
const SCRIPT: usize = 128 * 1024;

pub fn unpack(data: &[u8], sink: &mut Sink) -> Result<()> {
    if data.starts_with(b"MZ") {
        windows(data, sink)
    } else if data.starts_with(b"#!") {
        unix(data, sink)
    } else {
        // Contents/Resources/app/*.dat of a macOS installer.
        archive("data", data, sink)
    }
}

fn windows(data: &[u8], sink: &mut Sink) -> Result<()> {
    let image = pe::image(data)?;
    let mut row = Cursor::new(data, image.overlay);
    if (row.u32()?, row.u32()?) != (TABLE, 1) {
        return damaged("no install4j table after the last section");
    }
    let crc = row.u32()?;
    let length = row.u64()?;
    let end = row.pos.saturating_add(length);
    if crc32fast::hash(at(data, row.pos, length)?) != crc {
        return damaged("CRC-32 of the install4j payload");
    }
    let mut names = Vec::new();
    for _ in 0..row.u32()? {
        let (key, length) = (row.u32()?, row.u32()?);
        let value = row.take(u64::from(length))?;
        if key == NAMES {
            names = value
                .split(|&b| b == b';')
                .filter(|n| !n.is_empty())
                .collect();
        }
    }
    for _ in 0..row.u32()? {
        row.u32()?;
        let length = row.u32()?;
        row.take(u64::from(length))?;
    }
    if row.u32()? != 0 {
        return damaged("the install4j string tables do not end");
    }
    for name in names {
        let length = row.u64()?;
        let body: Vec<u8> = row.take(length)?.iter().map(|b| b ^ 0x88).collect();
        sink.put(&format!("launcher/{}", latin1(name)), &body, "crc32")?;
    }
    if data_files(data, row.pos, sink)? != end {
        return damaged("the install4j data files do not end at the payload's end");
    }
    Ok(())
}

/// The script names both lengths: the bytes after the script, and the runtime
/// archive at the end of the file.
fn unix(data: &[u8], sink: &mut Sink) -> Result<()> {
    let script = &data[..data.len().min(SCRIPT)];
    let file = data.len() as u64;
    let payload = number_after(script, b"-Dexe4j.totalDataLength=")?;
    let runtime = number_after(script, b"tail -c ")?;
    let (Some(start), Some(tail)) = (file.checked_sub(payload), file.checked_sub(runtime)) else {
        return damaged("a length in the script is larger than the file");
    };
    if start == 0 || start > SCRIPT as u64 || tail < start || at(data, start - 1, 1)? != b"\n" {
        return damaged("the lengths in the script do not fit it");
    }
    if data_files(data, start, sink)? != tail {
        return damaged("the install4j data files do not meet the runtime archive");
    }
    sink.put(
        "launcher/sfx_archive.tar.gz",
        at(data, tail, runtime)?,
        "length",
    )
}

/// The one number that follows `key`. The script may repeat it.
fn number_after(script: &[u8], key: &[u8]) -> Result<u64> {
    let mut found = None;
    for start in 0..script.len().saturating_sub(key.len()) {
        if !script[start..].starts_with(key) {
            continue;
        }
        let digits = script[start + key.len()..]
            .iter()
            .take_while(|b| b.is_ascii_digit());
        let text: String = digits.map(|&b| char::from(b)).collect();
        match (text.parse::<u64>(), found) {
            (Err(_), _) => continue,
            (Ok(value), Some(other)) if value != other => {
                return damaged("two lengths in the script");
            }
            (Ok(value), _) => found = Some(value),
        }
    }
    found.map_or_else(|| damaged("the script does not give its lengths"), Ok)
}

/// The big-endian list of data files: a count, names with sizes, then the
/// files in that order. Returns where they end.
fn data_files(data: &[u8], start: u64, sink: &mut Sink) -> Result<u64> {
    let mut row = Cursor::new(data, start);
    if row.u32_be()? != TABLE {
        return damaged("no install4j data files");
    }
    let mut files = Vec::new();
    for _ in 0..row.u32_be()? {
        let name = row.u16_be()?;
        let name = latin1(row.take(u64::from(name))?);
        files.push((name, row.u64_be()?));
    }
    for (name, size) in files {
        archive(&name, row.take(size)?, sink)?;
    }
    Ok(row.pos)
}

/// A data file is a ZIP, or an LZMA-alone stream that holds one.
fn archive(name: &str, body: &[u8], sink: &mut Sink) -> Result<()> {
    let expanded;
    let zip = if body.starts_with(b"PK") {
        body
    } else {
        let reader = lzma_rust2::LzmaReader::new_mem_limit(body, 256 * 1024, None)
            .or_else(|e| damaged(format!("{name}: LZMA header: {e}")))?;
        expanded = sink.decode(reader, None)?;
        &expanded
    };
    for entry in zip::directory(zip)? {
        // Folders are written as `bin\/`.
        if entry.name.ends_with('/') {
            continue;
        }
        let file = entry.read(zip, sink)?;
        sink.put(&format!("{name}/{}", entry.name), &file, "crc32")?;
    }
    Ok(())
}
