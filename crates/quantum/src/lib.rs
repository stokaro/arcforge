//! A decoder of Quantum, the compression method 2 of Microsoft cabinets.
//!
//! Quantum is an LZ77 compressor with a window of 2^10 to 2^21 bytes and an
//! adaptive arithmetic coder. In a cabinet, a folder's data is a series of
//! frames, one per data block: each frame decodes to 32 KiB, the last of a
//! folder to less, and no match crosses from one frame into the next. The
//! arithmetic coder starts again with each frame, while the window and the
//! models go on from one frame to the next through the whole folder.
//!
//! The crate reads frames only: the cabinet's records, block checksums and
//! the joining of a block split between two cabinets are the caller's. Give
//! [`Decoder::decode_frame`] each block's data and the size it declares, in
//! the folder's order, with a new decoder (or [`Decoder::reset`]) for each
//! folder.
//!
//! ```
//! use arcforge_quantum::Decoder;
//!
//! // The literals "abc" and a match of 6 bytes 3 back, in a 1 KiB window.
//! let frame = [0xc8, 0x53, 0xec, 0x9e, 0xd0, 0x00, 0x00];
//! let mut decoder = Decoder::new(10).unwrap();
//! let mut output = Vec::new();
//! decoder.decode_frame(&frame, 9, &mut output).unwrap();
//! assert_eq!(output, b"abcabcabc");
//! ```
//!
//! The decoder keeps the window, 2^`window_bits` bytes, and a few
//! kilobytes of models. It never allocates more, whatever the data holds,
//! and refuses a match that reaches before the folder's start or past the
//! frame's end.

mod coder;
mod model;
mod tables;

use std::fmt;

use coder::{Arithmetic, Bits};
use model::Model;
use tables::{LENGTH, LENGTH_SLOTS, POSITION, SHORT3_SLOTS, SHORT4_SLOTS, position_slots};

/// The smallest and largest windows, as powers of two.
pub const MIN_WINDOW_BITS: u8 = 10;
pub const MAX_WINDOW_BITS: u8 = 21;
/// The most a frame decodes to.
pub const FRAME_SIZE: usize = 32 * 1024;

/// Why a frame cannot be decoded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    /// A window that is not 2^10 to 2^21 bytes.
    Window(u8),
    /// A frame that declares more than [`FRAME_SIZE`] bytes.
    FrameSize(usize),
    /// A match whose offset reaches before the first byte of the folder.
    BeforeStart { offset: u32, decoded: u64 },
    /// A match that runs past the end of its frame.
    PastFrame { length: u32, left: usize },
    /// A frame that ends before the bits the decoder reads from it.
    Truncated,
    /// A frame after one that failed: the window and models are no longer
    /// those of the folder, so nothing can be read until a reset.
    Failed,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Window(bits) => write!(
                formatter,
                "a Quantum window of 2^{bits} bytes, which is not 2^{MIN_WINDOW_BITS} to 2^{MAX_WINDOW_BITS}"
            ),
            Self::FrameSize(size) => write!(
                formatter,
                "a Quantum frame of {size} bytes, more than the {FRAME_SIZE} a frame holds"
            ),
            Self::BeforeStart { offset, decoded } => write!(
                formatter,
                "a match {offset} bytes back, after only {decoded} bytes of the folder"
            ),
            Self::PastFrame { length, left } => write!(
                formatter,
                "a match of {length} bytes with only {left} left in the frame"
            ),
            Self::Truncated => formatter.write_str("the frame ends before its Quantum data does"),
            Self::Failed => formatter.write_str("an earlier frame of the folder failed"),
        }
    }
}

impl std::error::Error for Error {}

/// The models of one folder: the selector, four literal models, the
/// positions of the matches of 3, 4 and more bytes, and the lengths of the
/// longer ones.
#[derive(Clone, Debug)]
struct Models {
    selector: Model,
    literals: [Model; 4],
    short3: Model,
    short4: Model,
    long_position: Model,
    long_length: Model,
}

impl Models {
    fn new(window_bits: u8) -> Self {
        let slots = position_slots(window_bits);
        Self {
            selector: Model::new(0, 7),
            literals: [
                Model::new(0, 64),
                Model::new(64, 64),
                Model::new(128, 64),
                Model::new(192, 64),
            ],
            short3: Model::new(0, slots.min(SHORT3_SLOTS)),
            short4: Model::new(0, slots.min(SHORT4_SLOTS)),
            long_position: Model::new(0, slots),
            long_length: Model::new(0, LENGTH_SLOTS),
        }
    }

    fn reset(&mut self) {
        self.selector.reset();
        for model in &mut self.literals {
            model.reset();
        }
        self.short3.reset();
        self.short4.reset();
        self.long_position.reset();
        self.long_length.reset();
    }
}

/// The decoder of one folder's frames.
#[derive(Clone)]
pub struct Decoder {
    window_bits: u8,
    window: Box<[u8]>,
    /// Where the next byte goes in the window.
    position: usize,
    /// Bytes of the folder decoded so far.
    decoded: u64,
    models: Models,
    failed: bool,
}

impl fmt::Debug for Decoder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Decoder")
            .field("window_bits", &self.window_bits)
            .field("decoded", &self.decoded)
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl Decoder {
    /// A decoder for a window of 2^`window_bits` bytes, the value in a
    /// cabinet's folder record.
    pub fn new(window_bits: u8) -> Result<Self, Error> {
        if !(MIN_WINDOW_BITS..=MAX_WINDOW_BITS).contains(&window_bits) {
            return Err(Error::Window(window_bits));
        }
        Ok(Self {
            window_bits,
            window: vec![0; 1 << window_bits].into_boxed_slice(),
            position: 0,
            decoded: 0,
            models: Models::new(window_bits),
            failed: false,
        })
    }

    /// The window's size in bytes, the memory the decoder keeps.
    pub fn window_size(&self) -> usize {
        self.window.len()
    }

    /// Bytes decoded since the decoder started or was reset.
    pub fn decoded(&self) -> u64 {
        self.decoded
    }

    /// Start a new folder.
    pub fn reset(&mut self) {
        self.position = 0;
        self.decoded = 0;
        self.models.reset();
        self.failed = false;
    }

    /// Decode the frame `data` into `output`, which is cleared first and
    /// then holds the `size` bytes the frame decodes to.
    ///
    /// After an error the decoder refuses every frame until it is reset.
    pub fn decode_frame(
        &mut self,
        data: &[u8],
        size: usize,
        output: &mut Vec<u8>,
    ) -> Result<(), Error> {
        output.clear();
        if self.failed {
            return Err(Error::Failed);
        }
        if size > FRAME_SIZE {
            self.failed = true;
            return Err(Error::FrameSize(size));
        }
        output.reserve(size);
        let result = self.frame(data, size, output);
        if result.is_err() {
            self.failed = true;
            output.clear();
        }
        result
    }

    fn frame(&mut self, data: &[u8], size: usize, output: &mut Vec<u8>) -> Result<(), Error> {
        if size == 0 {
            return Ok(());
        }
        let mut bits = Bits::new(data);
        let mut coder = Arithmetic::new(&mut bits);
        while output.len() < size {
            if bits.overran() {
                return Err(Error::Truncated);
            }
            let selector = coder.symbol(&mut self.models.selector, &mut bits);
            let (length, model) = match selector {
                0..=3 => {
                    let model = &mut self.models.literals[usize::from(selector)];
                    let byte = coder.symbol(model, &mut bits) as u8;
                    self.put(byte, output);
                    continue;
                }
                4 => (3, &mut self.models.short3),
                5 => (4, &mut self.models.short4),
                _ => {
                    let slot =
                        LENGTH[usize::from(coder.symbol(&mut self.models.long_length, &mut bits))];
                    let length = slot.base + bits.bits(slot.extra) + 5;
                    (length, &mut self.models.long_position)
                }
            };
            let slot = POSITION[usize::from(coder.symbol(model, &mut bits))];
            let offset = slot.base + bits.bits(slot.extra) + 1;
            self.copy(length, offset, size, output)?;
        }
        if bits.overran() {
            return Err(Error::Truncated);
        }
        Ok(())
    }

    fn put(&mut self, byte: u8, output: &mut Vec<u8>) {
        self.window[self.position] = byte;
        self.position = (self.position + 1) & (self.window.len() - 1);
        self.decoded += 1;
        output.push(byte);
    }

    fn copy(
        &mut self,
        length: u32,
        offset: u32,
        size: usize,
        output: &mut Vec<u8>,
    ) -> Result<(), Error> {
        if u64::from(offset) > self.decoded {
            return Err(Error::BeforeStart {
                offset,
                decoded: self.decoded,
            });
        }
        let left = size - output.len();
        if length as usize > left {
            return Err(Error::PastFrame { length, left });
        }
        // The largest offset of a window is its size, and reaches the byte
        // about to be replaced; one byte at a time, each is read before it
        // is written over.
        let mask = self.window.len() - 1;
        let mut from = self.position.wrapping_sub(offset as usize) & mask;
        for _ in 0..length {
            let byte = self.window[from];
            from = (from + 1) & mask;
            self.put(byte, output);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_outside_the_format_are_refused() {
        assert_eq!(Decoder::new(9).unwrap_err(), Error::Window(9));
        assert_eq!(Decoder::new(22).unwrap_err(), Error::Window(22));
        assert_eq!(Decoder::new(21).unwrap().window_size(), 2 << 20);
    }

    #[test]
    fn a_frame_larger_than_32_kib_is_refused_before_it_is_read() {
        let mut decoder = Decoder::new(15).unwrap();
        let mut output = vec![1];
        assert_eq!(
            decoder.decode_frame(&[], FRAME_SIZE + 1, &mut output),
            Err(Error::FrameSize(FRAME_SIZE + 1))
        );
        assert!(output.is_empty());
    }

    #[test]
    fn an_empty_frame_reads_nothing() {
        let mut decoder = Decoder::new(15).unwrap();
        let mut output = Vec::new();
        decoder.decode_frame(&[], 0, &mut output).unwrap();
        assert!(output.is_empty());
        assert_eq!(decoder.decoded(), 0);
    }
}
