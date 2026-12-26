//! Decoding a block: one reader for each of its coders, connected as
//! [`BlockDecoderSpec`] says. Each asks the one below it for bytes when it needs
//! them, all on one thread, so no two can wait for each other.

use std::cell::Cell;
use std::io::{self, BufRead, BufReader, Read};
use std::rc::Rc;

use lzma_rust2::filter::{bcj::BcjReader, bcj2::Bcj2Reader, delta::DeltaReader};
use lzma_rust2::{Lzma2Reader, LzmaReader};

use super::aes::{Decrypted, Password};
use super::coders::{
    BUFFER_BYTES, BlockDecoderSpec, Branch, Filter, Input, Kind, Method, Node, Packed, window,
};
use super::forks::{BrotliReader, ZstdReader};
use super::{ArchiveError, DecoderMemory, decoder_error, invalid};

/// Where the packed streams of an archive are read from. The streams of one block
/// are read by turns.
pub(super) trait PackedSource: Clone {
    fn read_at(&self, offset: u64, output: &mut [u8]) -> io::Result<usize>;
}

/// One packed stream.
struct PackedReader<S> {
    source: S,
    next: Packed,
}

impl<S: PackedSource> Read for PackedReader<S> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let length = output
            .len()
            .min(usize::try_from(self.next.size).unwrap_or(usize::MAX));
        if length == 0 {
            return Ok(0);
        }
        let count = self
            .source
            .read_at(self.next.start, &mut output[..length])?;
        self.next.start += count as u64;
        self.next.size -= count as u64;
        Ok(count)
    }
}

/// What a method reads: a packed stream, or what another coder gives.
enum Source<S: PackedSource> {
    Packed(BufReader<PackedReader<S>>),
    Coder(BufReader<Box<Stage<S>>>),
}

impl<S: PackedSource> Source<S> {
    /// Whether all of it was read.
    fn finish(self) -> Result<(), ArchiveError> {
        let short = || invalid("compressed data does not fill the packed block");
        match self {
            Self::Packed(input) => {
                if input.buffer().is_empty() && input.get_ref().next.size == 0 {
                    Ok(())
                } else {
                    Err(short())
                }
            }
            Self::Coder(input) => {
                if input.buffer().is_empty() && input.get_ref().left == 0 {
                    input.into_inner().finish()
                } else {
                    Err(short())
                }
            }
        }
    }
}

impl<S: PackedSource> Read for Source<S> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Packed(reader) => reader.read(output),
            Self::Coder(reader) => reader.read(output),
        }
    }
}

impl<S: PackedSource> BufRead for Source<S> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        match self {
            Self::Packed(reader) => reader.fill_buf(),
            Self::Coder(reader) => reader.fill_buf(),
        }
    }

    fn consume(&mut self, amount: usize) {
        match self {
            Self::Packed(reader) => reader.consume(amount),
            Self::Coder(reader) => reader.consume(amount),
        }
    }
}

/// Turns around the bytes of each unit. Bytes after the last whole unit stay.
struct SwapReader<R> {
    inner: R,
    unit: usize,
    buffer: Vec<u8>,
    start: usize,
    end: usize,
}

impl<R: Read> SwapReader<R> {
    fn new(inner: R, unit: u8) -> Self {
        Self {
            inner,
            unit: usize::from(unit),
            buffer: vec![0; BUFFER_BYTES],
            start: 0,
            end: 0,
        }
    }

    fn fill(&mut self) -> io::Result<()> {
        let mut filled = 0;
        while filled < self.buffer.len() {
            match self.inner.read(&mut self.buffer[filled..]) {
                Ok(0) => break,
                Ok(count) => filled += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        for unit in self.buffer[..filled].chunks_exact_mut(self.unit) {
            unit.reverse();
        }
        (self.start, self.end) = (0, filled);
        Ok(())
    }
}

impl<R: Read> Read for SwapReader<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.start == self.end {
            self.fill()?;
        }
        let count = output.len().min(self.end - self.start);
        output[..count].copy_from_slice(&self.buffer[self.start..][..count]);
        self.start += count;
        Ok(count)
    }
}

/// A coder. The BZip2 and Deflate decoders read through the buffer of their input
/// and take only the bytes they use, so the check at the end sees what they left.
enum Decoder<S: PackedSource> {
    Aes(Box<Decrypted<Source<S>>>),
    Stored(Source<S>),
    Lzma(Box<LzmaReader<Source<S>>>),
    Lzma2(Box<Lzma2Reader<Source<S>>>),
    Bzip2(Box<bzip2::bufread::BzDecoder<Source<S>>>),
    Deflate(Box<flate2::bufread::DeflateDecoder<Source<S>>>),
    Deflate64(Box<deflate64::Deflate64Decoder<Source<S>>>),
    Ppmd(Box<ppmd_rust::Ppmd7Decoder<Source<S>>>),
    Zstd(Box<ZstdReader<Source<S>>>),
    Brotli(Box<BrotliReader<Source<S>>>),
    Branch(Box<BcjReader<Source<S>>>),
    Delta(Box<DeltaReader<Source<S>>>),
    Swap(Box<SwapReader<Source<S>>>),
    Bcj2(Box<Bcj2Reader<Source<S>>>),
}

impl<S: PackedSource> Read for Decoder<S> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Aes(reader) => reader.read(output),
            Self::Stored(reader) => reader.read(output),
            Self::Lzma(reader) => reader.read(output),
            Self::Lzma2(reader) => reader.read(output),
            Self::Bzip2(reader) => reader.read(output),
            Self::Deflate(reader) => reader.read(output),
            Self::Deflate64(reader) => reader.read(output),
            Self::Ppmd(reader) => reader.read(output),
            Self::Zstd(reader) => reader.read(output),
            Self::Brotli(reader) => reader.read(output),
            Self::Branch(reader) => reader.read(output),
            Self::Delta(reader) => reader.read(output),
            Self::Swap(reader) => reader.read(output),
            Self::Bcj2(reader) => reader.read(output),
        }
    }
}

/// How many decoded bytes an operation may still make. It outlives the decoder of
/// a block, and counts what is thrown away too.
pub(super) type Allowance = Rc<Cell<u64>>;

/// A coder that gives the bytes the archive says it has, and no more.
pub(super) struct Stage<S: PackedSource> {
    decoder: Decoder<S>,
    left: u64,
    /// Set for the methods that unpack the data of the block, and not for
    /// those that unpack what another method reads.
    allowance: Option<Allowance>,
}

impl<S: PackedSource> Stage<S> {
    pub(super) fn new(
        spec: &BlockDecoderSpec,
        source: &S,
        password: Option<&Password>,
        memory: DecoderMemory,
        allowance: Option<&Allowance>,
    ) -> Result<Self, ArchiveError> {
        Self::of(&spec.root, source, password, memory, allowance)
    }

    fn of(
        node: &Node,
        source: &S,
        password: Option<&Password>,
        memory: DecoderMemory,
        allowance: Option<&Allowance>,
    ) -> Result<Self, ArchiveError> {
        // Below a method, the bytes are packed ones again.
        let below = match node.kind {
            Kind::Method { .. } => None,
            _ => allowance,
        };
        let open = |input: &Input, allowance: Option<&Allowance>| {
            Ok::<_, ArchiveError>(match input {
                Input::Packed(packed) => Source::Packed(BufReader::with_capacity(
                    BUFFER_BYTES,
                    PackedReader {
                        source: source.clone(),
                        next: *packed,
                    },
                )),
                Input::Coder(node) => Source::Coder(BufReader::with_capacity(
                    BUFFER_BYTES,
                    Box::new(Self::of(node, source, password, memory, allowance)?),
                )),
            })
        };
        let decoder = match &node.kind {
            Kind::Aes { properties, input } => {
                let password = password.ok_or_else(|| invalid("missing password"))?;
                let input = open(input, below)?;
                Decoder::Aes(Box::new(Decrypted::new(input, properties, password)?))
            }
            Kind::Method { method, input } => {
                Decoder::method(*method, node.size, memory, open(input, below)?)?
            }
            Kind::Filter { filter, input } => Decoder::filter(*filter, open(input, below)?),
            Kind::Bcj2([main, call, jump, choices]) => {
                // The last stream has no byte of the data.
                let inputs = vec![
                    open(main, below)?,
                    open(call, below)?,
                    open(jump, below)?,
                    open(choices, None)?,
                ];
                Decoder::Bcj2(Box::new(Bcj2Reader::new(inputs, node.size)))
            }
        };
        Ok(Self {
            decoder,
            left: node.size,
            allowance: allowance
                .filter(|_| matches!(node.kind, Kind::Method { .. }))
                .map(Rc::clone),
        })
    }

    /// Check that the data ends where the archive says, for each coder of the
    /// block, and that they used all of the packed streams.
    pub(super) fn finish(mut self) -> Result<(), ArchiveError> {
        if self.left != 0 {
            return Err(invalid("truncated entry payload"));
        }
        // PPMd data has no end of its own, and goes on with anything.
        if !matches!(self.decoder, Decoder::Ppmd(_) | Decoder::Aes(_))
            && self.decoder.read(&mut [0]).map_err(decoder_error)? != 0
        {
            return Err(invalid("surplus bytes at the end of a block"));
        }
        let input = match self.decoder {
            Decoder::Aes(mut reader) => {
                // Only the padding of the last block is left.
                let mut padding = [0; 16];
                let mut count = 0;
                loop {
                    if count == padding.len() {
                        return Err(invalid("compressed data does not fill the packed block"));
                    }
                    match reader.read(&mut padding[count..]) {
                        Ok(0) => break,
                        Ok(read) => count += read,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                        Err(error) => return Err(decoder_error(error)),
                    }
                }
                reader.into_inner()
            }
            Decoder::Stored(input) => input,
            Decoder::Lzma(reader) => {
                let (input, unread) = reader.into_parts();
                if !unread.is_empty() {
                    return Err(invalid("unconsumed packed LZMA bytes"));
                }
                input
            }
            Decoder::Lzma2(reader) => reader.into_inner(),
            Decoder::Bzip2(reader) => reader.into_inner(),
            Decoder::Deflate(reader) => reader.into_inner(),
            Decoder::Deflate64(reader) => reader.into_inner(),
            Decoder::Ppmd(reader) => reader.into_inner(),
            Decoder::Zstd(reader) => reader.into_inner(),
            Decoder::Brotli(reader) => reader.into_inner(),
            Decoder::Branch(reader) => reader.into_inner(),
            Decoder::Delta(reader) => reader.into_inner(),
            Decoder::Swap(reader) => reader.inner,
            Decoder::Bcj2(reader) => {
                for input in reader.finish().map_err(decoder_error)? {
                    input.finish()?;
                }
                return Ok(());
            }
        };
        input.finish()
    }
}

impl<S: PackedSource> Decoder<S> {
    fn method(
        method: Method,
        size: u64,
        memory: DecoderMemory,
        input: Source<S>,
    ) -> Result<Self, ArchiveError> {
        Ok(match method {
            Method::Stored => Self::Stored(input),
            Method::Lzma {
                dictionary,
                properties,
            } => {
                let window = window(dictionary, size);
                let mut reader = LzmaReader::new_with_props(input, size, properties, window, None)
                    .map_err(decoder_error)?;
                reader.set_relaxed_end_condition(false);
                Self::Lzma(Box::new(reader))
            }
            Method::Lzma2 { dictionary } => Self::Lzma2(Box::new(Lzma2Reader::new(
                input,
                window(dictionary, size),
                None,
            ))),
            Method::Bzip2 => Self::Bzip2(Box::new(bzip2::bufread::BzDecoder::new(input))),
            Method::Deflate => Self::Deflate(Box::new(flate2::bufread::DeflateDecoder::new(input))),
            Method::Deflate64 => {
                Self::Deflate64(Box::new(deflate64::Deflate64Decoder::with_buffer(input)))
            }
            Method::Zstd => Self::Zstd(Box::new(ZstdReader::new(input, size, memory))),
            Method::Brotli => Self::Brotli(Box::new(BrotliReader::new(input, size))),
            Method::Ppmd { order, memory } => {
                let reader = ppmd_rust::Ppmd7Decoder::new(input, order, memory);
                Self::Ppmd(Box::new(reader.map_err(|error| match error {
                    ppmd_rust::Error::IoError(error) => decoder_error(error),
                    ppmd_rust::Error::MemoryAllocation => {
                        io::Error::from(io::ErrorKind::OutOfMemory).into()
                    }
                    _ => invalid("invalid PPMd data"),
                })?))
            }
        })
    }

    fn filter(filter: Filter, input: Source<S>) -> Self {
        let (branch, start) = match filter {
            Filter::Branch { branch, start } => (branch, start as usize),
            Filter::Delta { distance } => {
                return Self::Delta(Box::new(DeltaReader::new(input, usize::from(distance))));
            }
            Filter::Swap { unit } => return Self::Swap(Box::new(SwapReader::new(input, unit))),
        };
        Self::Branch(Box::new(match branch {
            Branch::X86 => BcjReader::new_x86(input, start),
            Branch::Arm => BcjReader::new_arm(input, start),
            Branch::ArmThumb => BcjReader::new_arm_thumb(input, start),
            Branch::Arm64 => BcjReader::new_arm64(input, start),
            Branch::PowerPc => BcjReader::new_ppc(input, start),
            Branch::Sparc => BcjReader::new_sparc(input, start),
            Branch::Ia64 => BcjReader::new_ia64(input, start),
            Branch::RiscV => BcjReader::new_riscv(input, start),
        }))
    }
}

impl<S: PackedSource> Read for Stage<S> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let mut length = output
            .len()
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        if length == 0 {
            return Ok(0);
        }
        if let Some(allowance) = &self.allowance {
            let remaining = allowance.get();
            if remaining == 0 {
                return Err(io::Error::other(ArchiveError::LimitExceeded(
                    "7z decoded bytes, including solid prefix and filter lookahead".into(),
                )));
            }
            length = length.min(usize::try_from(remaining).unwrap_or(usize::MAX));
        }
        let result = self.decoder.read(&mut output[..length]);
        // The decoder can produce bytes before detecting a damaged chunk.
        // Charge the full request on error because Read cannot report them.
        let made = result.as_ref().copied().unwrap_or(length) as u64;
        if let Some(allowance) = &self.allowance {
            allowance.set(allowance.get() - made);
        }
        if result.is_ok() {
            self.left -= made;
        }
        result
    }
}
