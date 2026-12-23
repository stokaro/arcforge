//! The Deflate data of one gzip member, and how to start in the middle of it.
//!
//! A Deflate block can start at any bit and refer to the 32 KiB of data
//! before it. The decoder says when it is between two blocks, but not how
//! many bits of its last byte belong to the next one. A restart tries all
//! eight answers and compares the data with what the first decode gave.

use std::io::BufRead as _;

use zlib_rs::{Inflate, InflateFlush, Status};

use super::points::{Place, Point};
use super::{CHUNK, Input, Output, StreamFailure};

/// The longest distance a Deflate block can refer to.
const WINDOW: usize = 32 * 1024;
/// The most data one call of the decoder gives. It copies the end of its
/// output into its own window each time, so smaller calls take longer.
const ROOM: usize = 4 * CHUNK;
/// How much data tells the right start from a wrong one.
const TRIAL: usize = 64 * 1024;
/// The compressed bytes that data may take.
const TRIAL_INPUT: u64 = 4 * TRIAL as u64;

/// What a decoder needs to go on with the block at a point.
#[derive(Clone, Debug, Default)]
pub(super) struct Restart {
    window: Vec<u8>,
    /// The CRC-32 and the size of the member's data so far.
    crc: u32,
    size: u64,
    /// The CRC-32 of the next [`TRIAL`] bytes.
    next: u32,
}

#[cfg(test)]
impl Restart {
    pub(super) fn spoil(&mut self) {
        self.window.reverse();
    }
}

/// A point that waits for its trial data.
struct Waiting {
    point: Point,
    restart: Restart,
    next: crc32fast::Hasher,
    left: usize,
}

/// A decoder with the CRC-32 and the size of the data it gave.
pub(super) struct Member {
    decoder: Inflate,
    pub crc: crc32fast::Hasher,
    pub size: u64,
    /// The last data, the newest before `filled`.
    buffer: Vec<u8>,
    filled: usize,
}

impl Member {
    pub(super) fn new() -> Self {
        Self {
            decoder: Inflate::new(false, 15),
            crc: crc32fast::Hasher::new(),
            size: 0,
            buffer: vec![0; WINDOW + ROOM + 2 * CHUNK],
            filled: 0,
        }
    }

    /// Get ready for the next member.
    pub(super) fn restart(&mut self) {
        self.decoder.reset(false);
        self.crc = crc32fast::Hasher::new();
        self.size = 0;
        self.filled = 0;
    }

    /// Go on at a point. The input is at the byte before the block.
    pub(super) fn resume(
        restart: &Restart,
        input: &mut Input<'_>,
        output: &mut Output<'_>,
    ) -> Result<Self, StreamFailure> {
        let mut first = [0];
        input.read_exact_or_truncated(&mut first)?;
        for unused in 0..8 {
            output.check()?;
            let mut member = Self::new();
            member.crc = crc32fast::Hasher::new_with_initial_len(restart.crc, restart.size);
            member.size = restart.size;
            member.filled = restart.window.len();
            member.buffer[..member.filled].copy_from_slice(&restart.window);
            let Some(used) = member.try_start(restart, first[0], unused, input)? else {
                continue;
            };
            input.consume(used);
            let from = member.filled;
            member.filled += TRIAL;
            member.take(from, output)?;
            return Ok(member);
        }
        Err(damaged())
    }

    /// Decode the trial data behind the last `unused` bits of `first`. The
    /// result is the number of bytes that took, if the data is right.
    fn try_start(
        &mut self,
        restart: &Restart,
        first: u8,
        unused: usize,
        input: &mut Input<'_>,
    ) -> Result<Option<usize>, StreamFailure> {
        let used_bits = (8 - unused) % 8;
        let mut head = empty_blocks(used_bits);
        if let Some(last) = head.last_mut().filter(|_| unused > 0) {
            *last |= first >> used_bits << used_bits;
        }
        let window = &restart.window;
        let trial = self.filled..self.filled + TRIAL;
        if self.decoder.set_dictionary(window).is_err() {
            return Ok(None);
        }
        let data = &mut self.buffer[trial];
        let flush = InflateFlush::NoFlush;
        if self.decoder.decompress(&head, data, flush).is_err() {
            return Ok(None);
        }
        let mut used = 0;
        loop {
            let filled = self.decoder.total_out() as usize;
            if filled == TRIAL {
                let right = crc32fast::hash(data) == restart.next;
                return Ok(right.then_some(used));
            }
            let source = input.peek(used + CHUNK)?;
            let before = self.decoder.total_in();
            let result = self
                .decoder
                .decompress(&source[used..], &mut data[filled..], flush);
            let read = (self.decoder.total_in() - before) as usize;
            used += read;
            let going = read > 0 || self.decoder.total_out() as usize > filled;
            let ended = self.decoder.total_out() as usize != TRIAL;
            match result {
                Ok(Status::Ok) if going && used as u64 <= 2 * TRIAL_INPUT => {}
                Ok(Status::StreamEnd) if !ended => {}
                _ => return Ok(None),
            }
        }
    }

    /// Count the data from `from` on and give it to the output.
    fn take(&mut self, from: usize, output: &mut Output<'_>) -> Result<(), StreamFailure> {
        let data = &self.buffer[from..self.filled];
        self.crc.update(data);
        self.size += data.len() as u64;
        for chunk in data.chunks(CHUNK) {
            output.write(chunk)?;
        }
        Ok(())
    }

    /// Decode to the end of the member's data.
    pub(super) fn run(
        &mut self,
        input: &mut Input<'_>,
        output: &mut Output<'_>,
    ) -> Result<(), StreamFailure> {
        let mut waiting: Option<Waiting> = None;
        loop {
            if self.buffer.len() - self.filled < ROOM {
                self.buffer
                    .copy_within(self.filled - WINDOW..self.filled, 0);
                self.filled = WINDOW;
            }
            let due = waiting.is_none() && output.due();
            let flush = if due {
                InflateFlush::Block
            } else {
                InflateFlush::NoFlush
            };
            let source = input.available()?;
            let offered = source.len();
            let room = &mut self.buffer[self.filled..][..ROOM];
            let space = room.len();
            let before = (self.decoder.total_in(), self.decoder.total_out());
            let result = self.decoder.decompress(source, room, flush);
            let read = (self.decoder.total_in() - before.0) as usize;
            let written = (self.decoder.total_out() - before.1) as usize;
            input.consume(read);
            let from = self.filled;
            self.filled += written;
            self.take(from, output)?;
            if let Some(mut point) = waiting.take() {
                let data = &self.buffer[from..self.filled];
                let part = &data[..point.left.min(data.len())];
                point.next.update(part);
                point.left -= part.len();
                if point.left == 0 {
                    point.finish(output);
                } else if input.position - point.point.input < TRIAL_INPUT {
                    waiting = Some(point);
                }
            }
            match result.map_err(|_| damaged())? {
                Status::StreamEnd => return Ok(()),
                // Only a block's end stops the decoder early.
                Status::Ok if due && read > 0 && read < offered && written < space => {
                    waiting = Some(self.waiting(input.position - 1, output.written));
                }
                _ if read == 0 && written == 0 => {
                    return Err(if offered == 0 {
                        StreamFailure::Truncated
                    } else {
                        damaged()
                    });
                }
                _ => {}
            }
        }
    }

    fn waiting(&self, input: u64, output: u64) -> Waiting {
        let window = self.filled.saturating_sub(WINDOW)..self.filled;
        Waiting {
            point: Point {
                output,
                input,
                place: Place::Member,
            },
            restart: Restart {
                window: self.buffer[window].to_vec(),
                crc: self.crc.clone().finalize(),
                size: self.size,
                next: 0,
            },
            next: crc32fast::Hasher::new(),
            left: TRIAL,
        }
    }
}

impl Waiting {
    fn finish(self, output: &Output<'_>) {
        let (mut point, mut restart) = (self.point, self.restart);
        restart.next = self.next.finalize();
        point.place = Place::Deflate(Box::new(restart));
        output.keep(point);
    }
}

fn damaged() -> StreamFailure {
    StreamFailure::damaged("the Deflate data is invalid")
}

/// Deflate blocks without data that end `bits` bits into a byte.
fn empty_blocks(bits: usize) -> Vec<u8> {
    let (mut bytes, mut count) = (Vec::new(), 0);
    let mut put = |value: u32, length: usize| {
        for bit in 0..length {
            if count % 8 == 0 {
                bytes.push(0);
            }
            *bytes.last_mut().expect("just added") |= ((value >> bit & 1) as u8) << (count % 8);
            count += 1;
        }
        count % 8
    };
    let mut at = 0;
    if bits % 2 == 1 {
        // A block with codes of its own that takes an odd number of bits:
        // one code for "end of block", one for a distance nobody uses.
        put(0b100, 3);
        put(0, 5);
        put(0, 5);
        put(14, 4);
        // The code lengths of 18, 0 and 1, in the order of the format.
        for length in [0, 0, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1] {
            put(length, 3);
        }
        // 138 and 118 literals without a code, then the two codes.
        put(0b11, 2);
        put(138 - 11, 7);
        put(0b11, 2);
        put(118 - 11, 7);
        put(0, 1);
        put(0b01, 2);
        at = put(0, 1);
    }
    while at != bits {
        // A block with the fixed codes takes ten.
        put(0b010, 3);
        at = put(0, 7);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_blocks_end_at_every_bit() {
        for bits in 0..8 {
            let mut data = empty_blocks(bits);
            // A stored block says where it starts: its length follows at the
            // next whole byte.
            if bits == 0 {
                data.push(0);
            }
            *data.last_mut().unwrap() |= 1u8.checked_shl(bits as u32).unwrap_or(0);
            if bits > 5 {
                data.push(0);
            }
            data.extend_from_slice(&[3, 0, 0xfc, 0xff, b'a', b'b', b'c']);
            let mut decoder = Inflate::new(false, 15);
            let mut out = [0; 8];
            let result = decoder.decompress(&data, &mut out, InflateFlush::NoFlush);
            assert_eq!(result, Ok(Status::StreamEnd), "{bits}");
            assert_eq!((decoder.total_out(), &out[..3]), (3, &b"abc"[..]), "{bits}");
        }
    }
}
