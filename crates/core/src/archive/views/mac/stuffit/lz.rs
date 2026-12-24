//! Method 13: matches in a window of 64 KiB with Huffman codes, the lowest
//! bit first. One code follows a literal and another one a match. The codes
//! are one of five fixed sets, or the fork starts with their lengths.
#[path = "lz_tables.rs"]
mod tables;

use super::fork::{Io, LowBits, Stop};
use tables::{COMMANDS, SETS};

/// 256 literals, 64 lengths of a match and the end of the data.
const SYMBOLS: usize = 321;
const LONGEST: usize = 31;
/// The farthest that a match can reach back.
const WINDOW: usize = 1 << 16;
/// The window and three codes.
pub(super) const WORKSPACE: u64 = WINDOW as u64 + 8 * 1024;

/// A code whose words are in the order of their length and then of their
/// symbol. It is as large as its symbols are many, not as its words are long.
struct Code {
    symbols: Vec<u16>,
    /// For each length, the first word, the number of words, and where the
    /// symbol of the first one is.
    first: [u32; LONGEST + 1],
    count: [u32; LONGEST + 1],
    start: [u32; LONGEST + 1],
    longest: usize,
    /// One past the last word. The bits after it lead to no symbol.
    end: u64,
}

impl Code {
    /// The code with these word lengths by symbol, 0 for one without a word.
    fn new(lengths: &[u8]) -> Result<Self, Stop> {
        let mut count = [0_u32; LONGEST + 1];
        let mut taken = 0_u64;
        for &length in lengths.iter().filter(|&&length| length != 0) {
            count[usize::from(length)] += 1;
            taken += 1 << (LONGEST - usize::from(length));
        }
        if taken > 1 << LONGEST {
            return Err(Stop::Damaged("a code has more words than fit"));
        }
        let mut code = Self {
            symbols: Vec::with_capacity(lengths.len()),
            first: [0; LONGEST + 1],
            count,
            start: [0; LONGEST + 1],
            longest: 0,
            end: 0,
        };
        let mut next = 0_u64;
        for length in 1..=LONGEST {
            code.first[length] = next as u32;
            code.start[length] = code.symbols.len() as u32;
            if count[length] != 0 {
                next += u64::from(count[length]);
                code.longest = length;
                code.end = next;
                code.symbols.extend(
                    lengths
                        .iter()
                        .enumerate()
                        .filter(|&(_, &of)| usize::from(of) == length)
                        .map(|(symbol, _)| symbol as u16),
                );
            }
            next *= 2;
        }
        Ok(code)
    }

    fn read(&self, io: &mut Io<'_, '_>, bits: &mut LowBits) -> Result<u32, Stop> {
        let mut word = 0;
        for length in 1..=self.longest {
            // The first bit read is the highest one of the word.
            word = word << 1 | bits.read(io, 1)?;
            let rank = word.wrapping_sub(self.first[length]);
            if rank < self.count[length] {
                return Ok(self.symbols[(self.start[length] + rank) as usize].into());
            }
            if u64::from(word) << (self.longest - length) >= self.end {
                break;
            }
        }
        Err(Stop::Damaged("its bits are no word of the code"))
    }
}

fn read_command(io: &mut Io<'_, '_>, bits: &mut LowBits) -> Result<usize, Stop> {
    let mut word = 0;
    for length in 1..=12 {
        word = word << 1 | bits.read(io, 1)? as u16;
        if let Some(command) = COMMANDS.iter().position(|&code| code == (length, word)) {
            return Ok(command);
        }
    }
    Err(Stop::Damaged("the description of a code is wrong"))
}

/// The word lengths of a code with `count` symbols.
fn read_lengths(io: &mut Io<'_, '_>, bits: &mut LowBits, count: usize) -> Result<Vec<u8>, Stop> {
    let mut lengths = Vec::with_capacity(count);
    // It may go below 1, which means no word, and come back.
    let mut current = 0_i32;
    while lengths.len() < count {
        let mut repeat = 1;
        match read_command(io, bits)? {
            command @ 0..=30 => current = command as i32 + 1,
            31 => current = -1,
            32 => current += 1,
            33 => current -= 1,
            34 => repeat = bits.read(io, 1)? as usize + 1,
            35 => repeat = bits.read(io, 3)? as usize + 3,
            _ => repeat = bits.read(io, 6)? as usize + 11,
        }
        if current > LONGEST as i32 {
            return Err(Stop::Damaged("a word of a code is too long"));
        }
        if repeat > count - lengths.len() {
            return Err(Stop::Damaged("a code has too many symbols"));
        }
        let length = u8::try_from(current).unwrap_or(0);
        lengths.resize(lengths.len() + repeat, length);
    }
    Ok(lengths)
}

pub(super) fn decode(io: &mut Io<'_, '_>) -> Result<(), Stop> {
    let mut bits = LowBits::default();
    let header = bits.read(io, 8)?;
    let (literal, matched, distance) = if header >> 4 == 0 {
        let literal = Code::new(&read_lengths(io, &mut bits, SYMBOLS)?)?;
        let matched = if header & 8 == 0 {
            Some(Code::new(&read_lengths(io, &mut bits, SYMBOLS)?)?)
        } else {
            None
        };
        let distances = 10 + (header & 7) as usize;
        let distance = Code::new(&read_lengths(io, &mut bits, distances)?)?;
        (literal, matched, distance)
    } else {
        let set = SETS
            .get((header >> 4) as usize - 1)
            .ok_or(Stop::Damaged("it names an unknown set of codes"))?;
        (
            Code::new(set.literal)?,
            Some(Code::new(set.matched)?),
            Code::new(set.distance)?,
        )
    };
    let matched = matched.as_ref().unwrap_or(&literal);

    let mut window = vec![0_u8; WINDOW];
    let mut at = 0;
    let mut code = &literal;
    while io.left() > 0 {
        let symbol = code.read(io, &mut bits)?;
        if symbol < 256 {
            let byte = symbol as u8;
            window[at] = byte;
            at = (at + 1) % WINDOW;
            io.put(byte)?;
            code = &literal;
            continue;
        }
        let length = match symbol {
            256..=317 => symbol - 253,
            318 => bits.read(io, 10)? + 65,
            319 => bits.read(io, 15)? + 65,
            _ => return Err(Stop::Damaged("it unpacks to less than its size")),
        };
        // At most 17 symbols, so at most 15 more bits and 65,536 bytes back.
        let slot = distance.read(io, &mut bits)?;
        let back = if slot < 2 {
            slot + 1
        } else {
            (1 << (slot - 1)) + bits.read(io, slot - 1)? + 1
        } as usize;
        if back as u64 > io.written() {
            return Err(Stop::Damaged("a match starts before the data"));
        }
        for _ in 0..u64::from(length).min(io.left()) {
            let byte = window[(at + WINDOW - back) % WINDOW];
            window[at] = byte;
            at = (at + 1) % WINDOW;
            io.put(byte)?;
        }
        code = matched;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::fork::crc16;
    use super::{COMMANDS, Code, SETS};

    /// How much of the space for words a code takes, in parts of 2^31.
    fn taken(lengths: &[u8]) -> u64 {
        lengths
            .iter()
            .filter(|&&length| length != 0)
            .map(|&length| 1 << (31 - length))
            .sum()
    }

    /// One wrong number in a table would leave a gap or an overlap.
    #[test]
    fn the_fixed_codes_are_complete() {
        // The checksums of the tables in the description of the format.
        let checksums = [
            [0x11A2, 0x9CA6, 0x83A0],
            [0x4F80, 0x2D2A, 0x0DB1],
            [0x6E00, 0xD3F9, 0xC48D],
            [0x43F3, 0x05E8, 0x4C75],
            [0x1716, 0x80D1, 0x3144],
        ];
        for (number, (set, checksums)) in SETS.iter().zip(checksums).enumerate() {
            let tables = [&set.literal[..], &set.matched[..], set.distance];
            assert_eq!(tables.map(|table| crc16(0, table)), checksums, "{number}");
            for lengths in tables {
                assert_eq!(taken(lengths), 1 << 31, "{number}");
                let code = Code::new(lengths).ok().unwrap();
                assert_eq!(code.symbols.len(), lengths.len());
            }
        }
        let lengths: Vec<u8> = COMMANDS.iter().map(|&(length, _)| length).collect();
        assert_eq!(taken(&lengths), 1 << 31);
        for (at, &(length, word)) in COMMANDS.iter().enumerate() {
            for &(other, longer) in &COMMANDS[at + 1..] {
                let short = length.min(other);
                assert_ne!(word >> (length - short), longer >> (other - short));
            }
        }
    }
}
