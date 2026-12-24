//! The methods of ARJ, ported from unretro 0.3.0 (MIT OR Apache-2.0); see
//! `docs/reference/unretro-reuse.md`. The Huffman tables and the two
//! decoders are unretro's. They read from a bounded stream and write
//! through a window here, where unretro holds the whole input and output in
//! memory.

use std::io::{self, Read};

use super::invalid;
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;
use crate::archive::provider::BudgetReader;

/// The farthest a match reaches back, and what a decoder keeps.
pub(super) const WINDOW: usize = 64 * 1024;

type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>;

/// A problem in the data, carried in an `io::Error` as the errors of the
/// reader are. It keeps the results of the inner loops small.
#[cold]
fn bad(problem: &'static str) -> io::Error {
    io::Error::other(invalid(problem))
}

#[cold]
fn cut() -> io::Error {
    bad("the compressed data of a file ends early")
}

const BAD_TABLE: &str = "a file has a damaged Huffman table";
const BAD_CODE: &str = "a file has a damaged Huffman code";
const BAD_DISTANCE: &str = "a file refers to data before its start";

/// Bits from the most significant end of each byte of the next `packed`
/// bytes of the source.
struct BitReader<'a> {
    reader: &'a mut BudgetReader,
    /// Bytes of the file not read from the source yet.
    unread: u64,
    held: Vec<u8>,
    used: usize,
    window: u64,
    buffered: u32,
    /// Bits of the file not used yet. Looking past them gives zeros.
    left: u64,
}

impl<'a> BitReader<'a> {
    fn new(reader: &'a mut BudgetReader, packed: u64) -> Self {
        Self {
            reader,
            unread: packed,
            held: Vec::new(),
            used: 0,
            window: 0,
            buffered: 0,
            left: packed * 8,
        }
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
            self.window = (self.window << 8) | u64::from(byte);
            self.buffered += 8;
        }
        Ok(((self.window >> (self.buffered - count)) & ((1 << count) - 1)) as u32)
    }

    /// Use `count` bits that [`Self::peek`] has shown.
    #[inline]
    fn consume(&mut self, count: u32) -> io::Result<()> {
        if u64::from(count) > self.left {
            return Err(cut());
        }
        self.left -= u64::from(count);
        self.buffered -= count;
        Ok(())
    }

    #[inline]
    fn bits(&mut self, count: u32) -> io::Result<u32> {
        if count == 0 {
            return Ok(0);
        }
        let value = self.peek(count)?;
        self.consume(count)?;
        Ok(value)
    }

    /// The 1 bits before a 0 bit. After `max` ones there is no 0.
    fn unary(&mut self, max: u32) -> io::Result<u32> {
        let mut ones = 0;
        while ones < max && self.bits(1)? == 1 {
            ones += 1;
        }
        Ok(ones)
    }
}

/// The last 64 KiB of a file, which its matches refer to, and what of them
/// still goes to the output.
struct Output<'a> {
    ring: Vec<u8>,
    at: usize,
    sent: usize,
    produced: u64,
    size: u64,
    sink: Sink<'a>,
}

impl<'a> Output<'a> {
    fn new(size: u64, sink: Sink<'a>) -> Self {
        Self {
            ring: vec![0; WINDOW],
            at: 0,
            sent: 0,
            produced: 0,
            size,
            sink,
        }
    }

    fn done(&self) -> bool {
        self.produced >= self.size
    }

    fn send(&mut self) -> io::Result<()> {
        if self.sent < self.at {
            (self.sink)(&self.ring[self.sent..self.at]).map_err(io::Error::other)?;
        }
        self.sent = self.at;
        Ok(())
    }

    /// Go on `count` bytes, which are in the ring and do not pass its end.
    #[inline]
    fn advance(&mut self, count: usize) -> io::Result<()> {
        self.at += count;
        self.produced += count as u64;
        if self.at == WINDOW {
            self.send()?;
            self.at = 0;
            self.sent = 0;
        }
        Ok(())
    }

    #[inline]
    fn literal(&mut self, byte: u8) -> io::Result<()> {
        self.ring[self.at] = byte;
        self.advance(1)
    }

    /// Repeat `length` bytes from `distance` back, which is at most
    /// [`WINDOW`]. What passes the size of the file is left out.
    fn repeat(&mut self, distance: usize, length: usize) -> io::Result<()> {
        if distance as u64 > self.produced {
            return Err(bad(BAD_DISTANCE));
        }
        let mut left = (self.size - self.produced).min(length as u64) as usize;
        while left > 0 {
            let from = (self.at + WINDOW - distance) % WINDOW;
            // A piece that wraps nowhere and does not read what it writes.
            let count = left.min(distance).min(WINDOW - from).min(WINDOW - self.at);
            self.ring.copy_within(from..from + count, self.at);
            self.advance(count)?;
            left -= count;
        }
        Ok(())
    }
}

const MAX_CODE_LEN: usize = 16;
const LOOKUP_BITS: usize = 9;

/// Literals 0 to 255, then match lengths 3 to 256.
const CODE_SYMBOLS: usize = 256 + 254;
const CODE_COUNT_BITS: u32 = 9;
/// Lengths 0 to 16 of the code table, after three symbols for runs of zeros.
const LENGTH_SYMBOLS: usize = 19;
/// How many bits a match distance has, 0 to 16.
const DISTANCE_SYMBOLS: usize = 17;
const SMALL_COUNT_BITS: u32 = 5;
const MIN_MATCH: usize = 3;

/// A canonical prefix code: shorter codes first, equal lengths in the order
/// of their symbols.
struct Huffman {
    /// The table has one symbol, whose code has no bits.
    single: Option<u16>,
    /// `(symbol << 5) | length` for codes of up to `LOOKUP_BITS` bits.
    lookup: [u16; 1 << LOOKUP_BITS],
    /// For each length: the first code, the end of the codes aligned to 16
    /// bits, and the place of the first symbol in `symbols`.
    first: [u32; MAX_CODE_LEN + 1],
    upper: [u32; MAX_CODE_LEN + 1],
    offset: [u16; MAX_CODE_LEN + 1],
    symbols: [u16; CODE_SYMBOLS],
}

impl Huffman {
    const fn empty() -> Self {
        Self {
            single: None,
            lookup: [0; 1 << LOOKUP_BITS],
            first: [0; MAX_CODE_LEN + 1],
            upper: [0; MAX_CODE_LEN + 1],
            offset: [0; MAX_CODE_LEN + 1],
            symbols: [0; CODE_SYMBOLS],
        }
    }

    fn single(symbol: u32, alphabet: usize) -> io::Result<Self> {
        if symbol as usize >= alphabet {
            return Err(bad(BAD_TABLE));
        }
        let mut table = Self::empty();
        table.single = Some(symbol as u16);
        Ok(table)
    }

    /// `lengths` has at most `CODE_SYMBOLS` lengths of at most
    /// `MAX_CODE_LEN`.
    fn new(lengths: &[u8]) -> io::Result<Self> {
        let mut table = Self::empty();
        let mut counts = [0u32; MAX_CODE_LEN + 1];
        for &len in lengths {
            counts[usize::from(len)] += 1;
        }
        counts[0] = 0;

        let mut code = 0u32;
        let mut index = 0u32;
        let mut next = [0u32; MAX_CODE_LEN + 1];
        for len in 1..=MAX_CODE_LEN {
            code <<= 1;
            table.first[len] = code;
            table.offset[len] = index as u16;
            next[len] = index;
            code += counts[len];
            index += counts[len];
            // More codes than `len` bits can tell apart.
            if code > 1 << len {
                return Err(bad(BAD_TABLE));
            }
            table.upper[len] = code << (MAX_CODE_LEN - len);
        }

        for (symbol, &len) in lengths.iter().enumerate() {
            let len = usize::from(len);
            if len == 0 {
                continue;
            }
            let slot = next[len];
            next[len] += 1;
            table.symbols[slot as usize] = symbol as u16;
            if len <= LOOKUP_BITS {
                let code = table.first[len] + (slot - u32::from(table.offset[len]));
                let shift = LOOKUP_BITS - len;
                let base = (code as usize) << shift;
                let entry = ((symbol as u16) << 5) | len as u16;
                table.lookup[base..base + (1 << shift)].fill(entry);
            }
        }
        Ok(table)
    }

    #[inline]
    fn decode(&self, bits: &mut BitReader<'_>) -> io::Result<usize> {
        if let Some(symbol) = self.single {
            return Ok(usize::from(symbol));
        }
        let code = bits.peek(MAX_CODE_LEN as u32)?;
        let entry = self.lookup[(code >> (MAX_CODE_LEN - LOOKUP_BITS)) as usize];
        if entry != 0 {
            bits.consume(u32::from(entry & 31))?;
            return Ok(usize::from(entry >> 5));
        }
        for len in LOOKUP_BITS + 1..=MAX_CODE_LEN {
            if code < self.upper[len] {
                let rank = (code >> (MAX_CODE_LEN - len)) - self.first[len];
                bits.consume(len as u32)?;
                return Ok(usize::from(
                    self.symbols[usize::from(self.offset[len]) + rank as usize],
                ));
            }
        }
        Err(bad(BAD_CODE))
    }
}

/// Code lengths of 3 bits each, where 7 grows by one for each 1 bit after
/// it. The table for the lengths has a 2-bit count of zeros after its third.
fn read_small_table(
    bits: &mut BitReader<'_>,
    alphabet: usize,
    gap_after: Option<usize>,
) -> io::Result<Huffman> {
    let count = bits.bits(SMALL_COUNT_BITS)? as usize;
    if count == 0 {
        return Huffman::single(bits.bits(SMALL_COUNT_BITS)?, alphabet);
    }
    if count > alphabet {
        return Err(bad(BAD_TABLE));
    }
    let mut lengths = [0u8; LENGTH_SYMBOLS];
    let mut at = 0;
    while at < count {
        let mut len = bits.bits(3)?;
        if len == 7 {
            while bits.bits(1)? == 1 {
                len += 1;
                if len as usize > MAX_CODE_LEN {
                    return Err(bad(BAD_TABLE));
                }
            }
        }
        lengths[at] = len as u8;
        at += 1;
        if gap_after == Some(at) {
            at += bits.bits(2)? as usize;
        }
    }
    Huffman::new(&lengths[..alphabet])
}

/// Code lengths sent through the table for the lengths: symbols 0 to 2 are
/// runs of zeros (1, 3 to 18, 20 to 531), the others are the length plus 2.
fn read_code_table(bits: &mut BitReader<'_>, length_code: &Huffman) -> io::Result<Huffman> {
    let count = bits.bits(CODE_COUNT_BITS)? as usize;
    if count == 0 {
        return Huffman::single(bits.bits(CODE_COUNT_BITS)?, CODE_SYMBOLS);
    }
    if count > CODE_SYMBOLS {
        return Err(bad(BAD_TABLE));
    }
    let mut lengths = [0u8; CODE_SYMBOLS];
    let mut at = 0;
    while at < count {
        match length_code.decode(bits)? {
            0 => at += 1,
            1 => at += bits.bits(4)? as usize + 3,
            2 => at += bits.bits(CODE_COUNT_BITS)? as usize + 20,
            symbol => {
                lengths[at] = (symbol - 2) as u8;
                at += 1;
            }
        }
    }
    Huffman::new(&lengths)
}

/// Methods 1 to 3: blocks of Huffman codes for literals and matches.
fn decode_huffman(bits: &mut BitReader<'_>, output: &mut Output<'_>) -> io::Result<()> {
    while !output.done() {
        let mut symbols_left = bits.bits(16)?;
        let length_code = read_small_table(bits, LENGTH_SYMBOLS, Some(3))?;
        let codes = read_code_table(bits, &length_code)?;
        let distances = read_small_table(bits, DISTANCE_SYMBOLS, None)?;
        while symbols_left > 0 && !output.done() {
            symbols_left -= 1;
            let symbol = codes.decode(bits)?;
            if symbol < 256 {
                output.literal(symbol as u8)?;
                continue;
            }
            let length = symbol - 256 + MIN_MATCH;
            // The symbol is how many bits the distance has. Its top bit is
            // always 1 and is not stored.
            let distance = match distances.decode(bits)? as u32 {
                0 => 0,
                width => (1 << (width - 1)) | bits.bits(width - 1)?,
            };
            output.repeat(distance as usize + 1, length)?;
        }
    }
    Ok(())
}

/// Method 4, without Huffman codes. A length comes first: how many bits it
/// has, 0 to 7, in unary, and those bits. Zero means that a literal byte
/// follows. A distance has 9 to 13 bits, also in unary.
fn decode_fastest(bits: &mut BitReader<'_>, output: &mut Output<'_>) -> io::Result<()> {
    while !output.done() {
        let width = bits.unary(7)?;
        let code = ((1 << width) - 1) + bits.bits(width)?;
        if code == 0 {
            let byte = bits.bits(8)? as u8;
            output.literal(byte)?;
            continue;
        }
        let length = code as usize + MIN_MATCH - 1;
        let width = 9 + bits.unary(4)?;
        let distance = ((1 << width) - (1 << 9)) + bits.bits(width)?;
        output.repeat(distance as usize + 1, length)?;
    }
    Ok(())
}

/// Decode `size` bytes of `method`, 0 to 4, from the next `packed` bytes of
/// `reader`.
pub(super) fn unpack(
    method: u8,
    reader: &mut BudgetReader,
    packed: u64,
    size: u64,
    sink: Sink<'_>,
) -> Result<(), ArchiveError> {
    match method {
        0 => {
            if packed != size {
                return Err(invalid("a stored file has two sizes"));
            }
            let mut left = size;
            let mut chunk = vec![0; usize::try_from(size).unwrap_or(CHUNK).min(CHUNK)];
            while left > 0 {
                let count = usize::try_from(left).unwrap_or(CHUNK).min(chunk.len());
                reader.read_exact(&mut chunk[..count])?;
                sink(&chunk[..count])?;
                left -= count as u64;
            }
            Ok(())
        }
        1..=4 => {
            let mut bits = BitReader::new(reader, packed);
            let mut output = Output::new(size, sink);
            if method == 4 {
                decode_fastest(&mut bits, &mut output)?;
            } else {
                decode_huffman(&mut bits, &mut output)?;
            }
            Ok(output.send()?)
        }
        _ => Err(ArchiveError::Unsupported(format!("ARJ method {method}"))),
    }
}
