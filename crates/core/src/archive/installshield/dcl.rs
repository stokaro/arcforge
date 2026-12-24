//! Streams of the PKWARE Data Compression Library, whose method is called
//! implode there and is not the implode of ZIP. Ported from `blast.c` 1.3
//! by Mark Adler (zlib license); see `docs/reference/installshield.md`. The
//! codes and the format are those of blast. This is an altered version: it
//! reads from a bounded stream, looks codes up in tables and writes through
//! a shared window.

use std::io::{self, Read};
use std::sync::LazyLock;

use super::invalid;
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;
use crate::archive::members::window::{Sink, Window};
use crate::archive::provider::BudgetReader;

/// The longest code of the three tables, for a literal.
const MAX_BITS: u32 = 13;
/// The length that ends a stream.
const END: u32 = 519;

/// The lengths of the codes, packed: the low four bits are a length, and
/// the high four bits say how often it comes again.
const LITERAL_LENGTHS: [u8; 98] = [
    11, 124, 8, 7, 28, 7, 188, 13, 76, 4, 10, 8, 12, 10, 12, 10, 8, 23, 8, 9, 7, 6, 7, 8, 7, 6, 55,
    8, 23, 24, 12, 11, 7, 9, 11, 12, 6, 7, 22, 5, 7, 24, 6, 11, 9, 6, 7, 22, 7, 11, 38, 7, 9, 8,
    25, 11, 8, 11, 9, 12, 8, 12, 5, 38, 5, 38, 5, 11, 7, 5, 6, 21, 6, 10, 53, 8, 7, 24, 10, 27, 44,
    253, 253, 253, 252, 252, 252, 13, 12, 45, 12, 45, 12, 61, 12, 45, 44, 173,
];
const LENGTH_LENGTHS: [u8; 6] = [2, 35, 36, 53, 38, 23];
const DISTANCE_LENGTHS: [u8; 7] = [2, 20, 53, 230, 247, 151, 248];

/// The match length of each length code, and the bits added to it.
const LENGTH_BASE: [u16; 16] = [3, 2, 4, 5, 6, 7, 8, 9, 10, 12, 16, 24, 40, 72, 136, 264];
const LENGTH_EXTRA: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];

/// The symbol and the length of the code that the next [`MAX_BITS`] bits
/// start with, as `(symbol << 4) | length`.
struct Table(Vec<u16>);

impl Table {
    /// The codes are canonical, with every bit inverted, and the stream has
    /// their first bit first.
    fn new(packed: &[u8]) -> Self {
        let lengths: Vec<u32> = packed
            .iter()
            .flat_map(|&run| std::iter::repeat_n(u32::from(run & 15), usize::from(run >> 4) + 1))
            .collect();
        let mut table = vec![0; 1 << MAX_BITS];
        let mut code = 0_u32;
        for length in 1..=MAX_BITS {
            code <<= 1;
            for (symbol, _) in lengths.iter().enumerate().filter(|(_, l)| **l == length) {
                let first = (!code & ((1 << length) - 1)).reverse_bits() >> (32 - length);
                for slot in (first as usize..table.len()).step_by(1 << length) {
                    table[slot] = ((symbol as u16) << 4) | length as u16;
                }
                code += 1;
            }
        }
        Self(table)
    }

    #[inline]
    fn decode(&self, bits: &mut Bits<'_>) -> io::Result<u32> {
        let entry = u32::from(self.0[bits.peek(MAX_BITS)? as usize]);
        bits.consume(entry & 15)?;
        Ok(entry >> 4)
    }
}

static LITERALS: LazyLock<Table> = LazyLock::new(|| Table::new(&LITERAL_LENGTHS));
static LENGTHS: LazyLock<Table> = LazyLock::new(|| Table::new(&LENGTH_LENGTHS));
static DISTANCES: LazyLock<Table> = LazyLock::new(|| Table::new(&DISTANCE_LENGTHS));

/// The size that a file is said to have is not the one that it decodes to.
const WRONG_SIZE: &str = "a file does not decode to its size";

/// Makes the error of the format around the stream.
type Invalid = fn(&'static str) -> ArchiveError;

/// Bits from the least significant end of each byte of the next `unread`
/// bytes of the source.
struct Bits<'a> {
    reader: &'a mut dyn Read,
    invalid: Invalid,
    unread: u64,
    held: Vec<u8>,
    used: usize,
    window: u64,
    buffered: u32,
    /// Bits of the stream not used yet. Looking past them gives zeros.
    left: u64,
}

impl Bits<'_> {
    /// A problem in the data, carried in an `io::Error` as the errors of the
    /// reader are.
    #[cold]
    fn bad(&self, problem: &'static str) -> io::Error {
        io::Error::other((self.invalid)(problem))
    }

    #[cold]
    fn refill(&mut self) -> io::Result<()> {
        self.held.clear();
        self.used = 0;
        let count = usize::try_from(self.unread).unwrap_or(CHUNK).min(CHUNK);
        self.held.resize(count, 0);
        self.reader.read_exact(&mut self.held)?;
        self.unread -= count as u64;
        Ok(())
    }

    /// The next `count` bits, at most 16, without using them.
    #[inline]
    fn peek(&mut self, count: u32) -> io::Result<u32> {
        while self.buffered < count {
            if self.used == self.held.len() && self.unread > 0 {
                self.refill()?;
            }
            let byte = self.held.get(self.used).copied().unwrap_or(0);
            self.used = (self.used + 1).min(self.held.len());
            self.window |= u64::from(byte) << self.buffered;
            self.buffered += 8;
        }
        Ok((self.window & ((1 << count) - 1)) as u32)
    }

    /// Use `count` bits that [`Self::peek`] has shown.
    #[inline]
    fn consume(&mut self, count: u32) -> io::Result<()> {
        if u64::from(count) > self.left {
            return Err(self.bad("the compressed data of a file ends early"));
        }
        self.left -= u64::from(count);
        self.window >>= count;
        self.buffered -= count;
        Ok(())
    }

    #[inline]
    fn take(&mut self, count: u32) -> io::Result<u32> {
        let value = self.peek(count)?;
        self.consume(count)?;
        Ok(value)
    }
}

/// Decode a stream of `packed` bytes, the next of `reader`, which must give
/// `size` bytes and end there.
pub(super) fn explode(
    reader: &mut BudgetReader,
    packed: u64,
    size: u64,
    sink: Sink<'_>,
) -> io::Result<()> {
    let invalid: Invalid = |problem| invalid(problem);
    if explode_up_to(reader, packed, size, sink, invalid)? != size {
        return Err(io::Error::other(invalid(WRONG_SIZE)));
    }
    Ok(())
}

/// Decode a stream of `packed` bytes, the next of `reader`, to at most `most`
/// bytes, and return how many there are.
pub(in crate::archive) fn explode_up_to(
    reader: &mut dyn Read,
    packed: u64,
    most: u64,
    sink: Sink<'_>,
    invalid: Invalid,
) -> io::Result<u64> {
    let bits = &mut Bits {
        reader,
        invalid,
        unread: packed,
        held: Vec::new(),
        used: 0,
        window: 0,
        buffered: 0,
        left: packed.saturating_mul(8),
    };
    let output = &mut Window::new(most, sink);
    let coded = bits.take(8)?;
    let dictionary = bits.take(8)?;
    if coded > 1 || !(4..=6).contains(&dictionary) {
        return Err(bits.bad("a file does not start as a compressed file does"));
    }
    loop {
        if bits.take(1)? == 0 {
            let byte = if coded == 1 {
                LITERALS.decode(bits)?
            } else {
                bits.take(8)?
            };
            if output.done() {
                return Err(bits.bad(WRONG_SIZE));
            }
            output.literal(byte as u8)?;
            continue;
        }
        let symbol = LENGTHS.decode(bits)? as usize;
        let length = u32::from(LENGTH_BASE[symbol]) + bits.take(u32::from(LENGTH_EXTRA[symbol]))?;
        if length == END {
            break;
        }
        let low = if length == 2 { 2 } else { dictionary };
        let distance = (DISTANCES.decode(bits)? << low) + bits.take(low)? + 1;
        if u64::from(length) > output.left() {
            return Err(bits.bad(WRONG_SIZE));
        }
        if !output.repeat(distance as usize, length as usize)? {
            return Err(bits.bad("a file refers to data before its start"));
        }
    }
    output.send()?;
    Ok(most - output.left())
}

/// Every entry of the tables has a code, and the codes are the known ones.
#[cfg(test)]
pub(super) fn check_tables() {
    for (table, lengths, symbols) in [
        (&LITERALS, &LITERAL_LENGTHS[..], 256),
        (&LENGTHS, &LENGTH_LENGTHS[..], 16),
        (&DISTANCES, &DISTANCE_LENGTHS[..], 64),
    ] {
        assert!(table.0.iter().all(|entry| entry & 15 != 0));
        let count: usize = lengths.iter().map(|run| usize::from(run >> 4) + 1).sum();
        assert_eq!(count, symbols);
        let mut seen: Vec<u16> = table.0.iter().map(|entry| entry >> 4).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), symbols);
    }
}
