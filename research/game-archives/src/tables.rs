//! Formats whose index is a plain table: VP, PAK, WAD, BSP, SGA 2, Zanzarah
//! and Godot PCK. Layout sources are listed in docs/research/game-archives.md.

use crate::{Body, Check, Entry, Error, Fields, Files, Limits, Result, bad};

type Opened = (String, Vec<Entry>, Vec<String>);

pub fn open(files: &Files, head: &[u8], limits: &Limits) -> Result<Opened> {
    let entries = match head.get(..4).unwrap_or_default() {
        b"VPVP" => ("FreeSpace VP", vp(files, limits)?),
        b"PACK" => ("Quake PAK", fixed(files, limits, 64)?),
        b"WAD2" => ("Quake WAD2", wad(files, limits)?),
        b"WAD3" => ("GoldSrc WAD3", wad(files, limits)?),
        b"VBSP" => ("Source BSP", bsp(files, 8, 64, 16, limits)?),
        b"GDPC" => return godot(files, 0, files.len(0), limits),
        [0x1D | 0x1E, 0, 0, 0] => ("GoldSrc or Quake BSP", bsp(files, 4, 15, 8, limits)?),
        _ if head.starts_with(b"_ARCHIVE") => ("Relic SGA", sga(files, limits)?),
        [0, 0, 0, 0] => ("Zanzarah PAK", zanzarah(files, limits)?),
        _ => return embedded_godot(files, limits),
    };
    Ok((entries.0.into(), entries.1, Vec::new()))
}

/// id PAK: 12-byte header, then 64-byte rows of name, offset, size.
fn fixed(files: &Files, limits: &Limits, row: usize) -> Result<Vec<Entry>> {
    let header = files.bytes(0, 4, 8, 8)?;
    let mut fields = Fields::new(&header);
    let (at, len) = (fields.u32()? as u64, fields.u32()? as u64);
    if len % row as u64 != 0 {
        return bad("the directory is not a whole number of rows");
    }
    let table = files.bytes(0, at, len, limits.metadata)?;
    let mut fields = Fields::new(&table);
    let mut out = Vec::new();
    while fields.left() > 0 {
        let name = fields.fixed(row - 8)?;
        let (at, size) = (fields.u32()? as u64, fields.u32()? as u64);
        files.range(0, at, size)?;
        out.push(Entry::plain(name, 0, at, size));
    }
    Ok(out)
}

/// FreeSpace VP: rows of 44 bytes; size 0 opens a folder and ".." closes it.
fn vp(files: &Files, limits: &Limits) -> Result<Vec<Entry>> {
    let header = files.bytes(0, 4, 12, 12)?;
    let mut fields = Fields::new(&header);
    let (version, at, count) = (fields.u32()?, fields.u32()? as u64, fields.u32()? as u64);
    if version != 2 {
        return Err(Error::Unsupported(format!("VP version {version}")));
    }
    let table = files.bytes(0, at, count * 44, limits.metadata)?;
    let mut fields = Fields::new(&table);
    let (mut folder, mut out): (Vec<String>, Vec<Entry>) = (Vec::new(), Vec::new());
    for _ in 0..count {
        let (at, size) = (fields.u32()? as u64, fields.u32()? as u64);
        let name = fields.fixed(32)?;
        fields.u32()?; // Unix time
        if name == ".." {
            if folder.pop().is_none() {
                return bad("the table closes a folder that is not open");
            }
        } else if size == 0 {
            if folder.len() == 64 {
                return Err(Error::Limit("folder depth"));
            }
            folder.push(name);
        } else {
            files.range(0, at, size)?;
            folder.push(name);
            out.push(Entry::plain(folder.join("/"), 0, at, size));
            folder.pop();
        }
    }
    Ok(out)
}

/// WAD2 and WAD3. Lumps keep their type: names have no extension.
fn wad(files: &Files, limits: &Limits) -> Result<Vec<Entry>> {
    let header = files.bytes(0, 4, 8, 8)?;
    let mut fields = Fields::new(&header);
    let (count, at) = (fields.u32()? as u64, fields.u32()? as u64);
    let table = files.bytes(0, at, count * 32, limits.metadata)?;
    let mut fields = Fields::new(&table);
    let mut out = Vec::new();
    for _ in 0..count {
        let (at, stored, size) = (
            fields.u32()? as u64,
            fields.u32()? as u64,
            fields.u32()? as u64,
        );
        let flags = fields.take(4)?;
        let mut entry = Entry::plain(
            format!("{}.{:02x}.lmp", fields.fixed(16)?, flags[0]),
            0,
            at,
            size,
        );
        files.range(0, at, stored)?;
        if flags[1] != 0 {
            entry.body = Body::Refused("a compressed WAD lump");
        }
        out.push(entry);
    }
    Ok(out)
}

/// Quake, GoldSrc and Source maps: a fixed array of lumps. Lump 40 of a
/// Source map is a ZIP, which ArcForge opens as a nested archive.
fn bsp(files: &Files, at: u64, count: usize, row: usize, limits: &Limits) -> Result<Vec<Entry>> {
    let table = files.bytes(0, at, (count * row) as u64, limits.metadata)?;
    let mut fields = Fields::new(&table);
    let mut out = Vec::new();
    for lump in 0..count {
        let (at, size) = (fields.u32()? as u64, fields.u32()? as u64);
        fields.take(row - 8)?;
        files.range(0, if size == 0 { 0 } else { at }, size)?;
        if size > 0 {
            let name = match (row, lump) {
                (_, 0) => "lump-00-entities.txt".into(),
                (16, 40) => "lump-40-pakfile.zip".into(),
                _ => format!("lump-{lump:02}.bin"),
            };
            out.push(Entry::plain(name, 0, at, size));
        }
    }
    Ok(out)
}

/// Zanzarah: the size counts markers, 0x101 before and (mostly) 0x202 after.
/// The trailing marker is dropped only when every block of the file has it.
fn zanzarah(files: &Files, limits: &Limits) -> Result<Vec<Entry>> {
    let count = Fields::new(&files.bytes(0, 4, 4, 4)?).u32()? as usize;
    // The table has no stored size. A row is 12 bytes and a name at least.
    if count == 0 || count > limits.entries || count as u64 * 13 > files.len(0) {
        return Err(Error::Unknown);
    }
    let max = (files.len(0) - 8).min(limits.metadata as u64);
    let table = files.bytes(0, 8, max, limits.metadata)?;
    let mut fields = Fields::new(&table);
    let mut rows = Vec::new();
    for _ in 0..count {
        let length = fields.u32()? as usize;
        if length == 0 || length > 1024 {
            return Err(Error::Unknown);
        }
        rows.push((
            fields.fixed(length)?,
            fields.u32()? as u64,
            fields.u32()? as u64,
        ));
    }
    let base = 8 + fields.at as u64;
    let mut framed = true;
    for (_, at, size) in &rows {
        files.range(0, base + at, *size)?;
        framed &= *size >= 8
            && files.bytes(0, base + at, 4, 4)? == 0x101_u32.to_le_bytes()
            && files.bytes(0, base + at + size - 4, 4, 4)? == 0x202_u32.to_le_bytes();
    }
    let trim = if framed { 8 } else { 4 };
    if rows.iter().any(|row| row.2 < trim) {
        return bad("a block is smaller than its marker");
    }
    Ok(rows
        .into_iter()
        .map(|(name, at, size)| Entry::plain(name, 0, base + at + 4, size - trim))
        .collect())
}

/// Relic SGA 2 (Homeworld 2, Dawn of War). Later versions change the widths.
fn sga(files: &Files, limits: &Limits) -> Result<Vec<Entry>> {
    let header = files.bytes(0, 8, 172, 172)?;
    let mut fields = Fields::new(&header);
    let version = (fields.u16()?, fields.u16()?);
    if version != (2, 0) {
        return Err(Error::Unsupported(format!(
            "SGA version {}.{}",
            version.0, version.1
        )));
    }
    fields.take(16 + 128 + 16)?; // MD5, UTF-16 title, MD5
    let (toc_len, data) = (fields.u32()? as u64, fields.u32()? as u64);
    let toc = files.bytes(0, 180, toc_len, limits.metadata)?;
    let mut fields = Fields::new(&toc);
    let mut section = || Ok::<_, Error>((fields.u32()? as usize, fields.u16()? as usize));
    let (_, folders, rows, names) = (section()?, section()?, section()?, section()?);
    let part = |at: usize| {
        toc.get(at..)
            .map(Fields::new)
            .ok_or(Error::Malformed("a section is outside the header".into()))
    };
    let name = |at: u32| part(names.0.saturating_add(at as usize))?.text();
    let mut owner = vec![String::new(); rows.1];
    let mut fields = part(folders.0)?;
    for _ in 0..folders.1 {
        let path = name(fields.u32()?)?;
        fields.take(4)?; // child folders: the names already hold full paths
        let (first, last) = (fields.u16()? as usize, fields.u16()? as usize);
        owner
            .get_mut(first..last)
            .ok_or(Error::Malformed(
                "a folder lists files that do not exist".into(),
            ))?
            .fill(path);
    }
    let mut fields = part(rows.0)?;
    let mut out = Vec::new();
    for folder in &owner {
        let path = format!("{folder}/{}", name(fields.u32()?)?);
        let (kind, at) = (fields.u32()?, data + fields.u32()? as u64);
        let (stored, size) = (fields.u32()? as u64, fields.u32()? as u64);
        files.range(0, at, stored)?;
        let mut entry = Entry::plain(path, 0, at, size);
        match kind {
            0 => {}
            0x10 | 0x20 => entry.body = Body::Zlib { at, len: stored },
            _ => entry.body = Body::Refused("an unknown SGA storage type"),
        }
        // A 264-byte record before the data ends with the CRC-32 of the file.
        if at >= data + 4 {
            entry.check = Check::Crc32(Fields::new(&files.bytes(0, at - 4, 4, 4)?).u32()?);
        }
        out.push(entry);
    }
    Ok(out)
}

/// Godot PCK versions 1 to 4, at `at`, not past `end`.
pub fn godot(files: &Files, at: u64, end: u64, limits: &Limits) -> Result<Opened> {
    let header = files.bytes(0, at, 104.min(end - at), 104)?;
    let mut fields = Fields::new(&header);
    fields.take(4)?;
    let version = fields.u32()?;
    let engine = (fields.u32()?, fields.u32()?, fields.u32()?);
    let (mut flags, mut base, mut directory) = (0, 0, at + 84);
    if version > 1 {
        flags = fields.u32()?;
        base = fields.u64()?;
        directory = at + 96;
        if version > 2 || flags & 2 != 0 {
            base = base
                .checked_add(at)
                .ok_or(Error::Malformed("the file base overflows".into()))?;
        }
        if version > 2 {
            directory = fields
                .u64()?
                .checked_add(at)
                .ok_or(Error::Malformed("the directory overflows".into()))?;
        }
    }
    let format = format!(
        "Godot PCK {version}, engine {}.{}.{}",
        engine.0, engine.1, engine.2
    );
    if !(1..=4).contains(&version) {
        return Err(Error::Unsupported(format));
    }
    if flags & 1 != 0 {
        return Err(Error::KeyNeeded(
            "the PCK directory is encrypted; the key is in the game's program",
        ));
    }
    if flags & 4 != 0 {
        return Err(Error::Unsupported(
            "a sparse PCK keeps its files outside the PCK".into(),
        ));
    }
    let len = end
        .checked_sub(directory)
        .ok_or(Error::Malformed("the directory is outside the file".into()))?;
    let table = files.bytes(
        0,
        directory,
        len.min(limits.metadata as u64),
        limits.metadata,
    )?;
    let mut fields = Fields::new(&table);
    let count = fields.u32()?;
    let mut out = Vec::new();
    for _ in 0..count {
        let length = fields.u32()? as usize;
        let name = fields.fixed(length)?;
        let (at, size) = (fields.u64()?, fields.u64()?);
        let sum: [u8; 16] = fields.take(16)?.try_into().expect("16 bytes");
        let flags = if version > 1 { fields.u32()? } else { 0 };
        let at = base
            .checked_add(at)
            .ok_or(Error::Malformed("an offset overflows".into()))?;
        let mut entry = Entry::plain(name.trim_start_matches("res://"), 0, at, size);
        entry.check = if sum == [0; 16] {
            Check::None
        } else {
            Check::Md5(sum)
        };
        match flags {
            0 => drop(files.range(0, at, size)?),
            1 => {
                entry.body =
                    Body::KeyNeeded("the file is encrypted; the key is in the game's program")
            }
            2 => entry.body = Body::Refused("a patch record that removes a file"),
            _ => entry.body = Body::Refused("a patch record that changes a file"),
        }
        out.push(entry);
    }
    Ok((format, out, Vec::new()))
}

/// An exported game: the PCK, its length, then the magic again at the end.
fn embedded_godot(files: &Files, limits: &Limits) -> Result<Opened> {
    let end = files.len(0);
    if end < 12 + 88 {
        return Err(Error::Unknown);
    }
    let tail = files.bytes(0, end - 12, 12, 12)?;
    let mut fields = Fields::new(&tail);
    let size = fields.u64()?;
    if &tail[8..] != b"GDPC" || size > end - 12 || files.bytes(0, end - 12 - size, 4, 4)? != b"GDPC"
    {
        return Err(Error::Unknown);
    }
    let (format, entries, notes) = godot(files, end - 12 - size, end - 12, limits)?;
    Ok((format + ", embedded", entries, notes))
}
