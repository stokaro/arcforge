//! Formats that mask their index or data with a value that is fixed or stored
//! in the file: Egosoft CAT/DAT and PCK, Homeworld BIG, RPG Maker RGSS.
//! None of these is encryption with a secret key.

use std::io::{self, Read};

use crate::{Body, Check, Entry, Error, Fields, Files, Limits, Result, bad};

type Opened = (String, Vec<Entry>, Vec<String>);

pub fn open(files: &mut Files, head: &[u8], ext: &str, limits: &Limits) -> Result<Option<Opened>> {
    if let Some(version) = head.strip_prefix(b"RGSSAD\0").and_then(|rest| rest.first()) {
        return match version {
            1 => rgss1(files, limits).map(Some),
            3 => rgss3(files, limits).map(Some),
            _ => Err(Error::Unsupported(format!(
                "RGSS archive version {version}"
            ))),
        };
    }
    if head.starts_with(b"RBF1.23") {
        return homeworld(files, limits).map(Some);
    }
    match ext {
        "cat" => catalog(files, limits),
        "pck" | "pbd" | "pbb" if head.len() > 4 => {
            let key = head[0] ^ 0xC8;
            if [head[1] ^ key, head[2] ^ key, head[3] ^ key] != [0x1F, 0x8B, 8] {
                return Ok(None);
            }
            let body = Body::Gzip {
                at: 1,
                len: files.len(0) - 1,
                key,
            };
            let entry = Entry {
                name: None,
                size: None,
                check: Check::None,
                body,
            };
            Ok(Some((
                "Egosoft masked gzip".into(),
                vec![entry],
                Vec::new(),
            )))
        }
        _ => Ok(None),
    }
}

/// X2/X3 catalogs are masked text. X Rebirth and X4 catalogs are plain text
/// with a time and an MD5. The data file has the same stem, not the name in
/// the first line, which the games ignore.
fn catalog(files: &mut Files, limits: &Limits) -> Result<Option<Opened>> {
    let mut text = files.bytes(0, 0, files.len(0), limits.metadata)?;
    // The mask of the byte at i is (0xDB + i) mod 256.
    let unmasked: Vec<u8> = text
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ 0xDB_u8.wrapping_add(i as u8))
        .collect();
    let first = unmasked
        .split(|b| *b == b'\n')
        .next()
        .unwrap_or_default()
        .trim_ascii_end();
    let old = first.len() > 4
        && first.iter().all(|b| (0x20..0x7F).contains(b))
        && first.to_ascii_lowercase().ends_with(b".dat");
    if old {
        text = unmasked[unmasked.len().min(first.len() + 1)..].to_vec();
    }
    let mut rows = Vec::new();
    for line in text
        .split(|b| *b == b'\n')
        .map(<[u8]>::trim_ascii_end)
        .filter(|line| !line.is_empty())
    {
        // Paths may hold spaces; the fixed fields are at the end.
        let line = String::from_utf8_lossy(line);
        let mut fields = line.rsplitn(if old { 2 } else { 4 }, ' ');
        let (sum, _time) = if old {
            (None, None)
        } else {
            (fields.next().and_then(md5_of), fields.next())
        };
        let size = fields.next().and_then(|size| size.parse::<u64>().ok());
        match (fields.next(), size, old || sum.is_some()) {
            (Some(path), Some(size), true) => rows.push((path.to_owned(), size, sum)),
            _ if old => return bad("a catalog line has no size"),
            _ => return Ok(None),
        }
    }
    if rows.is_empty() && !old {
        return Ok(None);
    }
    let stem = files
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_owned();
    let data = files.sidecar(&format!("{stem}.dat"))?;
    let (mut at, mut out) = (0_u64, Vec::new());
    for (path, len, sum) in rows {
        files.range(data, at, len)?;
        let mut entry = Entry::plain(path, data, at, len);
        if old {
            entry.body = Body::Xor {
                file: data,
                at,
                len,
                key: 0x33,
            };
        }
        entry.check = sum
            .filter(|sum| *sum != [0; 16])
            .map_or(Check::None, Check::Md5);
        out.push(entry);
        at += len; // checked by `range`
    }
    let format = if old {
        "Egosoft X2/X3 catalog"
    } else {
        "Egosoft X Rebirth/X4 catalog"
    };
    Ok(Some((format.into(), out, Vec::new())))
}

fn md5_of(hex: &str) -> Option<[u8; 16]> {
    let mut out = [0; 16];
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

/// Homeworld (1999). The name is stored, masked, before the data.
fn homeworld(files: &Files, limits: &Limits) -> Result<Opened> {
    let count = Fields::new(&files.bytes(0, 7, 4, 4)?).u32()? as u64;
    let table = files.bytes(0, 15, count * 32, limits.metadata)?;
    let mut fields = Fields::new(&table);
    let mut out = Vec::new();
    for _ in 0..count {
        fields.take(8)?; // CRC-32 of each half of the name
        let (length, stored, size) = (
            fields.u32()? as u64,
            fields.u32()? as u64,
            fields.u32()? as u64,
        );
        let at = fields.u32()? as u64;
        fields.u32()?; // Unix time
        let packed = fields.take(4)?[0];
        let mut name = files.bytes(0, at, length, 260)?;
        let mut last = 0xD5;
        for byte in &mut name {
            last ^= *byte;
            *byte = last;
        }
        let at = at + length + 1;
        files.range(0, at, stored)?;
        let mut entry = Entry::plain(String::from_utf8_lossy(&name), 0, at, size);
        if packed != 0 {
            entry.body = Body::Refused("LZSS data, not in this prototype");
        }
        out.push(entry);
    }
    Ok(("Homeworld BIG".into(), out, Vec::new()))
}

fn step(key: &mut u32) -> u32 {
    let now = *key;
    *key = key.wrapping_mul(7).wrapping_add(3);
    now
}

/// RPG Maker XP and VX: no table. Each header is masked by one running key,
/// so the whole file is walked to list it; the data itself is skipped.
fn rgss1(files: &Files, limits: &Limits) -> Result<Opened> {
    let (mut key, mut at, end) = (0xDEAD_CAFE, 8_u64, files.len(0));
    let (mut out, mut used) = (Vec::new(), 0);
    while at < end {
        let length = Fields::new(&files.bytes(0, at, 4, 4)?).u32()? ^ step(&mut key);
        if length == 0 || length > 1024 {
            return bad("a name length is not possible");
        }
        used += length as usize;
        if used > limits.metadata || out.len() == limits.entries {
            return Err(Error::Limit("metadata"));
        }
        let mut name = files.bytes(0, at + 4, length.into(), 1024)?;
        name.iter_mut().for_each(|b| *b ^= step(&mut key) as u8);
        at += 4 + u64::from(length);
        let size = Fields::new(&files.bytes(0, at, 4, 4)?).u32()? ^ step(&mut key);
        files.range(0, at + 4, size.into())?;
        out.push(rgss_entry(&name, at + 4, size, key));
        at += 4 + u64::from(size);
    }
    Ok(("RPG Maker RGSSAD version 1".into(), out, Vec::new()))
}

/// RPG Maker VX Ace: a table, masked with a value from the header.
fn rgss3(files: &Files, limits: &Limits) -> Result<Opened> {
    let len = (files.len(0) - 8).min(limits.metadata as u64);
    let data = files.bytes(0, 8, len, limits.metadata)?;
    let mut fields = Fields::new(&data);
    let key = fields.u32()?.wrapping_mul(9).wrapping_add(3);
    let mut out = Vec::new();
    loop {
        let at = fields.u32()? ^ key;
        if at == 0 {
            break;
        }
        let (size, own, length) = (
            fields.u32()? ^ key,
            fields.u32()? ^ key,
            fields.u32()? ^ key,
        );
        let mut name = fields.take(length as usize)?.to_vec();
        for (i, byte) in name.iter_mut().enumerate() {
            *byte ^= key.to_le_bytes()[i % 4];
        }
        files.range(0, at.into(), size.into())?;
        out.push(rgss_entry(&name, at.into(), size, own));
    }
    Ok(("RPG Maker RGSSAD version 3".into(), out, Vec::new()))
}

fn rgss_entry(name: &[u8], at: u64, size: u32, key: u32) -> Entry {
    let mut entry = Entry::plain(String::from_utf8_lossy(name), 0, at, size.into());
    entry.body = Body::Rgss {
        at,
        len: size.into(),
        key,
    };
    entry
}

/// XOR with a key that changes every four bytes. A stream, not seekable
/// cheaply: the key for byte n needs n / 4 steps.
pub struct RgssReader<R> {
    inner: R,
    key: u32,
    at: u64,
}

impl<R> RgssReader<R> {
    pub fn new(inner: R, key: u32) -> Self {
        Self { inner, key, at: 0 }
    }
}

impl<R: Read> Read for RgssReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buffer)?;
        for byte in &mut buffer[..n] {
            let i = (self.at % 4) as usize;
            *byte ^= self.key.to_le_bytes()[i];
            if i == 3 {
                step(&mut self.key);
            }
            self.at += 1;
        }
        Ok(n)
    }
}
