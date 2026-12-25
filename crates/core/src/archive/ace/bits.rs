//! The bits of the packed data, and the Huffman codes in them. Ported from
//! acefile; see `docs/reference/acefile.md`.

use std::io::{self, Read};

use super::invalid;
use crate::archive::ArchiveError;

const BUFFER: usize = 32 * 1024;
/// Zero bits that a decoder may look at after the end of the data.
const PAST_END: u32 = 64;

/// Bits from the highest down, out of words of 32 bits with the lowest byte
/// first.
pub(super) struct Bits<'a> {
    input: &'a mut dyn Read,
    buffer: Vec<u8>,
    at: usize,
    filled: usize,
    /// The next bits, from the highest down.
    held: u64,
    count: u32,
    /// How many of the held bits are not from the data.
    invented: u32,
}

impl<'a> Bits<'a> {
    pub fn new(input: &'a mut dyn Read) -> Self {
        Self {
            input,
            buffer: vec![0; BUFFER],
            at: 0,
            filled: 0,
            held: 0,
            count: 0,
            invented: 0,
        }
    }

    /// The next word, or `None` at the end of the data.
    fn word(&mut self) -> io::Result<Option<u32>> {
        if self.filled - self.at < 4 {
            self.buffer.copy_within(self.at..self.filled, 0);
            self.filled -= self.at;
            self.at = 0;
            while self.filled < 4 {
                match self.input.read(&mut self.buffer[self.filled..]) {
                    // A last word that is cut short has no bits to give.
                    Ok(0) => return Ok(None),
                    Ok(count) => self.filled += count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error),
                }
            }
        }
        let word = &self.buffer[self.at..self.at + 4];
        let word = u32::from_le_bytes([word[0], word[1], word[2], word[3]]);
        self.at += 4;
        Ok(Some(word))
    }

    #[inline]
    fn fill(&mut self, count: u32) -> Result<(), ArchiveError> {
        while self.count < count {
            let word = self.word()?;
            if word.is_none() {
                self.invented += 32;
                if self.invented > PAST_END {
                    return Err(invalid("the data of a file is cut short"));
                }
            }
            self.held |= u64::from(word.unwrap_or(0)) << (32 - self.count);
            self.count += 32;
        }
        Ok(())
    }

    /// The next `count` bits, 1 to 32, without going on.
    #[inline]
    pub fn peek(&mut self, count: u32) -> Result<u32, ArchiveError> {
        self.fill(count)?;
        Ok((self.held >> (64 - count)) as u32)
    }

    #[inline]
    pub fn skip(&mut self, count: u32) -> Result<(), ArchiveError> {
        self.fill(count)?;
        self.held <<= count;
        self.count -= count;
        if self.count < self.invented {
            return Err(invalid("the data of a file is cut short"));
        }
        Ok(())
    }

    /// The next `count` bits, at most 32.
    #[inline]
    pub fn read(&mut self, count: u32) -> Result<u32, ArchiveError> {
        if count == 0 {
            return Ok(0);
        }
        let value = self.peek(count)?;
        self.skip(count)?;
        Ok(value)
    }

    /// A number of `width` bits, whose highest bit is always set and is not
    /// in the data.
    #[inline]
    pub fn known_width(&mut self, width: u32) -> Result<u32, ArchiveError> {
        match width {
            0 | 1 => Ok(width),
            _ => Ok(1 << (width - 1) | self.read(width - 1)?),
        }
    }

    /// A Golomb-Rice code with `low` bits after the part that counts ones.
    /// `most` is the largest value that can be right.
    #[inline]
    pub fn golomb_rice(&mut self, low: u32, most: u32) -> Result<u32, ArchiveError> {
        let mut value = self.read(low)?;
        while self.read(1)? == 1 {
            value = value
                .checked_add(1 << low)
                .filter(|&value| value <= most)
                .ok_or_else(|| invalid("a number in the data of a file is too large"))?;
        }
        Ok(value)
    }
}

/// The widths of the codes of a tree are packed with codes of their own.
const WIDTH_BITS: u32 = 3;
const LONGEST_WIDTH_CODE: u32 = (1 << WIDTH_BITS) - 1;

/// A table with a symbol and the width of its code for each value of the
/// longest code.
#[derive(Default)]
pub(super) struct Tree {
    /// The symbol, and the width in the lowest 4 bits.
    codes: Vec<u16>,
    longest: u32,
}

/// Sort `items` by their widths, the largest first. Codes depend on the
/// order of equal widths, so this must swap as the sort of ACE does.
fn sort(items: &mut [(u8, u16)]) {
    let last = items.len() - 1;
    let middle = items[last].0;
    // The ends of the two parts; the right end can fall before the start.
    let (mut left, mut right) = (0_usize, last as isize);
    loop {
        while items[left].0 > middle {
            left += 1;
        }
        while items[right as usize].0 < middle {
            right -= 1;
        }
        if left as isize <= right {
            items.swap(left, right as usize);
            left += 1;
            right -= 1;
        }
        if left as isize >= right {
            break;
        }
    }
    if right > 0 {
        sort_part(&mut items[..=right as usize]);
    }
    if left < last {
        sort_part(&mut items[left..]);
    }
}

fn sort_part(items: &mut [(u8, u16)]) {
    match items {
        [one, two] => {
            if one.0 < two.0 {
                std::mem::swap(one, two);
            }
        }
        items => sort(items),
    }
}

impl Tree {
    fn new(widths: &[u8], longest: u32) -> Result<Self, ArchiveError> {
        let mut sorted: Vec<(u8, u16)> = widths.iter().copied().zip(0..).collect();
        sort(&mut sorted);
        let used = sorted.iter().take_while(|(width, _)| *width != 0).count();
        if used < 2 {
            // A lone symbol has a code of one bit, which can be either.
            return Ok(Self {
                codes: vec![sorted[0].1 << 4 | 1; 1 << longest],
                longest,
            });
        }
        let mut codes = Vec::with_capacity(1 << longest);
        for &(width, symbol) in sorted[..used].iter().rev() {
            let width = u32::from(width);
            if width > longest {
                return Err(invalid("a code in the data of a file is too long"));
            }
            let count = 1_usize << (longest - width);
            if codes.len() + count > 1 << longest {
                return Err(invalid("the codes in the data of a file do not fit"));
            }
            codes.resize(codes.len() + count, symbol << 4 | width as u16);
        }
        Ok(Self { codes, longest })
    }

    /// Read a tree for symbols below `symbols`, with codes of at most
    /// `longest` bits.
    pub fn read(bits: &mut Bits<'_>, longest: u32, symbols: usize) -> Result<Self, ArchiveError> {
        let count = (bits.read(9)? as usize + 1).min(symbols + 1);
        let lower = bits.read(4)? as u8;
        let upper = bits.read(4)? as u8;
        let mut widths = [0; 16];
        let widths = &mut widths[..=usize::from(upper)];
        for width in widths.iter_mut() {
            *width = bits.read(WIDTH_BITS)? as u8;
        }
        let packed = Self::new(widths, LONGEST_WIDTH_CODE)?;
        let mut widths = Vec::with_capacity(count);
        while widths.len() < count {
            let symbol = packed.symbol(bits)? as u8;
            if symbol < upper {
                widths.push(symbol);
            } else {
                let zeros = bits.read(4)? as usize + 4;
                widths.resize((widths.len() + zeros).min(count), 0);
            }
        }
        // Each width is stored as the difference from the one before it.
        let mut before = 0;
        for width in &mut widths {
            if upper > 0 {
                before = (*width + before) % upper;
                *width = before;
            }
        }
        for width in widths.iter_mut().filter(|width| **width > 0) {
            *width += lower;
        }
        Self::new(&widths, longest)
    }

    #[inline]
    pub fn symbol(&self, bits: &mut Bits<'_>) -> Result<u16, ArchiveError> {
        let code = bits.peek(self.longest)?;
        let Some(&found) = self.codes.get(code as usize) else {
            return Err(invalid("the data of a file has a code with no meaning"));
        };
        bits.skip(u32::from(found & 15))?;
        Ok(found >> 4)
    }

    /// The code of `symbol` and its width, for a test that packs data.
    #[cfg(test)]
    pub fn code(&self, symbol: u16) -> Option<(u32, u32)> {
        let at = self.codes.iter().position(|code| code >> 4 == symbol)?;
        let width = u32::from(self.codes[at] & 15);
        Some((at as u32 >> (self.longest - width), width))
    }

    #[cfg(test)]
    pub fn of_widths(widths: &[u8], longest: u32) -> Self {
        Self::new(widths, longest).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bits of the example in the documentation of acefile.
    #[test]
    fn bits_come_from_words_with_the_lowest_byte_first() {
        let mut data = &b"01234567"[..];
        let mut bits = Bits::new(&mut data);
        assert_eq!(bits.peek(31).unwrap(), 429_463_704);
        assert_eq!(bits.read(31).unwrap(), 429_463_704);
        bits.skip(3).unwrap();
        assert_eq!(bits.read(5).unwrap(), 27);
        assert_eq!(bits.golomb_rice(3, 100).unwrap(), 20);
        assert_eq!(bits.golomb_rice(2, 100).unwrap(), 3);
        assert_eq!(bits.known_width(10).unwrap(), 618);
        assert_eq!(bits.read(7).unwrap(), 52);
        // Looking past the end is no error, and going there is one.
        assert_eq!(bits.peek(31).unwrap(), 0);
        assert!(bits.read(1).is_err());
        assert!(Bits::new(&mut &b"012"[..]).read(1).is_err());
    }

    #[test]
    fn equal_widths_are_ordered_as_ace_orders_them() {
        let mut items: Vec<(u8, u16)> = [1, 0, 0, 1, 2, 0, 0].into_iter().zip(0..).collect();
        sort(&mut items);
        assert_eq!(
            items,
            [(2, 4), (1, 0), (1, 3), (0, 5), (0, 6), (0, 2), (0, 1)]
        );
    }
}
