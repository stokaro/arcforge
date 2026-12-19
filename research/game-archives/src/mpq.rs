//! Blizzard MPQ (MoPaQ) versions 1 to 4, through the classic hash and block
//! tables. The archive stores hashes of names; names come from `(listfile)`
//! when there is one. An entry without a name is still listed and, unless it
//! is encrypted with a key made from the name, extracted.

use std::collections::HashMap;
use std::io::Read;
use std::sync::LazyLock;

use crate::{Body, Check, Entry, Error, Fields, Files, Limits, Result, bad};

const IMPLODE: u32 = 0x100;
const COMPRESS: u32 = 0x200;
const ENCRYPTED: u32 = 0x1_0000;
const FIX_KEY: u32 = 0x2_0000;
const PATCH: u32 = 0x10_0000;
const SINGLE_UNIT: u32 = 0x100_0000;
const DELETED: u32 = 0x200_0000;
const SECTOR_CRC: u32 = 0x400_0000;
const EXISTS: u32 = 0x8000_0000;

#[derive(Clone, Copy, Debug)]
pub struct Block {
    at: u64,
    stored: u64,
    size: u64,
    flags: u32,
    sector: u32,
    key: u32,
}

/// The header is at a multiple of 512. A Warcraft III map has 512 bytes
/// before it; a StarCraft II replay starts with a user data header.
pub fn find(files: &Files) -> Result<Option<u64>> {
    for at in (0..files.len(0).saturating_sub(32).min(1 << 20)).step_by(512) {
        let head = files.bytes(0, at, 16, 16)?;
        match &head[..4] {
            b"MPQ\x1A" => return Ok(Some(at)),
            b"MPQ\x1B" => {
                let at = at + Fields::new(&head[8..]).u32()? as u64;
                let found = files.bytes(0, at, 4, 4)? == b"MPQ\x1A";
                return if found {
                    Ok(Some(at))
                } else {
                    bad("the user data header leads nowhere")
                };
            }
            _ => {}
        }
    }
    Ok(None)
}

pub fn open(
    files: &Files,
    base: u64,
    limits: &Limits,
) -> Result<(String, Vec<Entry>, Vec<String>)> {
    let header = files.bytes(0, base, (files.len(0) - base).min(208), 208)?;
    let mut fields = Fields::new(&header);
    fields.take(12)?; // magic, header size, 32-bit archive size
    let (version, shift) = (fields.u16()?, fields.u16()?);
    let (mut hash_at, mut block_at) = (fields.u32()? as u64, fields.u32()? as u64);
    let (hashes, blocks) = (fields.u32()? as u64, fields.u32()? as u64);
    let mut high_at = 0;
    if version >= 1 {
        high_at = fields.u64()?;
        hash_at |= u64::from(fields.u16()?) << 32;
        block_at |= u64::from(fields.u16()?) << 32;
    }
    if version >= 3 {
        fields.take(24)?; // 64-bit archive size, BET and HET positions
        if (fields.u64()?, fields.u64()?) != (hashes * 16, blocks * 16) {
            return Err(Error::Unsupported(
                "an MPQ 4 with packed hash or block tables".into(),
            ));
        }
    }
    let format = format!("MPQ version {}", version + 1);
    if version > 3 || shift > 15 {
        return Err(Error::Unsupported(format));
    }
    if hashes == 0 {
        return Err(Error::Unsupported(
            "an MPQ with HET and BET tables only".into(),
        ));
    }
    let table = |at: u64, count: u64, name: &str| -> Result<Vec<u8>> {
        let mut data = files.bytes(0, base + at, count * 16, limits.metadata)?;
        decrypt(&mut data, hash(name.as_bytes(), 3));
        Ok(data)
    };
    let hash_table = table(hash_at, hashes, "(hash table)")?;
    let block_table = table(block_at, blocks, "(block table)")?;
    let high = if high_at == 0 {
        Vec::new()
    } else {
        files.bytes(0, base + high_at, blocks * 2, limits.metadata)?
    };

    let mut found = Vec::new();
    let mut fields = Fields::new(&block_table);
    for index in 0..blocks as usize {
        let (at, stored, size, flags) =
            (fields.u32()?, fields.u32()?, fields.u32()?, fields.u32()?);
        let top = high
            .get(index * 2..index * 2 + 2)
            .map_or(0, |b| u64::from(u16::from_le_bytes([b[0], b[1]])));
        let at = base + (top << 32 | u64::from(at));
        found.push(Block {
            at,
            stored: stored.into(),
            size: size.into(),
            flags,
            sector: 512 << shift,
            key: 0,
        });
    }
    // Two 32-bit name hashes and a locale lead to a block.
    let mut names: HashMap<(u32, u32), Vec<(u16, usize)>> = HashMap::new();
    let mut fields = Fields::new(&hash_table);
    for _ in 0..hashes {
        let (a, b, locale, _, block) = (
            fields.u32()?,
            fields.u32()?,
            fields.u16()?,
            fields.u16()?,
            fields.u32()?,
        );
        if (block as usize) < found.len() {
            names
                .entry((a, b))
                .or_default()
                .push((locale, block as usize));
        }
    }
    let lookup = |name: &str| {
        names
            .get(&(hash(name.as_bytes(), 1), hash(name.as_bytes(), 2)))
            .cloned()
            .unwrap_or_default()
    };

    let mut known = vec![
        "(listfile)".to_owned(),
        "(attributes)".into(),
        "(signature)".into(),
    ];
    let mut notes = Vec::new();
    let list = lookup("(listfile)")
        .first()
        .map(|found_at| with_key(found[found_at.1], "(listfile)", base));
    match list {
        Some(block) if block.size <= limits.metadata as u64 => {
            let mut text = Vec::new();
            extract(files, &block, limits, &mut |data| {
                text.extend_from_slice(data);
                Ok(())
            })?;
            known.extend(
                String::from_utf8_lossy(&text)
                    .split(['\r', '\n', ';'])
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned),
            );
        }
        Some(_) => return Err(Error::Limit("metadata")),
        None => notes.push("no (listfile): the names are not in the archive".into()),
    }
    let mut named: Vec<Option<String>> = vec![None; found.len()];
    for name in known {
        for (locale, index) in lookup(&name) {
            named[index] = Some(if locale == 0 {
                name.clone()
            } else {
                format!("{name} [locale {locale:04x}]")
            });
            found[index] = with_key(found[index], &name, base);
        }
    }
    let mut out = Vec::new();
    for (block, name) in found.into_iter().zip(named) {
        if block.flags & EXISTS == 0 || block.flags & DELETED != 0 {
            continue;
        }
        files.range(0, block.at, block.stored)?;
        let body = if block.flags & PATCH != 0 {
            Body::Refused("a patch to a file in another archive")
        } else if name.is_none() && block.flags & ENCRYPTED != 0 && block.size > 0 {
            Body::KeyNeeded("the key is made from the name, and the name is not in the archive")
        } else {
            Body::Mpq(block)
        };
        out.push(Entry {
            name,
            size: Some(block.size),
            check: Check::None,
            body,
        });
    }
    let unknown = out.iter().filter(|e| e.name.is_none()).count();
    if unknown > 0 {
        notes.push(format!(
            "{unknown} of {} entries have no known name",
            out.len()
        ));
    }
    Ok((format, out, notes))
}

fn with_key(mut block: Block, name: &str, base: u64) -> Block {
    let last = name.rsplit(['\\', '/']).next().unwrap_or(name);
    block.key = hash(last.as_bytes(), 3);
    if block.flags & FIX_KEY != 0 {
        block.key = block.key.wrapping_add((block.at - base) as u32) ^ block.size as u32;
    }
    block
}

pub fn extract(
    files: &Files,
    block: &Block,
    limits: &Limits,
    put: &mut dyn FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let crypt = block.flags & ENCRYPTED != 0;
    let packed = block.flags & (COMPRESS | IMPLODE) != 0;
    let unit = if block.flags & SINGLE_UNIT != 0 {
        block.size
    } else {
        block.sector.into()
    };
    if unit > limits.block as u64 {
        return Err(Error::Limit("MPQ sector"));
    }
    let count = if block.size == 0 {
        0
    } else {
        block.size.div_ceil(unit)
    };
    // Packed files with sectors start with the offset of each, and one more.
    let offsets: Vec<u64> = if packed && block.flags & SINGLE_UNIT == 0 {
        let extra = u64::from(block.flags & SECTOR_CRC != 0);
        let mut table = files.bytes(0, block.at, (count + 1 + extra) * 4, limits.metadata)?;
        if crypt {
            decrypt(&mut table, block.key.wrapping_sub(1));
        }
        table
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b).into())
            .collect()
    } else {
        (0..=count)
            .map(|i| {
                if packed {
                    i * block.stored
                } else {
                    (i * unit).min(block.size)
                }
            })
            .collect()
    };
    for index in 0..count {
        let (from, to) = (offsets[index as usize], offsets[index as usize + 1]);
        let want = unit.min(block.size - index * unit) as usize;
        let inside = from <= to && to <= block.stored && to - from <= want as u64;
        if !inside {
            return bad("a sector is outside its file, or longer than its data");
        }
        let mut data = files.bytes(0, block.at + from, to - from, limits.block)?;
        if crypt {
            decrypt(&mut data, block.key.wrapping_add(index as u32));
        }
        if data.len() < want {
            if block.flags & IMPLODE != 0 {
                return Err(Error::Unsupported(
                    "PKWARE implode without a codec byte".into(),
                ));
            }
            data = unpack(&data, want)?;
        }
        put(&data)?;
    }
    Ok(())
}

/// The first byte is a set of codecs, undone from the last one applied.
fn unpack(data: &[u8], want: usize) -> Result<Vec<u8>> {
    let Some((&codecs, rest)) = data.split_first() else {
        return bad("a packed sector is empty");
    };
    if codecs == 0x12 || codecs & !0x32 != 0 {
        return Err(Error::Unsupported(format!("MPQ codec 0x{codecs:02x}")));
    }
    let mut data = rest.to_vec();
    if codecs & 0x10 != 0 {
        data = bounded(bzip2::read::BzDecoder::new(&data[..]), want)?;
    }
    if codecs & 0x02 != 0 {
        data = bounded(flate2::read::ZlibDecoder::new(&data[..]), want)?;
    }
    if codecs & 0x20 != 0 {
        data = sparse(&data, want)?;
    }
    if data.len() != want {
        return bad("a sector does not unpack to its size");
    }
    Ok(data)
}

/// A sparse sector may pass through zlib longer than its final size.
fn bounded(reader: impl Read, want: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let max = want as u64 * 2 + 64;
    reader.take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return bad("a sector unpacks to more than its size");
    }
    Ok(out)
}

/// Runs: a set high bit copies n + 1 bytes, a clear one writes n + 3 zeros.
fn sparse(data: &[u8], want: usize) -> Result<Vec<u8>> {
    let mut fields = Fields::new(data);
    if fields.be32()? as usize != want {
        return bad("a sparse sector has another size");
    }
    let mut out = Vec::with_capacity(want);
    while out.len() < want {
        let control = fields.take(1)?[0];
        let n = usize::from(control & 0x7F);
        if control & 0x80 != 0 {
            out.extend_from_slice(fields.take(n + 1)?);
        } else {
            out.resize((out.len() + n + 3).min(want), 0);
        }
    }
    Ok(out)
}

static TABLE: LazyLock<[u32; 0x500]> = LazyLock::new(|| {
    let (mut table, mut seed) = ([0; 0x500], 0x0010_0001_u32);
    let mut next = || {
        seed = (seed * 125 + 3) % 0x002A_AAAB;
        seed & 0xFFFF
    };
    for i in 0..0x100 {
        for j in 0..5 {
            table[i + j * 0x100] = next() << 16 | next();
        }
    }
    table
});

/// kind: 0 for the slot, 1 and 2 for the name check, 3 for a key.
fn hash(name: &[u8], kind: u32) -> u32 {
    let (mut a, mut b) = (0x7FED_7FED_u32, 0xEEEE_EEEE_u32);
    for &c in name {
        let c = u32::from(if c == b'/' {
            b'\\'
        } else {
            c.to_ascii_uppercase()
        });
        a = TABLE[(kind * 0x100 + c) as usize] ^ a.wrapping_add(b);
        b = c
            .wrapping_add(a)
            .wrapping_add(b)
            .wrapping_add(b << 5)
            .wrapping_add(3);
    }
    a
}

fn decrypt(data: &mut [u8], mut key: u32) {
    let mut seed = 0xEEEE_EEEE_u32;
    for word in data.as_chunks_mut::<4>().0 {
        seed = seed.wrapping_add(TABLE[0x400 + (key & 0xFF) as usize]);
        let plain = u32::from_le_bytes(*word) ^ key.wrapping_add(seed);
        key = (!key << 21).wrapping_add(0x1111_1111) | key >> 11;
        seed = plain
            .wrapping_add(seed)
            .wrapping_add(seed << 5)
            .wrapping_add(3);
        *word = plain.to_le_bytes();
    }
}
