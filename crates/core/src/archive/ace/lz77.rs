//! The matches of ACE, and the bytes they refer to. Ported from acefile; see
//! `docs/reference/acefile.md`.

use super::bits::{Bits, Tree};
use super::blocks::Mode;
use super::invalid;
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;

/// The farthest a match can reach back. A real archive has matches that go
/// back farther than the dictionary that its header names, so that number is
/// not used.
pub(super) const DICTIONARY: usize = 1 << DISTANCE_BITS;
const DISTANCE_BITS: usize = 22;

const LONGEST_CODE: u32 = 11;
/// After the 256 bytes: a match at one of the last distances.
const RECENT: u16 = 256;
/// A match at a new distance of 0 to 22 bits.
const DISTANCE: u16 = RECENT + 4;
/// The kind of the next block follows.
const MODE: u16 = DISTANCE + DISTANCE_BITS as u16 + 1;
const SYMBOLS: usize = MODE as usize + 1;
const LENGTHS: usize = 255;
/// Matches at least this far back are one byte longer than their code.
const FAR: u32 = 256;
const FARTHER: u32 = 8192;

/// The last bytes of a file, or of a solid archive. It takes memory only as
/// it fills.
#[derive(Default)]
pub(super) struct Dictionary {
    ring: Vec<u8>,
    at: usize,
    /// How many bytes it was given.
    pub given: u64,
}

impl Dictionary {
    pub fn clear(&mut self) {
        self.ring.clear();
        self.at = 0;
        self.given = 0;
    }

    pub fn extend(&mut self, bytes: &[u8]) {
        self.given += bytes.len() as u64;
        let bytes = &bytes[bytes.len().saturating_sub(DICTIONARY)..];
        let (grown, rest) = bytes.split_at(bytes.len().min(DICTIONARY - self.ring.len()));
        self.ring.extend_from_slice(grown);
        if rest.is_empty() {
            return;
        }
        let (first, second) = rest.split_at(rest.len().min(DICTIONARY - self.at));
        self.ring[self.at..self.at + first.len()].copy_from_slice(first);
        self.ring[..second.len()].copy_from_slice(second);
        self.at = (self.at + rest.len()) % DICTIONARY;
    }

    /// `length` more bytes that nobody knows, after damaged data. Zeros keep
    /// the distances of later files right.
    pub fn extend_unknown(&mut self, length: u64) {
        let zeros = [0; 4096];
        let mut left = usize::try_from(length).map_or(DICTIONARY, |left| left.min(DICTIONARY));
        while left > 0 {
            let count = left.min(zeros.len());
            self.extend(&zeros[..count]);
            left -= count;
        }
    }

    #[inline]
    fn push(&mut self, byte: u8) {
        self.given += 1;
        if self.ring.len() < DICTIONARY {
            self.ring.push(byte);
        } else {
            self.ring[self.at] = byte;
            self.at = (self.at + 1) % DICTIONARY;
        }
    }

    /// Repeat `length` bytes from `distance` back, also into `output`.
    /// `false` when there are not that many.
    #[inline]
    fn repeat(&mut self, distance: usize, length: usize, output: &mut Vec<u8>) -> bool {
        let held = self.ring.len();
        if distance > held {
            return false;
        }
        let start = output.len();
        // The bytes that are there, and then what was just added again.
        let from = (self.at + held - distance) % held;
        let known = length.min(distance);
        let first = known.min(held - from);
        output.extend_from_slice(&self.ring[from..from + first]);
        output.extend_from_slice(&self.ring[..known - first]);
        while output.len() - start < length {
            let done = output.len() - start;
            let count = done.min(length - done);
            output.extend_from_within(start..start + count);
        }
        self.extend(&output[start..]);
        true
    }
}

/// Decodes the matches of one file. Each file has trees of its own.
#[derive(Default)]
pub(super) struct Matches {
    main: Tree,
    lengths: Tree,
    /// How many symbols the trees are still for.
    symbols: u32,
    /// The last distances, the newest at the end.
    recent: [u32; 4],
}

impl Matches {
    /// Decode bytes into `output` until there are `left` more or a good
    /// piece of them, or until the kind of the block changes.
    pub fn read(
        &mut self,
        bits: &mut Bits<'_>,
        dictionary: &mut Dictionary,
        left: u64,
        output: &mut Vec<u8>,
    ) -> Result<Option<Mode>, ArchiveError> {
        let start = output.len();
        let left = usize::try_from(left).unwrap_or(usize::MAX);
        while output.len() - start < left.min(CHUNK / 2) {
            if self.symbols == 0 {
                self.main = Tree::read(bits, LONGEST_CODE, SYMBOLS)?;
                self.lengths = Tree::read(bits, LONGEST_CODE, LENGTHS)?;
                self.symbols = bits.read(15)?;
                if self.symbols == 0 {
                    return Err(invalid("a block in the data of a file is empty"));
                }
            }
            self.symbols -= 1;
            let symbol = self.main.symbol(bits)?;
            if let Ok(byte) = u8::try_from(symbol) {
                dictionary.push(byte);
                output.push(byte);
                continue;
            }
            if symbol == MODE {
                return Mode::read(bits).map(Some);
            }
            let (distance, shortest) = if symbol < DISTANCE {
                let back = usize::from(symbol - RECENT);
                self.recent[3 - back..].rotate_left(1);
                (self.recent[3], if back > 1 { 3 } else { 2 })
            } else if symbol < MODE {
                let distance = bits.known_width(u32::from(symbol - DISTANCE))?;
                self.recent.rotate_left(1);
                self.recent[3] = distance;
                let shortest = match distance {
                    0..FAR => 2,
                    FAR..FARTHER => 3,
                    _ => 4,
                };
                (distance, shortest)
            } else {
                return Err(invalid("the data of a file has a code with no meaning"));
            };
            let length = usize::from(self.lengths.symbol(bits)?) + shortest;
            if length > left - (output.len() - start) {
                return Err(invalid("the data of a file is longer than its size"));
            }
            if !dictionary.repeat(distance as usize + 1, length, output) {
                return Err(invalid(
                    "the data of a file refers to bytes before its start",
                ));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dictionary_keeps_its_last_bytes_across_its_end() {
        let mut dictionary = Dictionary::default();
        let mut model = Vec::new();
        let mut output = Vec::new();
        let mut state = 7_u32;
        let mut next = |below: usize| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 8) as usize % below
        };
        while model.len() < DICTIONARY * 2 + 1000 {
            match next(4) {
                0 => {
                    let byte = next(256) as u8;
                    dictionary.push(byte);
                    model.push(byte);
                }
                1 => {
                    let bytes: Vec<u8> = (0..next(70_000)).map(|n| (n / 3) as u8).collect();
                    dictionary.extend(&bytes);
                    model.extend_from_slice(&bytes);
                }
                _ if model.is_empty() => {}
                _ => {
                    let most = model.len().min(DICTIONARY);
                    let distance = match next(3) {
                        0 => 1 + next(most.min(9)),
                        1 => most - next(most.min(9)),
                        _ => 1 + next(most),
                    };
                    let length = 1 + next(259);
                    output.clear();
                    assert!(dictionary.repeat(distance, length, &mut output));
                    for _ in 0..length {
                        model.push(model[model.len() - distance]);
                    }
                    assert_eq!(output, model[model.len() - length..], "{distance} {length}");
                }
            }
        }
        assert_eq!(dictionary.ring.len(), DICTIONARY);
        assert!(!dictionary.repeat(DICTIONARY + 1, 1, &mut output));
        dictionary.clear();
        assert!(!dictionary.repeat(1, 1, &mut output));
        dictionary.extend_unknown(u64::MAX);
        assert_eq!(dictionary.ring, vec![0; DICTIONARY]);
    }
}
