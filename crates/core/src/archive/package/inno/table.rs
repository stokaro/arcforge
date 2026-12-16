//! The Unicode 6.0.0 header. Variable-width strings precede each
//! fixed-width record. Counted fields are never native pointer sizes.
use super::super::model::{Item, Kind};
use super::chunks::Codec;
use super::{ArchiveError, Opening, bad, poll, u32_at, unsupported};

pub(super) struct Table {
    pub app: String,
    pub version: String,
    pub codec: Codec,
    pub locations: u32,
    pub files: Vec<(Item, u32)>,
}

struct Cursor<'a> {
    remaining: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ArchiveError> {
        self.remaining
            .split_off(..n)
            .ok_or_else(|| bad("short table record"))
    }
    fn count(&mut self) -> Result<u32, ArchiveError> {
        Ok(u32_at(self.take(4)?, 0))
    }
    fn blob(&mut self) -> Result<&'a [u8], ArchiveError> {
        let len = self.count()? as usize;
        self.take(len)
    }
    fn skip(&mut self, n: usize) -> Result<(), ArchiveError> {
        for _ in 0..n {
            self.blob()?;
        }
        Ok(())
    }
}

fn text(bytes: &[u8]) -> Result<String, ArchiveError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(bad("odd UTF-16 string length"));
    }
    let words = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_le_bytes([p[0], p[1]]));
    let value = char::decode_utf16(words)
        .collect::<Result<String, _>>()
        .map_err(|_| bad("invalid UTF-16"))?;
    if value.contains('\0') {
        return Err(bad("null in a string"));
    }
    Ok(value)
}

fn name(dest: &[u8]) -> Result<Vec<u8>, ArchiveError> {
    let value = text(dest)?;
    let relative = value
        .strip_prefix(r"{app}\")
        .ok_or_else(|| unsupported("destination outside the application folder"))?;
    if relative.contains(['{', '}']) {
        return Err(unsupported("computed file name"));
    }
    if relative.contains([':', '/']) || relative.split('\\').any(|p| matches!(p, "" | "." | "..")) {
        return Err(bad("invalid relative file name"));
    }
    Ok(relative.replace('\\', "/").into_bytes())
}

pub(super) fn parse(opening: &Opening<'_>, bytes: &[u8]) -> Result<Table, ArchiveError> {
    let mut cursor = Cursor { remaining: bytes };
    let app = text(cursor.blob()?)?;
    cursor.skip(8)?;
    let version = text(cursor.blob()?)?;
    cursor.skip(23)?;
    if !cursor.blob()?.is_empty() {
        return Err(unsupported("compiled script"));
    }

    let fields = cursor.take(167)?;
    if fields[165] & 16 != 0 {
        return Err(unsupported("encrypted payload"));
    }
    if fields[162] & 4 != 0 {
        return Err(unsupported("password-protected setup"));
    }
    let codec = Codec::from_id(fields[148])?;
    if (2..7).chain(9..16).any(|i| u32_at(fields, i * 4) != 0) {
        return Err(unsupported("additional setup sections"));
    }
    let file_count = u32_at(fields, 28);
    let locations = u32_at(fields, 32);
    if locations == 0 || locations > file_count {
        return Err(bad("inconsistent file location count"));
    }
    opening.count_members(u64::from(file_count))?;
    for (count, words, width) in [(u32_at(fields, 0), 10, 21), (u32_at(fields, 4), 2, 4)] {
        for _ in 0..count {
            poll(opening)?;
            cursor.skip(words)?;
            cursor.take(width)?;
        }
    }

    let mut files = Vec::new();
    for _ in 0..file_count {
        poll(opening)?;
        let offset = (bytes.len() - cursor.remaining.len()) as u64;
        if !cursor.blob()?.is_empty() {
            return Err(unsupported("external file reference"));
        }
        let dest = name(cursor.blob()?)?;
        opening.charge(dest.len() as u64)?;
        for _ in 0..8 {
            if !cursor.blob()?.is_empty() {
                return Err(unsupported("file with setup conditions or actions"));
            }
        }
        let fixed = cursor.take(43)?;
        if fixed[42] != 0 || u32_at(fixed, 38) & (1 << 19) != 0 {
            return Err(unsupported("non-file setup action"));
        }
        let index = u32_at(fixed, 20);
        if index >= locations {
            return Err(bad("invalid file location"));
        }
        let mut item = Item::new(dest, Kind::File);
        item.utf8 = true;
        item.offset = offset;
        item.facts
            .push(("Setup folder", "Application folder".into()));
        files.push((item, index));
    }

    // Skip only the documented artwork and optional decompressor slots.
    // These are host-opaque bytes and are never loaded as libraries.
    for _ in 0..2 {
        for _ in 0..cursor.count()? {
            poll(opening)?;
            cursor.blob()?;
        }
    }
    if matches!(codec, Codec::Zip | Codec::Bzip) {
        cursor.blob()?;
    }
    if !cursor.remaining.is_empty() {
        return Err(unsupported("additional table data"));
    }
    Ok(Table {
        app,
        version,
        codec,
        locations,
        files,
    })
}
