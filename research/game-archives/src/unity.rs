//! Unity asset bundles: UnityFS versions 6 to 9, the older UnityRaw and
//! UnityWeb, and the plain UnityWebData that web builds put around a bundle. Entries are the bundle's files (serialized files, .resS, .resource) as
//! stored. Taking textures or sounds out of them is a different operation.

use std::io::Read;

use crate::{Body, Check, Entry, Error, Fields, Files, Limits, Result, bad};

struct Block {
    at: u64,
    stored: u64,
    /// Where the block starts in the joined data, and its size there.
    from: u64,
    size: u64,
    codec: u16,
    /// LZMA properties and the stream's own length come before the data.
    sized: bool,
}

pub struct Blocks {
    blocks: Vec<Block>,
    total: u64,
}

type Opened = (String, Vec<Entry>, Vec<String>, Option<Blocks>);

pub fn open(files: &Files, limits: &Limits) -> Result<Opened> {
    let head = files.bytes(0, 0, files.len(0).min(512), 512)?;
    let mut fields = Fields::new(&head);
    let magic = fields.text()?;
    if magic == "UnityWebData1.0" {
        return web_data(files, fields.at as u64, limits);
    }
    let version = fields.be32()?;
    let (_player, engine) = (fields.text()?, fields.text()?);
    let format = format!("Unity {magic} {version}, engine {engine}");
    match (magic.as_str(), version) {
        ("UnityFS", 6..=9) => {}
        ("UnityRaw" | "UnityWeb", 1..=3) => {
            return old(files, fields, magic == "UnityWeb", version, format, limits);
        }
        _ => return Err(Error::Unsupported(format)),
    }
    let length = fields.be64()?;
    let (packed, size, flags) = (fields.be32()? as u64, fields.be32()? as u64, fields.be32()?);
    let mut at = fields.at as u64;
    if version >= 7 {
        at = at.next_multiple_of(16);
    }
    if length != files.len(0) {
        return bad("the bundle's length is not the file's");
    }
    // 0x80: the block list is at the end. 0x200: the data starts aligned.
    let (info_at, mut data) = if flags & 0x80 != 0 {
        (
            length
                .checked_sub(packed)
                .ok_or(Error::Malformed("the block list is outside".into()))?,
            at,
        )
    } else {
        (at, at + packed)
    };
    if flags & 0x200 != 0 {
        data = data.next_multiple_of(16);
    }
    if size > limits.metadata as u64 {
        return Err(Error::Limit("metadata"));
    }
    let info = Block {
        at: info_at,
        stored: packed,
        from: 0,
        size,
        codec: (flags & 0x3F) as u16,
        sized: false,
    };
    let mut raw = Vec::new();
    info.decode(files, limits, &mut |piece| {
        raw.extend_from_slice(piece);
        Ok(true)
    })?;
    let mut fields = Fields::new(&raw);
    fields.take(16)?; // hash, zero in practice
    let (mut blocks, mut from, mut packed_so_far) = (Vec::new(), 0_u64, 0_u64);
    for _ in 0..fields.be32()? {
        let (size, stored) = (fields.be32()? as u64, fields.be32()? as u64);
        let codec = fields.be16()?;
        if codec & 0x100 != 0 {
            return Err(Error::KeyNeeded("the bundle uses Unity China encryption"));
        }
        // Version 9 leaves padding between blocks and says where each starts.
        let at = match version {
            9 => data
                .checked_add(fields.be64()?)
                .ok_or(Error::Malformed("a block offset overflows".into()))?,
            _ => data + packed_so_far,
        };
        files.range(0, at, stored)?;
        packed_so_far += stored;
        blocks.push(Block {
            at,
            stored,
            from,
            size,
            codec: codec & 0x3F,
            sized: false,
        });
        from += size;
    }
    let mut out = Vec::new();
    for _ in 0..fields.be32()? {
        let (at, size) = (fields.be64()?, fields.be64()?);
        fields.be32()?; // 4: a serialized file
        out.push(entry(fields.text()?, at, size, from)?);
    }
    Ok((
        format,
        out,
        Vec::new(),
        Some(Blocks {
            blocks,
            total: from,
        }),
    ))
}

/// Little-endian, unlike the rest: the table's end, then offset, size, name.
fn web_data(files: &Files, at: u64, limits: &Limits) -> Result<Opened> {
    let end = Fields::new(&files.bytes(0, at, 4, 4)?).u32()? as u64;
    let Some(len) = end.checked_sub(at + 4) else {
        return bad("the table ends before it starts");
    };
    let table = files.bytes(0, at + 4, len, limits.metadata)?;
    let mut fields = Fields::new(&table);
    let mut out = Vec::new();
    while fields.left() > 0 {
        let (at, size, length) = (fields.u32()?.into(), fields.u32()?.into(), fields.u32()?);
        files.range(0, at, size)?;
        let name = String::from_utf8_lossy(fields.take(length as usize)?);
        out.push(Entry::plain(name, 0, at, size));
    }
    Ok(("Unity UnityWebData1.0".into(), out, Vec::new(), None))
}

fn entry(name: String, at: u64, size: u64, total: u64) -> Result<Entry> {
    if at.checked_add(size).is_none_or(|end| end > total) {
        return bad("a file is outside the bundle's data");
    }
    Ok(Entry {
        name: Some(name),
        size: Some(size),
        check: Check::None,
        body: Body::Unity { at, len: size },
    })
}

/// One level of data: plain for UnityRaw, one LZMA stream for UnityWeb.
fn old(
    files: &Files,
    mut fields: Fields<'_>,
    web: bool,
    version: u32,
    format: String,
    limits: &Limits,
) -> Result<Opened> {
    fields.be32()?;
    let header = fields.be32()? as u64;
    fields.be32()?;
    let levels = fields.be32()?;
    if levels != 1 {
        return Err(Error::Unsupported(format!(
            "{format} with {levels} levels, version {version}"
        )));
    }
    let (stored, size) = (fields.be32()? as u64, fields.be32()? as u64);
    files.range(0, header, stored)?;
    let block = Block {
        at: header,
        stored,
        from: 0,
        size,
        codec: web.into(),
        sized: web,
    };
    let blocks = Blocks {
        blocks: vec![block],
        total: size,
    };
    let mut list = Vec::new();
    blocks.read(files, 0, size.min(64 << 10), limits, &mut |data| {
        list.extend_from_slice(data);
        Ok(())
    })?;
    let mut fields = Fields::new(&list);
    let mut out = Vec::new();
    for _ in 0..fields.be32()? {
        let name = fields.text()?;
        out.push(entry(
            name,
            fields.be32()?.into(),
            fields.be32()?.into(),
            size,
        )?);
    }
    Ok((format, out, Vec::new(), Some(blocks)))
}

impl Blocks {
    /// Decodes only the blocks that hold the range, and stops after it.
    pub fn read(
        &self,
        files: &Files,
        at: u64,
        len: u64,
        limits: &Limits,
        put: &mut dyn FnMut(&[u8]) -> Result<()>,
    ) -> Result<()> {
        let end = at.checked_add(len).filter(|end| *end <= self.total);
        let Some(end) = end else {
            return bad("the range is outside the bundle's data");
        };
        for block in self
            .blocks
            .iter()
            .filter(|b| b.from < end && b.from + b.size > at)
        {
            let mut here = block.from;
            block.decode(files, limits, &mut |piece| {
                let from = at.saturating_sub(here).min(piece.len() as u64) as usize;
                let to = (end - here).min(piece.len() as u64) as usize;
                here += piece.len() as u64;
                if from < to {
                    put(&piece[from..to])?;
                }
                Ok(here < end)
            })?;
        }
        Ok(())
    }
}

impl Block {
    /// Gives the decoded bytes in pieces until `put` returns false.
    fn decode(
        &self,
        files: &Files,
        limits: &Limits,
        put: &mut dyn FnMut(&[u8]) -> Result<bool>,
    ) -> Result<()> {
        let mut input = files.range(0, self.at, self.stored)?;
        let mut reader: Box<dyn Read> = match self.codec {
            0 => Box::new(input),
            1 => {
                let mut head = [0; 13];
                let n = if self.sized { 13 } else { 5 };
                input.read_exact(&mut head[..n])?;
                let dictionary = u32::from_le_bytes(head[1..5].try_into().expect("4 bytes"));
                // A bundle may ask for a dictionary larger than its data.
                let window = u64::from(dictionary).min(self.size.max(4096));
                if window > limits.block as u64 * 8 {
                    return Err(Error::Limit("LZMA dictionary"));
                }
                Box::new(lzma_rust2::LzmaReader::new_with_props(
                    input,
                    self.size,
                    head[0],
                    window as u32,
                    None,
                )?)
            }
            2 | 3 => {
                if self.size > limits.block as u64 || self.stored > limits.block as u64 {
                    return Err(Error::Limit("LZ4 block"));
                }
                let (mut packed, mut out) = (Vec::new(), vec![0; self.size as usize]);
                input.read_to_end(&mut packed)?;
                let n = lz4_flex::block::decompress_into(&packed, &mut out)
                    .map_err(|e| Error::Malformed(format!("LZ4: {e}")))?;
                if n != out.len() {
                    return bad("a block is shorter than it says");
                }
                put(&out)?;
                return Ok(());
            }
            codec => return Err(Error::Unsupported(format!("bundle codec {codec}"))),
        };
        let (mut left, mut buffer) = (self.size, vec![0; 64 << 10]);
        while left > 0 {
            let want = left.min(buffer.len() as u64) as usize;
            let n = reader.read(&mut buffer[..want])?;
            if n == 0 {
                return bad("a block is shorter than it says");
            }
            left -= n as u64;
            if !put(&buffer[..n])? {
                break;
            }
        }
        Ok(())
    }
}
