//! The compression of the UEFI specification, chapter "Compression Algorithm
//! Specification": Huffman codes for bytes and for repeated strings, in blocks
//! with codes of their own. EFI 1.1 stores the length of a position code in
//! four bits. The variant of Tiano has five, for a larger window.
use super::{ArchiveError, dword, invalid};

/// Bytes, and lengths from 3 to 256.
const SYMBOLS: usize = 256 + 254;
const SHORTEST: usize = 3;
/// The codes for the lengths of the other codes.
const LENGTHS: usize = 19;
/// How often a long decode looks whether it has to stop.
const CHECKED: usize = 64 * 1024;

fn damaged() -> ArchiveError {
    invalid("the compressed data are damaged")
}

/// The compressed bytes in `input` and the size of what they become.
pub(super) fn sizes(input: &[u8]) -> Result<(&[u8], usize), ArchiveError> {
    if input.len() < 8 {
        return Err(invalid("the compressed data are too short"));
    }
    let packed = input
        .get(8..8 + dword(input, 0) as usize)
        .ok_or_else(|| invalid("the compressed data are too short"))?;
    Ok((packed, dword(input, 4) as usize))
}

pub(super) fn decode(
    packed: &[u8],
    output: &mut [u8],
    position_bits: u32,
    check: impl Fn() -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    let mut bits = Bits {
        input: packed,
        at: 0,
    };
    let (mut symbols, mut positions) = (Codes::default(), Codes::default());
    let mut left = 0;
    let mut at = 0;
    let mut checked = 0;
    while at < output.len() {
        if at >= checked {
            check()?;
            checked = at + CHECKED;
        }
        if left == 0 {
            left = bits.take(16)?;
            if left == 0 {
                return Err(damaged());
            }
            let lengths = short_codes(&mut bits, LENGTHS, 5, true)?;
            symbols = symbol_codes(&mut bits, &lengths)?;
            positions = short_codes(&mut bits, 1 << position_bits, position_bits, false)?;
        }
        left -= 1;
        let symbol = symbols.next(&mut bits)?;
        if symbol < 256 {
            output[at] = symbol as u8;
            at += 1;
            continue;
        }
        let len = symbol - 256 + SHORTEST;
        let distance = match positions.next(&mut bits)? {
            code @ (0 | 1) => code,
            code => (1 << (code - 1)) + bits.take(code as u32 - 1)?,
        } + 1;
        if distance > at || len > output.len() - at {
            return Err(damaged());
        }
        for i in at..at + len {
            output[i] = output[i - distance];
        }
        at += len;
    }
    Ok(())
}

/// Bits from the highest one of each byte on.
struct Bits<'a> {
    input: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: u32) -> Result<usize, ArchiveError> {
        let mut value = 0;
        for _ in 0..count {
            let byte = self.input.get(self.at / 8).ok_or_else(damaged)?;
            value = value << 1 | usize::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Ok(value)
    }
}

/// Codes of 1 to 16 bits, which follow from their lengths alone.
#[derive(Default)]
struct Codes {
    /// How many codes there are of each length.
    counts: [usize; 17],
    /// The symbols in the order of their codes.
    sorted: Vec<u16>,
    /// The symbol that needs no code, because it is the only one.
    only: Option<usize>,
}

impl Codes {
    fn only(symbol: usize) -> Self {
        Self {
            only: Some(symbol),
            ..Self::default()
        }
    }

    fn new(lengths: &[u8]) -> Result<Self, ArchiveError> {
        let mut codes = Self::default();
        for &len in lengths {
            *codes.counts.get_mut(usize::from(len)).ok_or_else(damaged)? += 1;
        }
        codes.counts[0] = 0;
        // Every sequence of bits has to mean something.
        let used: usize = (1..=16).map(|len| codes.counts[len] << (16 - len)).sum();
        if used != 1 << 16 {
            return Err(damaged());
        }
        for len in 1..=16u8 {
            let symbols = lengths.iter().enumerate();
            let symbols = symbols.filter(|(_, other)| **other == len);
            codes
                .sorted
                .extend(symbols.map(|(symbol, _)| symbol as u16));
        }
        Ok(codes)
    }

    fn next(&self, bits: &mut Bits<'_>) -> Result<usize, ArchiveError> {
        if let Some(symbol) = self.only {
            return Ok(symbol);
        }
        let (mut code, mut first, mut index) = (0, 0, 0);
        for count in &self.counts[1..] {
            code = code << 1 | bits.take(1)?;
            first <<= 1;
            if code < first + count {
                return self
                    .sorted
                    .get(index + code - first)
                    .map(|symbol| usize::from(*symbol))
                    .ok_or_else(damaged);
            }
            first += count;
            index += count;
        }
        Err(damaged())
    }
}

/// Codes whose lengths are stored in three bits, or more when all of these are
/// set. With `gap` a number of codes without a use can follow the third one.
fn short_codes(
    bits: &mut Bits<'_>,
    most: usize,
    width: u32,
    gap: bool,
) -> Result<Codes, ArchiveError> {
    let count = bits.take(width)?;
    if count == 0 {
        return Ok(Codes::only(bits.take(width)?));
    }
    let mut lengths = Vec::with_capacity(most);
    while lengths.len() < count {
        let mut len = bits.take(3)?;
        if len == 7 {
            while bits.take(1)? == 1 {
                len += 1;
                if len > 16 {
                    return Err(damaged());
                }
            }
        }
        lengths.push(len as u8);
        if gap && lengths.len() == 3 {
            let unused = bits.take(2)?;
            lengths.resize(3 + unused, 0);
        }
    }
    if lengths.len() > most {
        return Err(damaged());
    }
    Codes::new(&lengths)
}

/// The codes for bytes and lengths. The code lengths have codes themselves,
/// and three of these stand for symbols without a use.
fn symbol_codes(bits: &mut Bits<'_>, lengths: &Codes) -> Result<Codes, ArchiveError> {
    let count = bits.take(9)?;
    if count == 0 {
        return Ok(Codes::only(bits.take(9)?));
    }
    if count > SYMBOLS {
        return Err(damaged());
    }
    let mut found: Vec<u8> = Vec::with_capacity(SYMBOLS);
    while found.len() < count {
        let unused = match lengths.next(bits)? {
            0 => 1,
            1 => bits.take(4)? + 3,
            2 => bits.take(9)? + 20,
            len => {
                found.push(len as u8 - 2);
                continue;
            }
        };
        if unused > SYMBOLS - found.len() {
            return Err(damaged());
        }
        found.resize(found.len() + unused, 0);
    }
    Codes::new(&found)
}
