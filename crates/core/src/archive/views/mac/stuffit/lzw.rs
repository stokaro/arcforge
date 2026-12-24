//! Method 2: LZW with codes of 9 to 14 bits, the lowest bit first. Code 256
//! clears the table, and the rest of its group of eight codes is unused.
use super::fork::{Io, LowBits, Stop};

const CLEAR: u32 = 256;
const FIRST: usize = 257;
/// One more than the last code of 14 bits.
const CODES: usize = 1 << 14;
/// Three tables, and the longest string, which has a byte for each entry.
pub(super) const WORKSPACE: u64 = 4 * CODES as u64 + 256;

/// The length of the code at `position`, counted from 1 after each clear.
fn width(position: u64) -> u32 {
    match position {
        0..=256 => 9,
        257..=768 => 10,
        769..=1792 => 11,
        1793..=3840 => 12,
        3841..=7936 => 13,
        _ => 14,
    }
}

pub(super) fn decode(io: &mut Io<'_, '_>) -> Result<(), Stop> {
    let mut bits = LowBits::default();
    // The string of an entry is the one of `before` and then `last`.
    let mut before = vec![0_u16; CODES];
    let mut last = vec![0_u8; CODES];
    let mut next = FIRST;
    let mut previous = None;
    let mut position = 0;
    let mut string = Vec::with_capacity(CODES);
    while io.left() > 0 {
        position += 1;
        let width = width(position);
        let code = bits.read(io, width)?;
        if code == CLEAR {
            for _ in 0..(8 - position % 8) % 8 {
                bits.read(io, width)?;
            }
            next = FIRST;
            previous = None;
            position = 0;
            continue;
        }
        // Each code but the first defines an entry until the table is full.
        let defines = previous.filter(|_| next < CODES);
        let mut at = code as usize;
        string.clear();
        if at >= next {
            // Only the entry that this code defines can be named early. It
            // ends with its own first byte, which is filled in below.
            match defines {
                Some(previous) if at == next => {
                    string.push(0);
                    at = usize::from(previous);
                }
                _ => return Err(Stop::Damaged("a code names no entry of the table")),
            }
        }
        // An entry refers to codes below it, so this ends.
        while at >= FIRST {
            string.push(last[at]);
            at = usize::from(before[at]);
        }
        let first = at as u8;
        string.push(first);
        if code as usize >= next {
            string[0] = first;
        }
        if let Some(previous) = defines {
            before[next] = previous;
            last[next] = first;
            next += 1;
        }
        previous = Some(code as u16);
        for &byte in string.iter().rev() {
            if io.left() == 0 {
                break;
            }
            io.put(byte)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::width;

    #[test]
    fn a_code_grows_where_the_description_says() {
        for (position, bits) in [
            (1, 9),
            (256, 9),
            (257, 10),
            (768, 10),
            (769, 11),
            (1792, 11),
            (1793, 12),
            (3840, 12),
            (3841, 13),
            (7936, 13),
            (7937, 14),
            (99_999, 14),
        ] {
            assert_eq!(width(position), bits, "{position}");
        }
    }
}
