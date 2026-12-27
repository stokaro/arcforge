//! Files that COMPRESS.EXE of MS-DOS and Windows wrote, and that LZEXPAND.DLL
//! reads: `SZDD`. Written from the description at
//! <https://www.cabextract.org.uk/libmspack/doc/szdd_kwaj_format.html>.

use std::io::BufRead as _;

use super::super::{
    CHUNK, Input, Output, SZDD_HEADER, SZDD_MAGIC, SZDD_WINDOW, StreamFailure, pass_end,
};

fn byte(input: &mut Input<'_>) -> Result<u8, StreamFailure> {
    let byte = *input.available()?.first().ok_or(StreamFailure::Truncated)?;
    input.consume(1);
    Ok(byte)
}

struct Window {
    bytes: [u8; SZDD_WINDOW],
    at: usize,
    /// What was decoded and not yet written.
    data: Vec<u8>,
    /// What is still to decode.
    left: u32,
}

impl Window {
    /// A last copy can go past the end of the data.
    fn put(&mut self, value: u8) {
        if self.left > 0 {
            self.bytes[self.at] = value;
            self.at = (self.at + 1) % SZDD_WINDOW;
            self.data.push(value);
            self.left -= 1;
        }
    }
}

pub(super) fn decode(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
) -> Result<(u64, bool), StreamFailure> {
    let mut head = [0; SZDD_HEADER];
    input.read_exact_or_truncated(&mut head)?;
    if head[..8] != SZDD_MAGIC {
        return Err(StreamFailure::damaged(
            "the file does not start with an SZDD header",
        ));
    }
    if head[8] != b'A' {
        return Err(StreamFailure::Unsupported {
            detail: format!("SZDD compression mode {:#04x} is not known", head[8]),
        });
    }
    // The data before the start is all spaces, and the first byte goes to
    // the place 16 bytes before the end of the window.
    let mut window = Window {
        bytes: [b' '; SZDD_WINDOW],
        at: SZDD_WINDOW - 16,
        data: Vec::with_capacity(CHUNK + 256),
        left: u32::from_le_bytes([head[10], head[11], head[12], head[13]]),
    };
    while window.left > 0 {
        let kinds = byte(input)?;
        for bit in 0..8 {
            if window.left == 0 {
                break;
            }
            if kinds >> bit & 1 != 0 {
                window.put(byte(input)?);
                continue;
            }
            let (low, high) = (byte(input)?, byte(input)?);
            let from = usize::from(low) | usize::from(high & 0xf0) << 4;
            for step in 0..usize::from(high & 15) + 3 {
                window.put(window.bytes[(from + step) % SZDD_WINDOW]);
            }
        }
        if window.data.len() >= CHUNK || window.left == 0 {
            output.write(&window.data)?;
            window.data.clear();
        }
    }
    pass_end(input)?;
    Ok((1, false))
}
