//! The Deflate of NSIS 2 (#1095). A stored block has its length only once.
//! Deflate has the complement of the length after it, and NSIS 3 has that
//! too. Nothing else is different, but a decoder for Deflate takes two bytes
//! of the data for the complement and finds them wrong.
//!
//! The format is that of `Source/zlib/INFBLOCK.C` in NSIS 2.0 to 2.51. The
//! code is ArcForge's own, and miniz_oxide decodes the other blocks.

use std::io::{Read, Write};
use std::time::Instant;

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::inflate_flags::{
    TINFL_FLAG_HAS_MORE_INPUT, TINFL_FLAG_STOP_ON_BLOCK_BOUNDARY,
    TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF,
};
use miniz_oxide::inflate::core::{BlockBoundaryState, DecompressorOxide, decompress};

use super::super::super::stream::{DecodeBudget, Decoded, StreamFailure};
use super::{read_failure, stop};

/// The farthest that a block can refer back.
const WINDOW: usize = 32 * 1024;
const CHUNK: usize = 64 * 1024;

fn damaged(detail: &str) -> StreamFailure {
    StreamFailure::Damaged {
        detail: format!("NSIS Deflate: {detail}"),
    }
}

struct Input<'a, 'b> {
    source: &'a mut dyn Read,
    budget: &'a DecodeBudget<'b>,
    buffer: Vec<u8>,
    at: usize,
    filled: usize,
    read: u64,
}

impl Input<'_, '_> {
    /// Hold at least one byte, unless the data has ended.
    fn fill(&mut self) -> Result<bool, StreamFailure> {
        stop(self.budget.cancel)?;
        if self.at < self.filled {
            return Ok(true);
        }
        let count = self.source.read(&mut self.buffer).map_err(read_failure)?;
        (self.at, self.filled) = (0, count);
        self.read += count as u64;
        if self.read > self.budget.max_input {
            return Err(StreamFailure::Limit {
                limit: self.budget.input_limit.to_owned(),
            });
        }
        Ok(count > 0)
    }

    fn byte(&mut self) -> Result<u8, StreamFailure> {
        if !self.fill()? {
            return Err(StreamFailure::Truncated);
        }
        self.at += 1;
        Ok(self.buffer[self.at - 1])
    }

    fn rest(&self) -> &[u8] {
        &self.buffer[self.at..self.filled]
    }
}

/// The decoded data, with what blocks can refer to in front of it.
struct Output<'a, 'b> {
    sink: &'a mut dyn Write,
    budget: &'a DecodeBudget<'b>,
    buffer: Vec<u8>,
    /// Up to here is decoded.
    end: usize,
    written: u64,
}

impl Output<'_, '_> {
    /// Pass on the `count` bytes that were put behind `end`.
    fn push(&mut self, count: usize) -> Result<(), StreamFailure> {
        let limit = |limit: &str| StreamFailure::Limit {
            limit: limit.to_owned(),
        };
        if (self.budget.deadline).is_some_and(|deadline| Instant::now() >= deadline) {
            return Err(limit(self.budget.time_limit));
        }
        self.written += count as u64;
        if self.written > self.budget.max_output {
            return Err(limit(self.budget.output_limit));
        }
        let start = self.end;
        self.end += count;
        self.sink
            .write_all(&self.buffer[start..self.end])
            .map_err(read_failure)?;
        if self.end == self.buffer.len() {
            self.buffer.copy_within(self.end - WINDOW.., 0);
            self.end = WINDOW;
        }
        Ok(())
    }
}

pub(super) fn decode(
    source: &mut dyn Read,
    sink: &mut dyn Write,
    budget: &DecodeBudget<'_>,
) -> Result<Decoded, StreamFailure> {
    let mut input = Input {
        source,
        budget,
        buffer: vec![0; CHUNK],
        at: 0,
        filled: 0,
        read: 0,
    };
    let mut output = Output {
        sink,
        budget,
        buffer: vec![0; WINDOW + CHUNK],
        end: 0,
        written: 0,
    };
    let mut state = BlockBoundaryState::default();
    loop {
        // Three bits: the last block, and the kind of the block.
        let mut bits = u32::from(state.bit_buf);
        if state.num_bits < 3 {
            if !input.fill()? {
                return Err(StreamFailure::Truncated);
            }
            bits |= u32::from(input.rest()[0]) << state.num_bits;
        }
        let last = bits & 1 == 1;
        if bits >> 1 & 3 == 0 {
            if state.num_bits < 3 {
                input.byte()?;
            }
            stored(&mut input, &mut output)?;
            state = BlockBoundaryState::default();
        } else {
            state = coded(&state, &mut input, &mut output)?;
        }
        if last {
            break;
        }
    }
    let left = (input.filled - input.at) as u64;
    let input_bytes = input.read - left;
    if input.fill()? {
        return Err(StreamFailure::TrailingData {
            offset: Some(input_bytes),
        });
    }
    Ok(Decoded {
        bytes: output.written,
        input_bytes,
        members: 1,
        checked: false,
        skipped: 0,
        trailing: None,
    })
}

fn stored(input: &mut Input<'_, '_>, output: &mut Output<'_, '_>) -> Result<(), StreamFailure> {
    let mut left = usize::from(u16::from_le_bytes([input.byte()?, input.byte()?]));
    while left > 0 {
        if !input.fill()? {
            return Err(StreamFailure::Truncated);
        }
        let free = output.buffer.len() - output.end;
        let count = left.min(free).min(input.rest().len());
        output.buffer[output.end..][..count].copy_from_slice(&input.rest()[..count]);
        input.at += count;
        left -= count;
        output.push(count)?;
    }
    Ok(())
}

/// Decode one block of Deflate, and give the bits that are left of its last
/// byte.
fn coded(
    state: &BlockBoundaryState,
    input: &mut Input<'_, '_>,
    output: &mut Output<'_, '_>,
) -> Result<BlockBoundaryState, StreamFailure> {
    let mut core = DecompressorOxide::from_block_boundary_state(state);
    loop {
        let more = input.fill()?;
        let flags = TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF
            | TINFL_FLAG_STOP_ON_BLOCK_BOUNDARY
            | if more { TINFL_FLAG_HAS_MORE_INPUT } else { 0 };
        let (status, used, count) = decompress(
            &mut core,
            &input.buffer[input.at..input.filled],
            &mut output.buffer,
            output.end,
            flags,
        );
        input.at += used;
        output.push(count)?;
        match status {
            TINFLStatus::BlockBoundary => {
                return core
                    .block_boundary_state()
                    .ok_or_else(|| damaged("no end of a block"));
            }
            TINFLStatus::Done => return Ok(BlockBoundaryState::default()),
            TINFLStatus::NeedsMoreInput | TINFLStatus::HasMoreOutput if more => {}
            TINFLStatus::HasMoreOutput if count > 0 => {}
            TINFLStatus::NeedsMoreInput
            | TINFLStatus::HasMoreOutput
            | TINFLStatus::FailedCannotMakeProgress => return Err(StreamFailure::Truncated),
            _ => return Err(damaged("the data is invalid")),
        }
    }
}

#[cfg(test)]
mod tests {
    use flate2::Compression;
    use flate2::write::DeflateEncoder;

    use super::super::super::super::{CancellationToken, DecoderMemory};
    use super::*;

    fn noise(length: usize) -> Vec<u8> {
        let mut seed = 9_u32;
        (0..length)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (seed >> 16) as u8
            })
            .collect()
    }

    /// Coded blocks, each with an empty stored block at its end, and blocks
    /// of stored data between them. Every length is there once.
    fn sample() -> (Vec<u8>, Vec<u8>) {
        let mut plain = Vec::new();
        let mut packed = Vec::new();
        for part in 0..6_usize {
            let text = format!("Part {part} of the page.\n").repeat(700 * part + 1);
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::new(6));
            encoder.write_all(text.as_bytes()).unwrap();
            encoder.flush().unwrap();
            let mut coded = encoder.get_ref().clone();
            assert!(coded.ends_with(&[0, 0, 255, 255]));
            coded.truncate(coded.len() - 2);
            packed.extend(coded);
            plain.extend(text.as_bytes());
            for data in [noise(65_535), noise(part)] {
                packed.push(0);
                packed.extend((data.len() as u16).to_le_bytes());
                packed.extend(&data);
                plain.extend(data);
            }
        }
        // The last block refers to data of the block before it.
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::new(6));
        encoder.write_all(b"The end. The end. The end.").unwrap();
        packed.extend(encoder.finish().unwrap());
        plain.extend(b"The end. The end. The end.");
        (plain, packed)
    }

    fn budget(cancel: &CancellationToken) -> DecodeBudget<'_> {
        DecodeBudget {
            max_output: u64::MAX,
            output_limit: "output",
            max_input: u64::MAX,
            input_limit: "input",
            deadline: None,
            time_limit: "time",
            cancel,
            memory: DecoderMemory::Available,
            recorded_size: None,
        }
    }

    fn run(
        packed: &[u8],
        change: impl FnOnce(&mut DecodeBudget<'_>),
    ) -> Result<Vec<u8>, StreamFailure> {
        let cancel = CancellationToken::new();
        let mut budget = budget(&cancel);
        change(&mut budget);
        let mut plain = Vec::new();
        let decoded = decode(&mut &packed[..], &mut plain, &budget)?;
        assert_eq!(decoded.bytes, plain.len() as u64);
        assert_eq!(decoded.input_bytes, packed.len() as u64);
        Ok(plain)
    }

    #[test]
    fn a_stored_block_has_its_length_once() {
        let (plain, packed) = sample();
        assert!(run(&packed, |_| {}).unwrap() == plain);
        // One byte at a time, so that each field is cut.
        struct Slow<'a>(&'a [u8]);
        impl Read for Slow<'_> {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                let count = self.0.len().min(out.len()).min(1);
                self.0.read(&mut out[..count])
            }
        }
        let cancel = CancellationToken::new();
        let budget = budget(&cancel);
        let mut slow = Vec::new();
        decode(&mut Slow(&packed), &mut slow, &budget).unwrap();
        assert!(slow == plain);
    }

    #[test]
    fn each_limit_and_cancel_stop_the_decoder() {
        let (plain, packed) = sample();
        let limit = |name: &str| {
            Err(StreamFailure::Limit {
                limit: name.to_owned(),
            })
        };
        let size = plain.len() as u64;
        assert_eq!(run(&packed, |b| b.max_output = size - 1), limit("output"));
        assert!(run(&packed, |b| b.max_output = size).is_ok());
        let size = packed.len() as u64;
        assert_eq!(run(&packed, |b| b.max_input = size - 1), limit("input"));
        assert_eq!(
            run(&packed, |b| b.deadline = Some(Instant::now())),
            limit("time")
        );
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let mut output = Vec::new();
        let budget = budget(&cancelled);
        assert_eq!(
            decode(&mut &packed[..], &mut output, &budget).err(),
            Some(StreamFailure::Cancelled)
        );
    }

    #[test]
    fn cut_and_changed_data_is_never_a_panic_and_never_complete() {
        let text = b"A short page. A short page.".repeat(4);
        let mut packed = vec![0, 5, 0, 1, 2, 3, 4, 5];
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::new(6));
        encoder.write_all(&text).unwrap();
        packed.extend(encoder.finish().unwrap());
        assert!(run(&packed, |_| {}).unwrap().ends_with(&text));
        for end in 0..packed.len() {
            assert_eq!(
                run(&packed[..end], |_| {}),
                Err(StreamFailure::Truncated),
                "{end}"
            );
        }
        for at in 0..packed.len() {
            for bit in 0..8 {
                let mut changed = packed.clone();
                changed[at] ^= 1 << bit;
                let _ = run(&changed, |_| {});
            }
        }
        let mut long = packed.clone();
        long.push(0);
        assert_eq!(
            run(&long, |_| {}),
            Err(StreamFailure::TrailingData {
                offset: Some(packed.len() as u64)
            })
        );
        // A block with fixed codes that refers back from the first byte.
        assert_eq!(
            run(&[0x03, 0x02, 0x00], |_| {}),
            Err(damaged("the data is invalid"))
        );
    }
}
