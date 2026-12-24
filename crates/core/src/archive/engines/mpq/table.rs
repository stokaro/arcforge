//! The header of an MPQ, the hash table and the block table.

use md5::{Digest as _, Md5};

use super::crypt::{Cipher, Purpose, hash};
use super::{Opening, codec, invalid, unsupported};
use crate::archive::ArchiveError;
use crate::archive::engines::Fields;
use crate::archive::provider::BudgetReader;

pub(in crate::archive::engines) const SIGNATURE: &[u8; 4] = b"MPQ\x1A";
/// A header with data of the game, which says where the MPQ is. Replays and
/// maps of StarCraft II start with it.
const USER_DATA: &[u8; 4] = b"MPQ\x1B";
/// The start of a map of Warcraft III, which has 512 bytes before the MPQ.
pub(in crate::archive::engines) const MAP: &[u8; 4] = b"HM3W";
pub(in crate::archive::engines) const MAP_HEADER: u64 = 512;

/// The size of a row in the hash table and in the block table.
const ROW: u64 = 16;
/// A sector of 16 MiB. The games use 4 KiB to 64 KiB.
const MAX_SHIFT: u16 = 15;

pub(in crate::archive::engines) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(SIGNATURE) || prefix.starts_with(USER_DATA)
}

/// A table of the archive.
#[derive(Clone, Copy, Debug, Default)]
struct Table {
    /// Where it is in the source, and its length there.
    at: u64,
    stored: u64,
    /// The length of its rows.
    size: u64,
    md5: Option<[u8; 16]>,
}

#[derive(Debug)]
pub(super) struct Header {
    /// Where the MPQ starts. Every offset counts from there.
    pub base: u64,
    pub version: u16,
    /// The size of a sector.
    pub sector: u32,
    hashes: Table,
    blocks: Table,
    /// The upper 16 bits of the offsets of the blocks.
    high: Option<u64>,
    /// Whether the archive has the later table HET.
    later: bool,
}

/// A row of the hash table.
#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
    /// Two hashes of the name.
    pub hashes: [u32; 2],
    pub language: u16,
    pub block: u32,
}

/// A row of the block table.
#[derive(Clone, Copy, Debug)]
pub(super) struct Block {
    /// Where the file is in the source.
    pub at: u64,
    pub stored: u32,
    pub size: u32,
    pub flags: u32,
}

impl Header {
    pub(super) fn read(reader: &mut BudgetReader) -> Result<Self, ArchiveError> {
        let end = reader.len();
        let (base, map) = Self::find(reader)?;
        let mut fields = Fields::new(reader, base, end, super::NAME)?;
        fields.skip(12)?;
        let (version, shift) = (fields.u16()?, fields.u16()?);
        let (hash_at, block_at) = (u64::from(fields.u32()?), u64::from(fields.u32()?));
        let (hash_rows, block_rows) = (u64::from(fields.u32()?), u64::from(fields.u32()?));
        // Warcraft III reads every map as version 1, whatever it says.
        let version = if map { 0 } else { version };
        if version > 3 {
            return Err(unsupported(format_args!(
                "version {} is not one of the versions 1 to 4 that ArcForge reads",
                u32::from(version) + 1
            )));
        }
        // The games look at the low byte only.
        let shift = if version == 0 { shift & 0xFF } else { shift };
        if shift > MAX_SHIFT {
            return Err(invalid(format_args!("sectors of 512 << {shift} bytes")));
        }
        let mut header = Self {
            base,
            version: version + 1,
            sector: 512 << shift,
            hashes: Table {
                at: hash_at,
                size: hash_rows * ROW,
                ..Table::default()
            },
            blocks: Table {
                at: block_at,
                size: block_rows * ROW,
                ..Table::default()
            },
            high: None,
            later: false,
        };
        let mut others = Vec::new();
        if version > 0 {
            header.high = Some(fields.u64()?).filter(|&at| at != 0);
            header.hashes.at |= u64::from(fields.u16()?) << 32;
            header.blocks.at |= u64::from(fields.u16()?) << 32;
            others.extend(header.high);
        }
        if version > 1 {
            // The size of the archive, and the two later tables.
            let [size, bet, het] = [fields.u64()?, fields.u64()?, fields.u64()?];
            header.later = het != 0;
            others.extend([size, bet, het]);
        }
        if version > 2 {
            header.hashes.stored = fields.u64()?;
            header.blocks.stored = fields.u64()?;
            fields.skip(3 * 8 + 4)?;
            let block_md5 = fields.array()?;
            let hash_md5 = fields.array()?;
            // MD5 values of zeros are not set.
            let known = |md5: [u8; 16]| Some(md5).filter(|md5| *md5 != [0; 16]);
            header.blocks.md5 = known(block_md5);
            header.hashes.md5 = known(hash_md5);
            fields.skip(3 * 16)?;
            let own = known(fields.array()?);
            drop(fields);
            let mut bytes = [0; 208 - 16];
            reader.read_at(base, &mut bytes)?;
            if own.is_some_and(|own| <[u8; 16]>::from(Md5::digest(bytes)) != own) {
                return Err(invalid("the MD5 of its header does not match"));
            }
        } else {
            drop(fields);
            // A compressed table is shorter than its rows and ends where the
            // next one starts. Version 1 has no compressed tables.
            let ends: Vec<u64> = others
                .into_iter()
                .chain([header.hashes.at, header.blocks.at, end - base])
                .collect();
            for table in [&mut header.hashes, &mut header.blocks] {
                table.stored = table.size;
                if version > 0
                    && let Some(next) = ends.iter().filter(|&&at| at > table.at).min()
                {
                    table.stored = table.stored.min(next - table.at);
                }
            }
        }
        for table in [&mut header.hashes, &mut header.blocks] {
            table.at = table
                .at
                .checked_add(base)
                .ok_or_else(|| invalid("a table lies outside the file"))?;
        }
        Ok(header)
    }

    /// Where the MPQ starts, and whether it is a map of Warcraft III.
    fn find(reader: &mut BudgetReader) -> Result<(u64, bool), ArchiveError> {
        let mut head = [0; 12];
        if reader.len() < 32 {
            return Err(invalid("its header is cut short"));
        }
        reader.read_at(0, &mut head)?;
        let (base, map) = match head[..4] {
            _ if head.starts_with(USER_DATA) => (
                u32::from_le_bytes([head[8], head[9], head[10], head[11]]).into(),
                false,
            ),
            _ if head.starts_with(MAP) => (MAP_HEADER, true),
            _ => (0, false),
        };
        let mut signature = [0; 4];
        if base + 4 <= reader.len() {
            reader.read_at(base, &mut signature)?;
        }
        if signature != *SIGNATURE {
            return Err(invalid("its first header leads to no MPQ"));
        }
        Ok((base, map))
    }
}

/// Read the two tables. The rows are those that lead to a file, in the order
/// of their blocks.
pub(super) fn load(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    header: &Header,
) -> Result<(Vec<Row>, Vec<Block>), ArchiveError> {
    if header.hashes.size == 0 && header.later {
        return Err(unsupported(
            "it has only the later tables HET and BET, which ArcForge does not read",
        ));
    }
    let high_bytes = header.high.map_or(0, |_| header.blocks.size / ROW * 2);
    if header.hashes.size + header.blocks.size + high_bytes > opening.limits.max_metadata_bytes {
        return Err(ArchiveError::LimitExceeded("archive metadata bytes".into()));
    }
    let table = |reader: &mut BudgetReader, table: &Table, name: &[u8]| {
        read(
            opening,
            reader,
            table,
            hash(name, Purpose::Key),
            header.version,
        )
    };
    let hashes = table(reader, &header.hashes, b"(hash table)")?;
    let blocks = table(reader, &header.blocks, b"(block table)")?;
    let high = match header.high {
        Some(at) => {
            let at = at.saturating_add(header.base);
            outside(reader, at, high_bytes)?;
            let mut bytes = vec![0; high_bytes as usize];
            reader.read_at(at, &mut bytes)?;
            bytes
        }
        None => Vec::new(),
    };
    let word = |row: &[u8], at: usize| {
        u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]])
    };
    let blocks: Vec<Block> = blocks
        .as_chunks::<{ ROW as usize }>()
        .0
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let high = high
                .get(index * 2..index * 2 + 2)
                .map_or(0, |bytes| u64::from(bytes[0]) | (u64::from(bytes[1]) << 8));
            Block {
                at: header.base + ((high << 32) | u64::from(word(row, 0))),
                stored: word(row, 4),
                size: word(row, 8),
                flags: word(row, 12),
            }
        })
        .collect();
    let mut rows: Vec<Row> = hashes
        .as_chunks::<{ ROW as usize }>()
        .0
        .iter()
        .map(|row| Row {
            hashes: [word(row, 0), word(row, 4)],
            language: word(row, 8) as u16,
            block: word(row, 12),
        })
        // A free row and a deleted one have a block that does not exist.
        .filter(|row| blocks.get(row.block as usize).is_some_and(Block::exists))
        .collect();
    rows.sort_by_key(|row| row.block);
    Ok((rows, blocks))
}

fn outside(reader: &BudgetReader, at: u64, length: u64) -> Result<(), ArchiveError> {
    match at.checked_add(length) {
        Some(end) if end <= reader.len() => Ok(()),
        _ => Err(invalid("a table lies outside the file")),
    }
}

/// The rows of `table`, decrypted and unpacked.
fn read(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    table: &Table,
    key: u32,
    version: u16,
) -> Result<Vec<u8>, ArchiveError> {
    let stored = table.stored.min(table.size);
    outside(reader, table.at, stored)?;
    let mut bytes = vec![0; stored as usize];
    reader.read_at(table.at, &mut bytes)?;
    if table
        .md5
        .is_some_and(|md5| <[u8; 16]>::from(Md5::digest(&bytes)) != md5)
    {
        return Err(invalid("the MD5 of a table does not match"));
    }
    Cipher::new(key).decrypt(&mut bytes);
    if stored < table.size {
        return codec::unpack(&bytes, table.size as usize, version, &mut || {
            opening.cancel.check()
        });
    }
    Ok(bytes)
}
