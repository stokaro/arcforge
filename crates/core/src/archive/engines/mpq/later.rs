//! The later tables of versions 3 and 4. HET has 8 bits of the hash of each
//! name and leads to a row of BET, which has the place, the sizes, the flags
//! and the rest of the hash of a file. Both are arrays of fields with as many
//! bits as the archive needs.

use super::crypt::{Cipher, Purpose, hash};
use super::table::{Block, Header, Row, Table, outside};
use super::{Opening, codec, invalid};
use crate::archive::ArchiveError;
use crate::archive::provider::BudgetReader;

/// The signature, the version and the size of the data, which are as they
/// are. The data after them is encrypted.
const HEAD: u64 = 12;
/// The words at the start of the data of HET and of BET.
const HET_WORDS: usize = 8;
const BET_WORDS: usize = 19;

/// How an archive with these tables hashes a name.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hash64 {
    /// The hash can have less than 64 bits, and its highest bit is set.
    bits: u32,
}

impl Hash64 {
    pub(super) fn of(self, name: &[u8]) -> u64 {
        let name: Vec<u8> = name
            .iter()
            .map(|byte| match byte {
                b'/' => b'\\',
                _ => byte.to_ascii_lowercase(),
            })
            .collect();
        (jenkins(&name) & (u64::MAX >> (64 - self.bits))) | (1 << (self.bits - 1))
    }
}

/// The two values of `hashlittle2` by Bob Jenkins, which is in the public
/// domain, with the start values of MPQ.
fn jenkins(name: &[u8]) -> u64 {
    let start = 0xDEAD_BEEF_u32
        .wrapping_add(name.len() as u32)
        .wrapping_add(2);
    let (mut a, mut b, mut c) = (start, start, start.wrapping_add(1));
    let mut blocks = name.chunks(12).peekable();
    while let Some(block) = blocks.next() {
        // Zeros fill up the last block.
        let mut words = [0; 12];
        words[..block.len()].copy_from_slice(block);
        let word = |at: usize| {
            u32::from_le_bytes([words[at], words[at + 1], words[at + 2], words[at + 3]])
        };
        a = a.wrapping_add(word(0));
        b = b.wrapping_add(word(4));
        c = c.wrapping_add(word(8));
        if blocks.peek().is_some() {
            // Each step is the one before it with the values moved on.
            for turn in [4, 6, 8, 16, 19, 4] {
                a = a.wrapping_sub(c) ^ c.rotate_left(turn);
                c = c.wrapping_add(b);
                (a, b, c) = (b, c, a);
            }
        }
    }
    for turn in [14, 11, 25, 16, 4, 14, 24] {
        c = (c ^ b).wrapping_sub(b.rotate_left(turn));
        (a, b, c) = (b, c, a);
    }
    // Seven moves have put the second value first.
    (u64::from(a) << 32) | u64::from(b)
}

/// `count` bits from the bit `at`, from the least significant end of each
/// byte.
fn bits(data: &[u8], at: u64, count: u32) -> Option<u64> {
    let first = usize::try_from(at / 8).ok()?;
    let shift = (at % 8) as u32;
    let length = (shift + count).div_ceil(8) as usize;
    let mut word = [0; 16];
    word[..length].copy_from_slice(data.get(first..first.checked_add(length)?)?);
    let value = u128::from_le_bytes(word) >> shift;
    Some((value & ((1 << count) - 1)) as u64)
}

/// A field in the rows of BET.
#[derive(Clone, Copy, Debug)]
struct Field {
    at: u32,
    count: u32,
}

/// Read the data of `table`, decrypted and unpacked. It starts with `N` words,
/// which are returned with what follows them.
fn read<const N: usize>(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    table: &Table,
    signature: &[u8; 4],
    key: &[u8],
    version: u16,
) -> Result<([u32; N], Vec<u8>), ArchiveError> {
    let damaged = || invalid("a table is damaged");
    if table.stored < HEAD {
        return Err(damaged());
    }
    outside(reader, table.at, table.stored)?;
    let mut head = [0; HEAD as usize];
    reader.read_at(table.at, &mut head)?;
    let size = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
    if head[..4] != *signature || head[4..8] != [1, 0, 0, 0] {
        return Err(damaged());
    }
    let stored = table.stored.min(HEAD + u64::from(size));
    opening.metadata(size.into())?;
    let mut bytes = vec![0; stored as usize];
    reader.read_at(table.at, &mut bytes)?;
    table.check(&bytes)?;
    let mut data = bytes.split_off(HEAD as usize);
    Cipher::new(hash(key, Purpose::Key)).decrypt(&mut data);
    if data.len() < size as usize {
        data = codec::unpack(&data, size as usize, version, &mut || {
            opening.cancel.check()
        })?;
    }
    if data.len() < N * 4 {
        return Err(damaged());
    }
    let rest = data.split_off(N * 4);
    let mut words = [0; N];
    for (word, bytes) in words.iter_mut().zip(data.as_chunks::<4>().0) {
        *word = u32::from_le_bytes(*bytes);
    }
    Ok((words, rest))
}

/// Read both tables. The rows are those of HET.
pub(super) fn load(
    opening: &Opening<'_>,
    reader: &mut BudgetReader,
    header: &Header,
) -> Result<(Hash64, Vec<Row>, Vec<Block>), ArchiveError> {
    let damaged = || invalid("a table is damaged");
    let ([_, _, total, hash_bits, step, _, width, _], het) = read::<HET_WORDS>(
        opening,
        reader,
        &header.het,
        b"HET\x1A",
        b"(hash table)",
        header.version,
    )?;
    let (bet_words, bet) = read::<BET_WORDS>(
        opening,
        reader,
        &header.bet,
        b"BET\x1A",
        b"(block table)",
        header.version,
    )?;
    let count = bet_words[1];
    let row = u64::from(bet_words[3]);
    let field = |index: usize| Field {
        at: bet_words[4 + index],
        count: bet_words[9 + index],
    };
    let fields = [field(0), field(1), field(2), field(3)];
    let [rest_step, _, rest_bits] = [bet_words[14], bet_words[15], bet_words[16]];
    let flag_count = bet_words[18];
    if !(9..=64).contains(&hash_bits)
        || rest_bits != hash_bits - 8
        || rest_step < rest_bits
        || width > 32
        || step < width
        || fields
            .iter()
            .any(|field| field.count > 64 || u64::from(field.at) + u64::from(field.count) > row)
    {
        return Err(damaged());
    }

    let (starts, indexes) = het.split_at_checked(total as usize).ok_or_else(damaged)?;
    let (flags, places) = bet
        .split_at_checked(flag_count as usize * 4)
        .ok_or_else(damaged)?;
    let flags = flags.as_chunks::<4>().0;
    let length = |bits: u64| usize::try_from((bits * u64::from(count)).div_ceil(8)).ok();
    let (places, hashes) = length(row)
        .and_then(|length| places.split_at_checked(length))
        .ok_or_else(damaged)?;
    if length(rest_step.into()).is_none_or(|length| length > hashes.len()) {
        return Err(damaged());
    }

    // A row can have few bits, or none at all, and takes more here.
    opening.metadata(u64::from(count.max(total)) * size_of::<Block>() as u64)?;
    let mut blocks = Vec::new();
    for index in 0..u64::from(count) {
        if index.is_multiple_of(4096) {
            opening.cancel.check()?;
        }
        let [at, size, stored, flag] =
            fields.map(|field| bits(places, index * row + u64::from(field.at), field.count));
        let word = |value: Option<u64>| {
            value
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(damaged)
        };
        blocks.push(Block {
            // A place that is so large could overflow with the sizes.
            at: at
                .and_then(|at| header.base.checked_add(at))
                .filter(|&at| at < 1 << 62)
                .ok_or_else(damaged)?,
            size: word(size)?,
            stored: word(stored)?,
            flags: flags
                .get(word(flag)? as usize)
                .map(|flags| u32::from_le_bytes(*flags))
                .ok_or_else(damaged)?,
        });
    }
    let mut rows = Vec::new();
    for (at, &start) in starts.iter().enumerate().filter(|(_, start)| **start != 0) {
        let index = bits(indexes, at as u64 * u64::from(step), width).ok_or_else(damaged)?;
        if index >= u64::from(count) || !blocks[index as usize].exists() {
            continue;
        }
        let rest = bits(hashes, index * u64::from(rest_step), rest_bits).ok_or_else(damaged)?;
        rows.push(Row {
            hashes: split((u64::from(start) << rest_bits) | rest),
            language: 0,
            block: index as u32,
        });
    }
    rows.sort_by_key(|row| row.block);
    Ok((Hash64 { bits: hash_bits }, rows, blocks))
}

/// The hash as the two values that a row has.
pub(super) fn split(hash: u64) -> [u32; 2] {
    [(hash >> 32) as u32, hash as u32]
}
