//! LZO1X blocks, as SquashFS and lzop store them. Written from the description of the
//! stream format in the Linux kernel documentation
//! (<https://docs.kernel.org/staging/lzo.html>), without the code of a decoder.

/// Why a block does not decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    /// The data ends, or a copy starts before the block.
    Damaged,
    /// The block holds more than the room for it.
    TooLong,
}

/// A copy of this distance is the end of the stream.
const END: usize = 16384;

struct Block<'a> {
    input: &'a [u8],
    at: usize,
    out: &'a mut [u8],
    written: usize,
}

impl Block<'_> {
    fn byte(&mut self) -> Result<usize, Failure> {
        let byte = *self.input.get(self.at).ok_or(Failure::Damaged)?;
        self.at += 1;
        Ok(byte.into())
    }

    fn pair(&mut self) -> Result<usize, Failure> {
        Ok(self.byte()? | self.byte()? << 8)
    }

    /// A length that did not fit its `most` in the instruction goes on in the
    /// next bytes: 255 for each zero, and then a last byte.
    fn length(&mut self, short: usize, most: usize) -> Result<usize, Failure> {
        if short != 0 {
            return Ok(short);
        }
        let rest = &self.input[self.at.min(self.input.len())..];
        let zeros = rest.iter().take_while(|byte| **byte == 0).count();
        self.at += zeros;
        Ok(most + 255 * zeros + self.byte()?)
    }

    /// Most runs and copies are short. One of a fixed size is faster than one
    /// of the exact size, where there is room behind it.
    const SHORT: usize = 16;

    fn literals(&mut self, count: usize) -> Result<(), Failure> {
        let end = self.at + count;
        if count <= Self::SHORT
            && let Some(from) = self.input.get(self.at..self.at + Self::SHORT)
            && let Some(room) = self.out.get_mut(self.written..self.written + Self::SHORT)
        {
            room.copy_from_slice(from);
            self.at = end;
            self.written += count;
            return Ok(());
        }
        let from = self.input.get(self.at..end).ok_or(Failure::Damaged)?;
        let room = self.out.get_mut(self.written..self.written + count);
        room.ok_or(Failure::TooLong)?.copy_from_slice(from);
        self.at = end;
        self.written += count;
        Ok(())
    }

    fn copy(&mut self, distance: usize, length: usize) -> Result<(), Failure> {
        let from = self.written.checked_sub(distance).ok_or(Failure::Damaged)?;
        let end = self.written + length;
        if end > self.out.len() {
            return Err(Failure::TooLong);
        }
        if length <= Self::SHORT && distance >= 8 && self.written + Self::SHORT <= self.out.len() {
            for step in [0, 8] {
                self.out
                    .copy_within(from + step..from + step + 8, self.written + step);
            }
            self.written = end;
            return Ok(());
        }
        // Where the copy reaches into its own output, each step doubles what
        // the next one can take.
        while self.written < end {
            let step = (self.written - from).min(end - self.written);
            self.out.copy_within(from..from + step, self.written);
            self.written += step;
        }
        Ok(())
    }
}

/// Decode one block into `out`. The result is how much of `input` it takes and
/// how many bytes it holds.
pub(super) fn decode(input: &[u8], out: &mut [u8]) -> Result<(usize, usize), Failure> {
    let mut block = Block {
        input,
        at: 0,
        out,
        written: 0,
    };
    // How many literals the last instruction copied, up to 4.
    let mut last = 0;
    if let Some(first) = input.first().filter(|first| **first > 17) {
        let count = usize::from(*first) - 17;
        block.at = 1;
        block.literals(count)?;
        last = count.min(4);
    }
    loop {
        let code = block.byte()?;
        let (distance, length, literals) = match code {
            64.. => {
                let high = block.byte()?;
                ((high << 3) + (code >> 2 & 7) + 1, (code >> 5) + 1, code & 3)
            }
            32.. => {
                let length = block.length(code & 31, 31)? + 2;
                let pair = block.pair()?;
                ((pair >> 2) + 1, length, pair & 3)
            }
            16.. => {
                let length = block.length(code & 7, 7)? + 2;
                let pair = block.pair()?;
                let distance = END + ((code & 8) << 11) + (pair >> 2);
                if distance == END {
                    return Ok((block.at, block.written));
                }
                (distance, length, pair & 3)
            }
            _ if last == 0 => {
                let count = block.length(code, 15)? + 3;
                block.literals(count)?;
                last = 4;
                continue;
            }
            _ => {
                let near = (block.byte()? << 2) + (code >> 2);
                if last == 4 {
                    (near + 2049, 3, code & 3)
                } else {
                    (near + 1, 2, code & 3)
                }
            }
        };
        block.copy(distance, length)?;
        block.literals(literals)?;
        last = literals;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unpack(input: &[u8], room: usize) -> Result<Vec<u8>, Failure> {
        let mut out = vec![0; room];
        let (used, len) = decode(input, &mut out)?;
        assert_eq!(used, input.len());
        out.truncate(len);
        Ok(out)
    }

    #[test]
    fn each_instruction_copies_what_the_description_says() {
        // The end of the stream alone is an empty block.
        assert_eq!(unpack(&[17, 0, 0], 0).unwrap(), b"");
        // A first run of 5 literals, then 4 bytes from a distance of 5 and
        // one more literal.
        let short = [
            22,
            b'a',
            b'b',
            b'c',
            b'd',
            b'e',
            0x40 | 0x20 | 4 << 2 | 1,
            0,
            b'!',
            17,
            0,
            0,
        ];
        assert_eq!(unpack(&short, 64).unwrap(), b"abcdeabcd!");
        // One literal repeated: a copy that reads what it writes, with a
        // length of 2 + 31 + 255 + 4.
        let run = [18, b'x', 0x20, 0, 4, 0, 0, 17, 0, 0];
        assert_eq!(unpack(&run, 300).unwrap(), vec![b'x'; 293]);
        // Two literals, then the two byte copy that only follows literals.
        let two = [19, b'o', b'k', 1 << 2, 0, 17, 0, 0];
        assert_eq!(unpack(&two, 8).unwrap(), b"okok");
        // A run of literals in the middle of the stream: 3 + 15 + 2.
        let mut long = vec![18, b'-', 0x40, 0, 0, 2];
        long.extend(b"twenty more literals");
        long.extend([17, 0, 0]);
        assert_eq!(unpack(&long, 64).unwrap(), b"----twenty more literals");
    }

    #[test]
    fn distant_copies_reach_past_16_kib() {
        let mut data: Vec<u8> = (0..40_000u32).map(|n| (n * 7 % 251) as u8).collect();
        let mut packed = vec![0];
        // 3 + 15 + 255 * n + rest literals.
        let rest = data.len() - 18;
        packed.extend(std::iter::repeat_n(0, (rest - 1) / 255));
        packed.push(((rest - 1) % 255 + 1) as u8);
        packed.extend(&data);
        // Three bytes from 2049 + 4 * 3 + 1 back, only after a long run.
        packed.extend([1 << 2, 3]);
        // Nine bytes from 16384 + 16384 + 100 back.
        packed.extend([16 | 8 | 7, 144, 1]);
        packed.extend([17, 0, 0]);
        for (back, len) in [(2049 + 13, 3), (32768 + 100, 9)] {
            let from = data.len() - back;
            data.extend_from_within(from..from + len);
        }
        assert!(unpack(&packed, data.len()).unwrap() == data);
        assert_eq!(unpack(&packed, data.len() - 1), Err(Failure::TooLong));
    }

    #[test]
    fn cut_and_changed_blocks_fail_without_a_panic() {
        let block = [
            22, b'a', b'b', b'c', b'd', b'e', 0x71, 0, b'!', 0x20, 0, 9, 8, 0, 17, 0, 0,
        ];
        for cut in 0..block.len() {
            assert_eq!(decode(&block[..cut], &mut [0; 600]), Err(Failure::Damaged));
        }
        for at in 0..block.len() {
            for value in 0..=255 {
                let mut changed = block;
                changed[at] = value;
                let _ = decode(&changed, &mut [0; 600]);
            }
        }
        // A distance before the start of the block.
        assert_eq!(
            decode(&[18, b'x', 0x44, 0, 17, 0, 0], &mut [0; 9]),
            Err(Failure::Damaged)
        );
    }
}
