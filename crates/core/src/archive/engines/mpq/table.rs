//! The header of an MPQ, the hash table and the block table.

use md5::{Digest as _, Md5};

use super::crypt::{Cipher, Purpose, hash};
use super::{Opening, codec, invalid, later, unsupported};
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
pub(super) struct Table {
    /// Where it is in the source, and its length there.
    pub at: u64,
    pub stored: u64,
    /// The length of its rows. The later tables have it in their data.
    size: u64,
    md5: Option<[u8; 16]>,
}

impl Table {
    /// Compare the MD5 of the stored bytes.
    pub(super) fn check(&self, bytes: &[u8]) -> Result<(), ArchiveError> {
        match self.md5 {
            Some(md5) if <[u8; 16]>::from(Md5::digest(bytes)) != md5 => {
                Err(invalid("the MD5 of a table does not match"))
            }
            _ => Ok(()),
        }
    }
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
    /// The upper 16 bits of the offsets of the blocks, if the archive has
    /// them.
    high: Table,
    /// The two tables that later versions have besides the others, or alone.
    pub het: Table,
    pub bet: Table,
    /// The size of the parts of the stored data that have an MD5, or 0.
    pub raw_part: u32,
}

/// How the archive hashes the names of its files.
#[derive(Clone, Copy, Debug)]
pub(super) enum Names {
    Classic,
    Later(later::Hash64),
}

impl Names {
    pub(super) fn hashes(self, name: &[u8]) -> [u32; 2] {
        match self {
            Self::Classic => [hash(name, Purpose::NameA), hash(name, Purpose::NameB)],
            Self::Later(later) => later::split(later.of(name)),
        }
    }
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
        let mut fields = Fields::new(reader, base, end, super::SUBJECT)?;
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
            high: Table::default(),
            het: Table::default(),
            bet: Table::default(),
            raw_part: 0,
        };
        let mut archive_size = 0;
        if version > 0 {
            header.high.at = fields.u64()?;
            header.high.size = if header.high.at == 0 {
                0
            } else {
                block_rows * 2
            };
            header.hashes.at |= u64::from(fields.u16()?) << 32;
            header.blocks.at |= u64::from(fields.u16()?) << 32;
        }
        if version > 1 {
            archive_size = fields.u64()?;
            header.bet.at = fields.u64()?;
            header.het.at = fields.u64()?;
        }
        let [hashes, blocks, high, het, bet] = &mut [
            &mut header.hashes,
            &mut header.blocks,
            &mut header.high,
            &mut header.het,
            &mut header.bet,
        ];
        if version > 2 {
            for table in [&mut *hashes, &mut *blocks, &mut *high, &mut *het, &mut *bet] {
                table.stored = fields.u64()?;
            }
            header.raw_part = fields.u32()?;
            // MD5 values of zeros are not set.
            let known = |md5: [u8; 16]| Some(md5).filter(|md5| *md5 != [0; 16]);
            for table in [blocks, hashes, high, bet, het] {
                table.md5 = known(fields.array()?);
            }
            let own = known(fields.array()?);
            drop(fields);
            let mut bytes = [0; 208 - 16];
            reader.read_at(base, &mut bytes)?;
            if own.is_some_and(|own| <[u8; 16]>::from(Md5::digest(bytes)) != own) {
                return Err(invalid("the MD5 of its header does not match"));
            }
        } else {
            drop(fields);
            // A table can be compressed and ends where the next one starts.
            // Version 1 has no compressed tables.
            let ends = [
                hashes.at,
                blocks.at,
                high.at,
                het.at,
                bet.at,
                archive_size,
                end - base,
            ];
            for table in [hashes, blocks, high, het, bet] {
                let next = ends.iter().filter(|&&at| at > table.at).min();
                table.stored = match next {
                    Some(next) if version > 0 => next - table.at,
                    _ => table.size,
                };
            }
        }
        for table in [
            &mut header.hashes,
            &mut header.blocks,
            &mut header.high,
            &mut header.het,
            &mut header.bet,
        ] {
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

/// Read the tables. The rows are those that lead to a file, in the order of
/// their blocks.
pub(super) fn load(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    header: &Header,
) -> Result<(Names, Vec<Row>, Vec<Block>), ArchiveError> {
    if header.hashes.size == 0 && header.het.at > header.base {
        let (names, rows, blocks) = later::load(opening, reader, header)?;
        return Ok((Names::Later(names), rows, blocks));
    }
    let tables = [&header.hashes, &header.blocks, &header.high];
    opening.metadata(tables.iter().map(|table| table.size).sum())?;
    let table = |reader: &mut BudgetReader, table: &Table, name: &[u8]| {
        let key = (!name.is_empty()).then(|| hash(name, Purpose::Key));
        read(opening, reader, table, key, header.version)
    };
    let hashes = table(reader, &header.hashes, b"(hash table)")?;
    let blocks = table(reader, &header.blocks, b"(block table)")?;
    // Only this one is not encrypted.
    let high = table(reader, &header.high, b"")?;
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
    Ok((Names::Classic, rows, blocks))
}

pub(super) fn outside(reader: &BudgetReader, at: u64, length: u64) -> Result<(), ArchiveError> {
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
    key: Option<u32>,
    version: u16,
) -> Result<Vec<u8>, ArchiveError> {
    let stored = table.stored.min(table.size);
    outside(reader, table.at, stored)?;
    let mut bytes = vec![0; stored as usize];
    reader.read_at(table.at, &mut bytes)?;
    table.check(&bytes)?;
    if let Some(key) = key {
        Cipher::new(key).decrypt(&mut bytes);
    }
    if stored < table.size {
        return codec::unpack(&bytes, table.size as usize, version, &mut || {
            opening.cancel.check()
        });
    }
    Ok(bytes)
}
