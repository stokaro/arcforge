//! LZ4 frames, version 1.6.4 of the format, and the legacy frame before them.
//! lz4_flex decodes the blocks. The frames are read here, so that a decode
//! keeps to its budget, can start at any block, and names what is wrong.

use std::hash::Hasher as _;
use std::io::BufRead as _;

use lz4_flex::block::{DecompressError, decompress_into, decompress_into_with_dict};
use twox_hash::XxHash32;

use super::super::{
    CHUNK, Input, LZ4_HISTORY, LZ4_LEGACY_BLOCK, LZ4_LEGACY_MAGIC, LZ4_LEGACY_PACKED, LZ4_MAGIC,
    Lz4Frame, Output, Place, StreamFailure, ZSTD_MAGIC, lz4_memory, lz4_window, pass_end,
};
use super::skip_frame;

/// The bit of a block's size that says that its data is stored.
const STORED: u32 = 1 << 31;

/// A place between two blocks of a frame.
#[derive(Clone, Debug)]
pub(in super::super) struct Lz4Block {
    frame: Frame,
    /// The data that the next block can refer to.
    history: Vec<u8>,
}

impl Lz4Block {
    #[cfg(test)]
    pub(in super::super) fn after(history: Vec<u8>) -> Self {
        let frame = Frame::new(None);
        Self { frame, history }
    }

    /// How many bytes of data it holds.
    pub(in super::super) fn history(&self) -> usize {
        self.history.len()
    }
}

/// A frame and what was decoded of it.
#[derive(Clone, Debug)]
struct Frame {
    /// A legacy frame has only a magic number.
    header: Option<Lz4Frame>,
    content: XxHash32,
    size: u64,
}

/// The data that was decoded last, and room for the next block behind it.
#[derive(Default)]
struct Window {
    data: Vec<u8>,
    /// Where the next block goes.
    at: usize,
}

impl Window {
    /// Get ready for a frame with blocks of at most `block` bytes.
    fn start(&mut self, block: usize, history: &[u8]) {
        let size = lz4_window(block);
        if self.data.len() < size {
            // Never two of them at once.
            self.data = Vec::new();
            self.data = vec![0; size];
        }
        self.data[..history.len()].copy_from_slice(history);
        self.at = history.len();
    }

    fn history(&self) -> &[u8] {
        &self.data[self.at.saturating_sub(LZ4_HISTORY)..self.at]
    }

    /// Decode a block of at most `most` bytes. The result is its data.
    fn block(
        &mut self,
        packed: &[u8],
        stored: bool,
        most: usize,
    ) -> Result<&[u8], DecompressError> {
        if self.at + most > self.data.len() {
            let kept = self.at.min(LZ4_HISTORY);
            self.data.copy_within(self.at - kept..self.at, 0);
            self.at = kept;
        }
        let (before, room) = self.data.split_at_mut(self.at);
        let history = &before[before.len().saturating_sub(LZ4_HISTORY)..];
        let room = &mut room[..most];
        let count = if stored {
            room[..packed.len()].copy_from_slice(packed);
            packed.len()
        } else if history.is_empty() {
            decompress_into(packed, room)?
        } else {
            decompress_into_with_dict(packed, room, history)?
        };
        self.at += count;
        Ok(&self.data[self.at - count..self.at])
    }
}

/// Decode every frame up to the end of the input.
pub(super) fn decode(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    from: Option<&Place>,
) -> Result<(u64, bool), StreamFailure> {
    let mut window = Window::default();
    let (mut frames, mut checked, mut first) = (0, true, true);
    if let Some(Place::Lz4(place)) = from {
        checked = (place.frame.clone()).run(input, output, &mut window, &place.history)?;
        (frames, first) = (1, false);
    }
    loop {
        let start = input.position;
        let head = input.peek(4)?;
        match head.first_chunk().map(|magic| u32::from_le_bytes(*magic)) {
            Some(LZ4_MAGIC) => {
                output.point(start, || Place::Member);
                let header = header(input)?;
                checked &= Frame::new(Some(header)).run(input, output, &mut window, &[])?;
                frames += 1;
            }
            Some(LZ4_LEGACY_MAGIC) => {
                output.point(start, || Place::Member);
                input.consume(4);
                checked &= Frame::new(None).run(input, output, &mut window, &[])?;
                frames += 1;
            }
            Some(0x184d_2a50..=0x184d_2a5f) => skip_frame(input)?,
            // A large skippable frame hides from the detection what follows it.
            Some(ZSTD_MAGIC) if !first && frames == 0 => {
                return super::zstd(input, output, None, None);
            }
            None if !head.is_empty()
                && [LZ4_MAGIC, LZ4_LEGACY_MAGIC]
                    .iter()
                    .any(|magic| magic.to_le_bytes().starts_with(head)) =>
            {
                return Err(StreamFailure::Truncated);
            }
            _ if first => {
                return Err(StreamFailure::damaged(
                    "the file does not start with an LZ4 frame",
                ));
            }
            _ => {
                pass_end(input)?;
                return Ok((frames, checked && frames > 0));
            }
        }
        first = false;
    }
}

/// Read a frame header. The input is at its magic number.
fn header(input: &mut Input<'_>) -> Result<Lz4Frame, StreamFailure> {
    let head = input.peek(Lz4Frame::MAX_LENGTH)?;
    let frame = Lz4Frame::parse(head).ok_or(StreamFailure::Truncated)?;
    let check = frame.length - 1;
    if (XxHash32::oneshot(0, &head[4..check]) >> 8) as u8 != head[check] {
        return Err(StreamFailure::CheckMismatch {
            check: "LZ4 header checksum",
        });
    }
    if !frame.defined {
        return Err(StreamFailure::Unsupported {
            detail: "the LZ4 frame uses a feature that version 1 of the format does not define"
                .into(),
        });
    }
    if let Some(id) = frame.dictionary_id {
        return Err(StreamFailure::NeedsDictionary { id: Some(id) });
    }
    input.consume(frame.length);
    Ok(frame)
}

fn word(input: &mut Input<'_>) -> Result<u32, StreamFailure> {
    let mut bytes = [0; 4];
    input.read_exact_or_truncated(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

impl Frame {
    fn new(header: Option<Lz4Frame>) -> Self {
        Self {
            header,
            content: XxHash32::with_seed(0),
            size: 0,
        }
    }

    /// Decode the rest of the frame. The result says whether a check covers
    /// all of its data. The checksum of a block does not cover the bit that
    /// says how to read it, so only the one of the content counts.
    fn run(
        mut self,
        input: &mut Input<'_>,
        output: &mut Output<'_>,
        window: &mut Window,
        history: &[u8],
    ) -> Result<bool, StreamFailure> {
        let (block, packed) = match self.header {
            Some(header) => (header.block, header.block),
            None => (LZ4_LEGACY_BLOCK, LZ4_LEGACY_PACKED),
        };
        output.budget.take(lz4_memory(block, packed))?;
        window.start(block, history);
        input.reserve(packed + 8);
        match self.header {
            Some(header) => self.blocks(header, input, output, window)?,
            None => self.legacy_blocks(input, output, window)?,
        }
        Ok(self.header.is_some_and(|header| header.content_check))
    }

    fn blocks(
        &mut self,
        header: Lz4Frame,
        input: &mut Input<'_>,
        output: &mut Output<'_>,
        window: &mut Window,
    ) -> Result<(), StreamFailure> {
        let mismatch = |check| Err(StreamFailure::CheckMismatch { check });
        loop {
            if header.independent {
                window.at = 0;
            }
            self.point(input.position, output, window);
            let size = word(input)?;
            if size == 0 {
                break;
            }
            let (stored, size) = (size & STORED != 0, (size & !STORED) as usize);
            if size > header.block {
                return Err(StreamFailure::damaged(
                    "a block is larger than its frame allows",
                ));
            }
            let taken = size + if header.block_checks { 4 } else { 0 };
            let bytes = input.peek(taken)?;
            if bytes.len() < taken {
                return Err(StreamFailure::Truncated);
            }
            let (packed, check) = bytes.split_at(size);
            if let Some(check) = check.first_chunk()
                && u32::from_le_bytes(*check) != XxHash32::oneshot(0, packed)
            {
                return mismatch("LZ4 block checksum");
            }
            let data = window
                .block(packed, stored, header.block)
                .map_err(|error| block_error(&error, header.block_checks))?;
            input.consume(taken);
            self.write(data, output)?;
        }
        if header.content_check && word(input)? != self.content.finish_32() {
            return mismatch("LZ4 content checksum");
        }
        if header.content_size.is_some_and(|size| size != self.size) {
            return mismatch("LZ4 content size");
        }
        Ok(())
    }

    /// The blocks of a legacy frame. Each except the last holds 8 MiB. The
    /// frame has no end mark: it ends with the file or where another starts.
    /// `lz4` reads on behind a shorter block, so that is done here as well, but
    /// only if a whole block follows it.
    fn legacy_blocks(
        &mut self,
        input: &mut Input<'_>,
        output: &mut Output<'_>,
        window: &mut Window,
    ) -> Result<(), StreamFailure> {
        loop {
            let short = !self.size.is_multiple_of(LZ4_LEGACY_BLOCK as u64);
            window.at = 0;
            if !short {
                self.point(input.position, output, window);
            }
            let head = input.peek(5)?;
            let Some(size) = head.first_chunk().map(|size| u32::from_le_bytes(*size)) else {
                return if short || head.is_empty() {
                    Ok(())
                } else {
                    Err(StreamFailure::Truncated)
                };
            };
            // The build of a Linux kernel adds the size of the data.
            if head.len() == 4 && self.size > 0 && size == self.size as u32 {
                input.consume(4);
                return Ok(());
            }
            let size = size as usize;
            if !(1..=LZ4_LEGACY_PACKED).contains(&size) {
                return Ok(());
            }
            let packed = input.peek(4 + size)?;
            if packed.len() < 4 + size {
                return if short {
                    Ok(())
                } else {
                    Err(StreamFailure::Truncated)
                };
            }
            let data = match window.block(&packed[4..], false, LZ4_LEGACY_BLOCK) {
                Ok(data) => data,
                Err(_) if short => return Ok(()),
                Err(error) => return Err(block_error(&error, false)),
            };
            input.consume(4 + size);
            let empty = data.is_empty();
            self.write(data, output)?;
            if empty {
                return Ok(());
            }
        }
    }

    /// Note that a decode can start here, before a block.
    fn point(&self, input: u64, output: &Output<'_>, window: &Window) {
        output.point(input, || {
            Place::Lz4(Box::new(Lz4Block {
                frame: self.clone(),
                history: window.history().to_vec(),
            }))
        });
    }

    fn write(&mut self, data: &[u8], output: &mut Output<'_>) -> Result<(), StreamFailure> {
        self.size += data.len() as u64;
        if let Some(header) = self.header {
            if header.content_size.is_some_and(|size| self.size > size) {
                return Err(StreamFailure::CheckMismatch {
                    check: "LZ4 content size",
                });
            }
            if header.content_check {
                self.content.write(data);
            }
        }
        data.chunks(CHUNK).try_for_each(|chunk| output.write(chunk))
    }
}

/// Why a block does not decode. `checked` says that its bytes are right.
fn block_error(error: &DecompressError, checked: bool) -> StreamFailure {
    match error {
        // `lz4 -D` does not say in the frame that it took a dictionary.
        DecompressError::OffsetOutOfBounds if checked => {
            StreamFailure::NeedsDictionary { id: None }
        }
        DecompressError::OffsetOutOfBounds => StreamFailure::damaged(
            "a block refers to data before the start of its frame, which only a frame made with a dictionary does",
        ),
        DecompressError::OutputTooSmall { .. } => {
            StreamFailure::damaged("a block holds more data than its frame allows")
        }
        _ => StreamFailure::damaged(format!("a block is not valid LZ4: {error}")),
    }
}

#[cfg(test)]
pub(in crate::archive) mod tests;
