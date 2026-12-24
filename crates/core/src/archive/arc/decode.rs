//! The methods of classic ARC. The rules of methods 3 to 6 are taken from
//! deark (MIT-style license); see `docs/reference/deark.md`. Methods 8 and 9
//! are the codes of Unix `compress`, which ArcForge already reads.

use std::io::{self, BufRead, BufReader, Read};

use super::invalid;
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;
use crate::archive::members::window::Sink;
use crate::archive::provider::BudgetReader;
use crate::archive::stream::{StreamFailure, lzw};

/// More than a decoder holds: the largest tables of `compress`, its longest
/// string, and the packed and unpacked bytes on their way.
pub(super) const MEMORY: u64 = 8 * CHUNK as u64;

const CUT: &str = "the data of a file ends before its recorded size";
const BAD_CODE: &str = "a file has a damaged code";
const BAD_TREE: &str = "a file has a damaged Huffman tree";

/// A problem in the data, carried in an `io::Error` as the errors of the
/// reader are.
#[cold]
fn bad(problem: &'static str) -> io::Error {
    io::Error::other(invalid(problem))
}

/// The packed bytes of one file.
struct Packed<'a> {
    reader: &'a mut BudgetReader,
    left: u64,
}

impl Read for Packed<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let most = usize::try_from(self.left).unwrap_or(usize::MAX);
        let count = buffer.len().min(most);
        let count = self.reader.read(&mut buffer[..count])?;
        self.left -= count as u64;
        Ok(count)
    }
}

type Input<'a> = BufReader<Packed<'a>>;

fn byte(input: &mut Input<'_>) -> io::Result<Option<u8>> {
    let byte = input.fill_buf()?.first().copied();
    input.consume(usize::from(byte.is_some()));
    Ok(byte)
}

/// In runs, `90 count` repeats the byte before it, which the count includes,
/// and `90 00` is the byte 90.
const MARKER: u8 = 0x90;

/// Unpacked bytes on their way out, at most as many as the file has.
struct Output<'a> {
    held: Vec<u8>,
    left: u64,
    /// The state of runs: the byte before, and whether the last byte was
    /// [`MARKER`]. `None` when the method has no runs.
    runs: Option<(u8, bool)>,
    sink: Sink<'a>,
}

impl Output<'_> {
    fn done(&self) -> bool {
        self.left == 0
    }

    fn send(&mut self) -> io::Result<()> {
        if !self.held.is_empty() {
            (self.sink)(&self.held).map_err(io::Error::other)?;
            self.held.clear();
        }
        Ok(())
    }

    fn repeat(&mut self, byte: u8, count: u64) -> io::Result<()> {
        let mut count = count.min(self.left);
        self.left -= count;
        while count > 0 {
            let part = count.min((CHUNK - self.held.len()) as u64);
            self.held.resize(self.held.len() + part as usize, byte);
            count -= part;
            if self.held.len() == CHUNK {
                self.send()?;
            }
        }
        Ok(())
    }

    /// Add `bytes` as they are.
    fn copy(&mut self, bytes: &[u8]) -> io::Result<()> {
        let most = usize::try_from(self.left).unwrap_or(usize::MAX);
        let mut bytes = &bytes[..bytes.len().min(most)];
        self.left -= bytes.len() as u64;
        while !bytes.is_empty() {
            let (part, rest) = bytes.split_at(bytes.len().min(CHUNK - self.held.len()));
            self.held.extend_from_slice(part);
            if self.held.len() == CHUNK {
                self.send()?;
            }
            bytes = rest;
        }
        Ok(())
    }

    fn take(&mut self, bytes: &[u8]) -> io::Result<()> {
        let Some((mut before, mut marked)) = self.runs else {
            return self.copy(bytes);
        };
        for &byte in bytes {
            if self.done() {
                break;
            }
            match (std::mem::take(&mut marked), byte) {
                (true, 0) => {
                    before = MARKER;
                    self.copy(&[MARKER])?;
                }
                (true, count) => self.repeat(before, u64::from(count) - 1)?,
                (false, MARKER) => marked = true,
                (false, byte) => {
                    before = byte;
                    self.copy(&[byte])?;
                }
            }
        }
        self.runs = Some((before, marked));
        Ok(())
    }
}

/// Method 4: one Huffman code for the file. Its tree has a pair of numbers
/// for each branch: another branch, or a byte as `-1 - byte`. The byte 256
/// ends the file. The lowest bit is first.
fn squeezed(input: &mut Input<'_>, output: &mut Output<'_>) -> io::Result<()> {
    const MAX_BRANCHES: usize = 256;
    const END: i32 = 256;
    let mut word = || -> io::Result<u16> {
        let (Some(low), Some(high)) = (byte(input)?, byte(input)?) else {
            return Err(bad(BAD_TREE));
        };
        Ok(u16::from_le_bytes([low, high]))
    };
    let count = usize::from(word()?);
    if count > MAX_BRANCHES {
        return Err(bad(BAD_TREE));
    }
    let mut branches = [[0_i16; 2]; MAX_BRANCHES];
    for branch in &mut branches[..count] {
        *branch = [word()? as i16, word()? as i16];
    }
    let branches = &branches[..count];
    let mut at = 0;
    while !output.done() {
        let Some(bits) = byte(input)? else {
            break;
        };
        for shift in 0..8 {
            let branch: &[i16; 2] = branches.get(at).ok_or_else(|| bad(BAD_TREE))?;
            let side = i32::from(branch[usize::from(bits >> shift & 1)]);
            if side >= 0 {
                at = side as usize;
                continue;
            }
            match -1 - side {
                END => return Ok(()),
                value => {
                    let value = u8::try_from(value).map_err(|_| bad(BAD_TREE))?;
                    output.take(&[value])?;
                }
            }
            at = 0;
        }
    }
    Ok(())
}

/// The table of methods 5 to 7. An entry is a string: the entry of all but
/// its last byte, and that byte. Where it goes follows from both, so reader
/// and writer give it the same code.
struct Table {
    entries: Vec<Entry>,
    used: usize,
    place: fn(u16, u8) -> usize,
}

#[derive(Clone, Copy, Default)]
struct Entry {
    used: bool,
    byte: u8,
    /// The entry before, or [`Table::NONE`] for a string of one byte.
    before: u16,
    /// The next entry of those that wanted one place, or 0. The string of
    /// the byte 1 gets place 0 before any place is wanted twice, so 0 is no
    /// entry's next.
    next: u16,
}

impl Table {
    const CODES: usize = 1 << 12;
    const NONE: u16 = u16::MAX;

    /// Methods 5 and 6: the middle of a square.
    fn square(before: u16, byte: u8) -> usize {
        let key = u32::from(before.wrapping_add(u16::from(byte)) | 0x0800);
        (key.wrapping_mul(key) >> 6) as usize % Self::CODES
    }

    /// Method 7, which deark names and does not read. The factor was found by
    /// running arc 5.21 on made archives; see `docs/reference/deark.md`.
    fn product(before: u16, byte: u8) -> usize {
        let key = usize::from(before.wrapping_add(u16::from(byte)));
        key * 2785 % Self::CODES
    }

    fn new(place: fn(u16, u8) -> usize) -> Self {
        let mut table = Self {
            entries: vec![Entry::default(); Self::CODES],
            used: 0,
            place,
        };
        for byte in 0..=u8::MAX {
            table.add(Self::NONE, byte);
        }
        table
    }

    fn get(&self, code: u16) -> Option<Entry> {
        self.entries
            .get(usize::from(code))
            .copied()
            .filter(|entry| entry.used)
    }

    /// Add a string and give its code, or `None` when the table is full.
    fn add(&mut self, before: u16, byte: u8) -> Option<u16> {
        if self.used == Self::CODES {
            return None;
        }
        let mut at = (self.place)(before, byte);
        if self.entries[at].used {
            while self.entries[at].next != 0 {
                at = usize::from(self.entries[at].next);
            }
            let last = at;
            at = (at + 101) % Self::CODES;
            while self.entries[at].used {
                at = (at + 1) % Self::CODES;
            }
            self.entries[last].next = at as u16;
        }
        self.entries[at] = Entry {
            used: true,
            byte,
            before,
            next: 0,
        };
        self.used += 1;
        Some(at as u16)
    }
}

/// Methods 5 to 7: codes of 12 bits, the highest bit first, from a table that
/// is never cleared.
fn crunched(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    place: fn(u16, u8) -> usize,
) -> io::Result<()> {
    let mut table = Table::new(place);
    let mut string = Vec::with_capacity(Table::CODES);
    let mut previous = None;
    let mut first = 0;
    // The bits of a byte that the code before has not used.
    let mut half = None;
    while !output.done() {
        let Some(next) = byte(input)?.map(u16::from) else {
            break;
        };
        let code = match half.take() {
            Some(high) => high << 8 | next,
            None => {
                let Some(low) = byte(input)?.map(u16::from) else {
                    break;
                };
                half = Some(low & 0x0f);
                next << 4 | low >> 4
            }
        };
        // Only the entry that this code makes can be named before it is
        // there. It ends with the byte that it starts with.
        let known = table.get(code).is_some();
        if !known && previous.and_then(|before| table.add(before, first)) != Some(code) {
            return Err(bad(BAD_CODE));
        }
        string.clear();
        let mut at = code;
        // An entry was added after the one before it, so this ends.
        while let Some(entry) = table.get(at) {
            string.push(entry.byte);
            at = entry.before;
        }
        first = string.last().copied().unwrap_or_default();
        string.reverse();
        output.take(&string)?;
        if known && let Some(before) = previous {
            table.add(before, first);
        }
        previous = Some(code);
    }
    Ok(())
}

/// Methods 8 and 9: codes of Unix `compress` in its block mode.
fn compressed(input: &mut Input<'_>, max_bits: u32, output: &mut Output<'_>) -> io::Result<()> {
    let mut failure = None;
    let result = lzw::decode_codes(input, max_bits, true, &mut |bytes| {
        match output.take(bytes) {
            Ok(()) if !output.done() => return Ok(()),
            Ok(()) => {}
            Err(error) => failure = Some(error),
        }
        // This only ends the decoder. What it had to do is done.
        Err(StreamFailure::Cancelled)
    });
    match (failure, result) {
        (Some(error), _) | (None, Err(lzw::Failure::Read(error))) => Err(error),
        (None, Err(lzw::Failure::Stop(StreamFailure::Unsupported { .. }))) => {
            Err(bad("a file has codes of an unknown size"))
        }
        (None, Err(lzw::Failure::Stop(StreamFailure::Damaged { .. }))) => Err(bad(BAD_CODE)),
        (None, Ok(_) | Err(lzw::Failure::Stop(_))) => Ok(()),
    }
}

/// Decode `size` bytes of `method`, 1 to 9, from the next `packed` bytes of
/// `reader`.
pub(super) fn unpack(
    method: u8,
    reader: &mut BudgetReader,
    packed: u64,
    size: u64,
    sink: Sink<'_>,
) -> Result<(), ArchiveError> {
    let mut input = BufReader::with_capacity(
        CHUNK,
        Packed {
            reader,
            left: packed,
        },
    );
    let mut output = Output {
        held: Vec::new(),
        left: size,
        runs: matches!(method, 3 | 4 | 6 | 7 | 8).then_some((0, false)),
        sink,
    };
    match method {
        _ if size == 0 => {}
        1 | 2 if packed != size => return Err(invalid("a stored file has two sizes")),
        1..=3 => {
            while !output.done() {
                let bytes = input.fill_buf()?;
                let count = bytes.len();
                if count == 0 {
                    break;
                }
                output.take(bytes)?;
                input.consume(count);
            }
        }
        4 => squeezed(&mut input, &mut output)?,
        5 | 6 => crunched(&mut input, &mut output, Table::square)?,
        7 => crunched(&mut input, &mut output, Table::product)?,
        8 => {
            let Some(max_bits) = byte(&mut input)? else {
                return Err(invalid(CUT));
            };
            compressed(&mut input, u32::from(max_bits & 0x1f), &mut output)?;
        }
        9 => compressed(&mut input, 13, &mut output)?,
        _ => return Err(ArchiveError::Unsupported(format!("ARC method {method}"))),
    }
    output.send()?;
    if output.done() {
        Ok(())
    } else {
        Err(invalid(CUT))
    }
}
