//! A decoder for Unix `compress` (.Z) files, written from the behavior of
//! the classic `compress` 4.2 decoder that ncompress keeps.
//!
//! The header is `1F 9D` and a flags byte: the largest code width (9 to 16
//! bits) and block mode, which reserves code 256 to clear the table. Codes
//! are read least significant bit first, starting at 9 bits. The encoder
//! writes codes in groups of eight; when the width grows or the table is
//! cleared, it pads the current group to its full size. The decoder skips
//! that padding by rounding its bit position up to the next group boundary,
//! counted from where the current width began. A partial code at the end is
//! ignored, as `compress -d` ignores it. The format records no size and no
//! check, so a truncated file decodes to a shorter payload.

use std::io::{self, BufRead};

use super::StreamFailure;

const CLEAR: u32 = 256;
const MAX_BITS: u32 = 16;
const OUTPUT_CHUNK: usize = 64 * 1024;

pub(in crate::archive) enum Failure {
    /// Decoding stopped for a reason that already has a typed result.
    Stop(StreamFailure),
    /// Reading the input failed; the input knows why.
    Read(io::Error),
}

impl From<StreamFailure> for Failure {
    fn from(failure: StreamFailure) -> Self {
        Self::Stop(failure)
    }
}

struct Bits<'a, R: BufRead> {
    input: &'a mut R,
    accumulator: u64,
    count: u32,
    /// Bits consumed since the first code.
    position: u64,
}

impl<R: BufRead> Bits<'_, R> {
    fn byte(&mut self) -> Result<Option<u8>, Failure> {
        let available = self.input.fill_buf().map_err(Failure::Read)?;
        let Some(&byte) = available.first() else {
            return Ok(None);
        };
        self.input.consume(1);
        Ok(Some(byte))
    }

    /// The next code, or `None` when fewer than `width` bits remain.
    fn code(&mut self, width: u32) -> Result<Option<u32>, Failure> {
        while self.count < width {
            let Some(byte) = self.byte()? else {
                return Ok(None);
            };
            self.accumulator |= u64::from(byte) << self.count;
            self.count += 8;
        }
        let code = (self.accumulator & ((1 << width) - 1)) as u32;
        self.accumulator >>= width;
        self.count -= width;
        self.position += u64::from(width);
        Ok(Some(code))
    }

    /// Skip to the next boundary of a group of eight `width`-bit codes,
    /// counted from `base`. Stops early at the end of the input.
    fn align(&mut self, base: u64, width: u32) -> Result<(), Failure> {
        let group = u64::from(width) * 8;
        let offset = (self.position - base) % group;
        let mut skip = if offset == 0 { 0 } else { group - offset };
        while skip > 0 {
            if self.count == 0 {
                let Some(byte) = self.byte()? else {
                    return Ok(());
                };
                self.accumulator = u64::from(byte);
                self.count = 8;
            }
            let take = skip.min(u64::from(self.count)) as u32;
            self.accumulator >>= take;
            self.count -= take;
            self.position += u64::from(take);
            skip -= u64::from(take);
        }
        Ok(())
    }
}

/// Decode a whole `.Z` stream, passing output to `write` in chunks.
pub(super) fn decode<R: BufRead>(
    input: &mut R,
    write: &mut dyn FnMut(&[u8]) -> Result<(), StreamFailure>,
) -> Result<u64, Failure> {
    let mut header = [0; 3];
    for byte in &mut header {
        let available = input.fill_buf().map_err(Failure::Read)?;
        let Some(&next) = available.first() else {
            return Err(StreamFailure::Truncated.into());
        };
        *byte = next;
        input.consume(1);
    }
    if header[..2] != [0x1f, 0x9d] {
        return Err(
            StreamFailure::damaged("the file does not start with a compress signature").into(),
        );
    }
    if header[2] & 0x60 != 0 {
        return Err(StreamFailure::damaged("the compress header sets reserved flags").into());
    }
    decode_codes(
        input,
        u32::from(header[2] & 0x1f),
        header[2] & 0x80 != 0,
        write,
    )
}

/// Decode codes of up to `max_bits` bits without the header before them, as
/// ARC keeps them. `block_mode` reserves code 256 to clear the table.
pub(in crate::archive) fn decode_codes<R: BufRead>(
    input: &mut R,
    max_bits: u32,
    block_mode: bool,
    write: &mut dyn FnMut(&[u8]) -> Result<(), StreamFailure>,
) -> Result<u64, Failure> {
    if !(9..=MAX_BITS).contains(&max_bits) {
        return Err(StreamFailure::Unsupported {
            detail: format!(
                "compress codes of up to {max_bits} bits are not supported; 9 to 16 are"
            ),
        }
        .into());
    }
    let first_free = if block_mode { CLEAR + 1 } else { CLEAR };
    let max_max_code = 1_u32 << max_bits;
    let mut prefix = vec![0_u16; max_max_code as usize];
    let mut suffix = vec![0_u8; max_max_code as usize];
    for (index, value) in suffix.iter_mut().enumerate().take(256) {
        *value = index as u8;
    }
    let mut bits = Bits {
        input,
        accumulator: 0,
        count: 0,
        position: 0,
    };
    let mut width = 9;
    let mut base = 0_u64;
    let mut max_code = (1 << width) - 1;
    let mut free = first_free;
    let mut old: Option<u32> = None;
    let mut last_byte = 0_u8;
    let mut stack = Vec::with_capacity(max_max_code as usize);
    let mut out = Vec::with_capacity(OUTPUT_CHUNK);
    let mut total = 0_u64;
    loop {
        if free > max_code {
            bits.align(base, width)?;
            base = bits.position;
            width += 1;
            max_code = if width == max_bits {
                max_max_code
            } else {
                (1 << width) - 1
            };
        }
        let Some(code) = bits.code(width)? else {
            break;
        };
        let Some(previous) = old else {
            if code >= 256 {
                return Err(StreamFailure::damaged("the first compress code is not a byte").into());
            }
            last_byte = code as u8;
            out.push(last_byte);
            old = Some(code);
            continue;
        };
        if code == CLEAR && block_mode {
            free = first_free - 1;
            bits.align(base, width)?;
            base = bits.position;
            width = 9;
            max_code = (1 << width) - 1;
            continue;
        }
        let mut current = code;
        if code >= free {
            if code > free {
                return Err(StreamFailure::damaged(
                    "a compress code names an entry that does not exist",
                )
                .into());
            }
            stack.push(last_byte);
            current = previous;
        }
        while current >= 256 {
            stack.push(suffix[current as usize]);
            current = u32::from(prefix[current as usize]);
        }
        last_byte = suffix[current as usize];
        stack.push(last_byte);
        out.extend(stack.drain(..).rev());
        if free < max_max_code {
            prefix[free as usize] = previous as u16;
            suffix[free as usize] = last_byte;
            free += 1;
        }
        old = Some(code);
        if out.len() >= OUTPUT_CHUNK {
            total += out.len() as u64;
            write(&out)?;
            out.clear();
        }
    }
    total += out.len() as u64;
    write(&out)?;
    Ok(total)
}
