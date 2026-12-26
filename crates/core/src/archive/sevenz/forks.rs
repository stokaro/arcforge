//! Zstandard and Brotli, which the forks of 7-Zip add. Each reads its packed
//! bytes when it is asked for data, and only those that belong to it.

use std::io::{self, BufRead, Read};

use brotli::{BrotliDecompressStream, BrotliResult, BrotliState, HeapAlloc, HuffmanCode};
use ruzstd::decoding::errors::FrameDecoderError;
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};

use super::{ArchiveError, DecoderMemory, invalid, unsupported};
use crate::archive::stream::{ZstdFrame, zstd_memory};

/// The largest window that a block is expected to have. Every level of Zstandard
/// keeps to it. What a frame with a larger one takes is checked when it starts,
/// as only the frame has its size.
const ZSTD_WINDOW: u64 = 128 << 20;
/// Brotli has windows of up to 16 MiB. The rest is for its tables.
pub(super) const BROTLI_MEMORY: u64 = 17 << 20;
/// Zstandard and the forks have frames to skip, with any of these numbers.
const SKIPPED: std::ops::RangeInclusive<u32> = 0x184d_2a50..=0x184d_2a5f;

fn error(error: ArchiveError) -> io::Error {
    io::Error::other(error)
}

/// What went wrong below the decoder, such as a cancel, or what it found.
fn zstd_error(error: FrameDecoderError) -> io::Error {
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(&error);
    while let Some(current) = cause {
        if let Some(below) = current.downcast_ref::<io::Error>() {
            let typed = below.get_ref().and_then(|error| error.downcast_ref());
            return match typed {
                Some(stop) => self::error(ArchiveError::clone(stop)),
                None => io::Error::new(below.kind(), below.to_string()),
            };
        }
        cause = current.source();
    }
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn field<R: Read>(input: &mut R) -> io::Result<u32> {
    let mut bytes = [0; 4];
    input.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

/// The number at the start of the next frame, or `None` at the end.
fn next_frame<R: BufRead>(input: &mut R) -> io::Result<Option<u32>> {
    if input.fill_buf()?.is_empty() {
        return Ok(None);
    }
    field(input).map(Some)
}

/// One or more frames of Zstandard.
pub(super) struct ZstdReader<R> {
    input: R,
    decoder: Option<FrameDecoder>,
    /// The largest window that the data of the coder can need.
    window: u64,
    memory: DecoderMemory,
}

/// The window that `size` bytes can need.
fn zstd_window(size: u64) -> u64 {
    size.max(1024)
        .checked_next_power_of_two()
        .unwrap_or(1 << 63)
}

/// The memory for `size` bytes in frames with an ordinary window.
pub(super) fn zstd_need(size: u64) -> u64 {
    zstd_memory(zstd_window(size).min(ZSTD_WINDOW))
}

impl<R: BufRead> ZstdReader<R> {
    pub(super) fn new(input: R, size: u64, memory: DecoderMemory) -> Self {
        Self {
            input,
            decoder: None,
            window: zstd_window(size),
            memory,
        }
    }

    pub(super) fn into_inner(self) -> R {
        self.input
    }

    /// Start the next frame. `false` at the end of the input.
    fn start(&mut self) -> io::Result<bool> {
        let number = loop {
            match next_frame(&mut self.input)? {
                None => return Ok(false),
                Some(number) if SKIPPED.contains(&number) => {
                    let size = u64::from(field(&mut self.input)?);
                    if io::copy(&mut (&mut self.input).take(size), &mut io::sink())? != size {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                }
                Some(number) => break number,
            }
        };
        let mut head = number.to_le_bytes().to_vec();
        let frame = loop {
            if let Some(frame) = ZstdFrame::parse(&head) {
                break frame;
            }
            if head.len() == ZstdFrame::MAX_LENGTH {
                return Err(error(invalid("invalid Zstandard frame")));
            }
            let mut next = [0];
            self.input.read_exact(&mut next)?;
            head.push(next[0]);
        };
        if frame.dictionary_id.is_some() {
            return Err(error(unsupported("Zstandard with a dictionary")));
        }
        // The decoder takes the memory for the window at once. A window over the
        // size of the data is as good as one of that size.
        if frame.window > self.window {
            if frame.single_segment {
                return Err(error(invalid("a Zstandard frame is larger than its data")));
            }
            head[5] = u8::try_from(self.window.ilog2() - 10).unwrap_or(0) << 3;
        }
        let window = frame.window.min(self.window);
        if window > ZSTD_WINDOW {
            self.memory.check(zstd_memory(window)).map_err(error)?;
        }
        let mut decoder = FrameDecoder::new();
        decoder.set_max_window_size(window);
        // The first start takes the memory in steps, and the second one at once.
        decoder
            .init(&head[..])
            .and_then(|()| decoder.reset(&head[..]))
            .map_err(zstd_error)?;
        self.decoder = Some(decoder);
        Ok(true)
    }
}

impl<R: BufRead> Read for ZstdReader<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        loop {
            let Some(decoder) = &mut self.decoder else {
                if self.start()? {
                    continue;
                }
                return Ok(0);
            };
            if decoder.can_collect() > 0 {
                return decoder.read(output);
            }
            if decoder.is_finished() {
                if let Some(recorded) = decoder.get_checksum_from_data()
                    && decoder.get_calculated_checksum() != Some(recorded)
                {
                    return Err(error(invalid("the checksum of a Zstandard frame differs")));
                }
                self.decoder = None;
                continue;
            }
            decoder
                .decode_blocks(&mut self.input, BlockDecodingStrategy::UptoBlocks(1))
                .map_err(zstd_error)?;
        }
    }
}

/// The size of the frame that the forks put in front of each Brotli stream.
const FRAME: usize = 16;

/// Its number and size, the size of the stream, `BR`, and a hint for the memory.
fn is_frame(head: &[u8]) -> bool {
    head[..4] == SKIPPED.start().to_le_bytes()
        && head[4..8] == [8, 0, 0, 0]
        && head[12..14] == *b"BR"
}

type State = BrotliState<HeapAlloc<u8>, HeapAlloc<u32>, HeapAlloc<HuffmanCode>>;

/// Brotli as one stream, or as the forks write it with several threads: each
/// stream behind a frame to skip, with the mark `BR` in it.
pub(super) struct BrotliReader<R> {
    input: R,
    state: Option<Box<State>>,
    framed: Option<bool>,
    /// The data that is still to come.
    left: u64,
}

impl<R: BufRead> BrotliReader<R> {
    pub(super) fn new(input: R, size: u64) -> Self {
        Self {
            input,
            state: None,
            framed: None,
            left: size,
        }
    }

    pub(super) fn into_inner(self) -> R {
        self.input
    }

    /// Start the next stream. `false` at the end of the input.
    fn start(&mut self) -> io::Result<bool> {
        let framed = if let Some(framed) = self.framed {
            framed
        } else {
            let start = self.input.fill_buf()?;
            let framed = start.len() >= FRAME && is_frame(&start[..FRAME]);
            self.framed = Some(framed);
            if !framed {
                self.state = Some(Self::state());
                return Ok(true);
            }
            framed
        };
        if !framed {
            return Ok(false);
        }
        if self.input.fill_buf()?.is_empty() {
            return Ok(false);
        }
        let mut head = [0; FRAME];
        self.input.read_exact(&mut head)?;
        if !is_frame(&head) {
            return Err(error(invalid("invalid Brotli frame")));
        }
        self.state = Some(Self::state());
        Ok(true)
    }

    fn state() -> Box<State> {
        Box::new(BrotliState::new_strict(
            HeapAlloc::default(),
            HeapAlloc::default(),
            HeapAlloc::default(),
        ))
    }
}

impl<R: BufRead> Read for BrotliReader<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        loop {
            let Some(state) = &mut self.state else {
                if self.start()? {
                    continue;
                }
                return Ok(0);
            };
            let available = self.input.fill_buf()?;
            let ended = available.is_empty();
            let (mut left, mut used) = (available.len(), 0);
            let (mut space, mut made) = (output.len(), 0);
            let result = BrotliDecompressStream(
                &mut left, &mut used, available, &mut space, &mut made, output, &mut 0, state,
            );
            self.input.consume(used);
            self.left = self.left.saturating_sub(made as u64);
            match result {
                BrotliResult::ResultSuccess => self.state = None,
                BrotliResult::ResultFailure => {
                    return Err(error(invalid("invalid Brotli data")));
                }
                // py7zr writes no end after the last byte of the data.
                BrotliResult::NeedsMoreInput if ended && made == 0 => {
                    return if self.left == 0 {
                        Ok(0)
                    } else {
                        Err(io::ErrorKind::UnexpectedEof.into())
                    };
                }
                BrotliResult::NeedsMoreInput | BrotliResult::NeedsMoreOutput => {}
            }
            if made > 0 {
                return Ok(made);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame with a window of 256 MiB that holds three bytes.
    const FRAME: &[u8] = b"\x28\xb5\x2f\xfd\x00\x90\x19\x00\x00abc";

    #[test]
    fn a_window_takes_no_more_than_the_data_and_a_large_one_is_checked() {
        let read = |size| {
            let mut data = Vec::new();
            ZstdReader::new(FRAME, size, DecoderMemory::Allowed(1 << 20))
                .read_to_end(&mut data)
                .map(|_| data)
        };
        assert_eq!(read(3).unwrap(), b"abc");
        let error = ArchiveError::from(read(1 << 30).unwrap_err());
        assert!(
            matches!(error, ArchiveError::MemoryNeeded { needed, .. } if needed > 256 << 20),
            "{error:?}"
        );
    }
}
