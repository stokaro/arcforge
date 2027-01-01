//! The methods that a new ZIP entry can be compressed with.

use std::io::{self, Write};

use flate2::Compression;
use flate2::write::DeflateEncoder;
use miniz_oxide::DataFormat;

use super::super::super::stream::{
    DeflateBackend, MinizWriter, ZipEncoder, zip_deflate_way, zip_encoder_memory,
};
use super::super::super::{
    ArchiveError, CreateCompression, DecoderMemory, ZIP_BZIP2_LEVELS, ZIP_DEFLATE_LEVELS,
    ZIP_LZMA_LEVELS, ZIP_ZSTD_LEVELS,
};

/// The method field of the headers.
pub(super) const fn method_id(compression: CreateCompression) -> u16 {
    match compression {
        CreateCompression::Stored => 0,
        CreateCompression::Deflate { .. } => 8,
        CreateCompression::Bzip2 { .. } => 12,
        CreateCompression::Lzma { .. } => 14,
        CreateCompression::Zstd { .. } => 93,
    }
}

/// Refuse a level that the method does not have.
pub(super) fn check_level(compression: CreateCompression) -> Result<(), ArchiveError> {
    let (name, level, levels) = match compression {
        CreateCompression::Stored => return Ok(()),
        CreateCompression::Deflate { level } => ("Deflate", level, ZIP_DEFLATE_LEVELS),
        CreateCompression::Bzip2 { level } => ("bzip2", level, ZIP_BZIP2_LEVELS),
        CreateCompression::Lzma { level } => ("LZMA", level, ZIP_LZMA_LEVELS),
        CreateCompression::Zstd { level } => ("Zstandard", level, ZIP_ZSTD_LEVELS),
    };
    if levels.contains(&level) {
        return Ok(());
    }
    Err(ArchiveError::Unsupported(format!(
        "{name} level must be {} through {}",
        levels.start(),
        levels.end()
    )))
}

/// The same for an entry from a reader, which can have Deflate without
/// compression, too: see [`Compressor::new`].
pub(super) fn check_entry_level(compression: CreateCompression) -> Result<(), ArchiveError> {
    match compression {
        CreateCompression::Deflate { level: 0 } => Ok(()),
        _ => check_level(compression),
    }
}

/// Refuse a method that takes more memory than `memory` allows for an entry
/// of `size` bytes, or of any size. Nothing is allocated for it.
pub(super) fn check_memory(
    compression: CreateCompression,
    size: Option<u64>,
    memory: DecoderMemory,
) -> Result<(), ArchiveError> {
    match zip_encoder_memory(compression, size) {
        Some(needed) => memory.check(needed).map_err(|error| match error {
            ArchiveError::MemoryNeeded { needed, limit } => {
                ArchiveError::EncoderMemoryNeeded { needed, limit }
            }
            error => error,
        }),
        None => Ok(()),
    }
}

/// Compresses the data of one entry.
pub(super) enum Compressor<W: Write> {
    Stored(W),
    ZlibRs(DeflateEncoder<W>),
    Miniz(MinizWriter<W>),
    Other(ZipEncoder<W>),
}

impl<W: Write> Compressor<W> {
    /// `size` is that of the entry, where it is known.
    pub(super) fn new(
        compression: CreateCompression,
        size: Option<u64>,
        sink: W,
    ) -> Result<Self, ArchiveError> {
        Ok(match compression {
            CreateCompression::Stored => Self::Stored(sink),
            // The levels below begin with 1. These are Deflate blocks that
            // hold the data as it is.
            CreateCompression::Deflate { level: 0 } => {
                Self::ZlibRs(DeflateEncoder::new(sink, Compression::none()))
            }
            CreateCompression::Deflate { level } => {
                let way = zip_deflate_way(u32::from(level));
                match way.backend {
                    DeflateBackend::MinizOxide => {
                        Self::Miniz(MinizWriter::new(sink, DataFormat::Raw, way.level))
                    }
                    DeflateBackend::ZlibRs => Self::ZlibRs(DeflateEncoder::new(
                        sink,
                        Compression::new(u32::from(way.level)),
                    )),
                }
            }
            CreateCompression::Bzip2 { .. }
            | CreateCompression::Lzma { .. }
            | CreateCompression::Zstd { .. } => {
                Self::Other(ZipEncoder::new(compression, size, sink)?)
            }
        })
    }

    pub(super) fn finish(self) -> io::Result<W> {
        match self {
            Self::Stored(sink) => Ok(sink),
            Self::ZlibRs(encoder) => encoder.finish(),
            Self::Miniz(encoder) => encoder.finish(),
            Self::Other(encoder) => encoder.finish(),
        }
    }
}

impl<W: Write> Write for Compressor<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Stored(sink) => sink.write(bytes),
            Self::ZlibRs(encoder) => encoder.write(bytes),
            Self::Miniz(encoder) => encoder.write(bytes),
            Self::Other(encoder) => encoder.write(bytes),
        }
    }

    /// Data that a compressor holds stays there: a flush would change the
    /// output.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The data of an entry that was compressed whole.
pub(super) struct Deflated {
    pub output: Vec<u8>,
    pub size: u64,
    pub crc32: u32,
}

/// Compresses whole small entries, and keeps the zlib-rs state from one to
/// the next.
#[derive(Default)]
pub(super) struct WholeDeflater {
    idle: Option<(u8, DeflateEncoder<Vec<u8>>)>,
}

impl WholeDeflater {
    /// The room for the output of an entry of `size` bytes, more than any
    /// data takes. `None` for one that is not compressed whole.
    pub(super) fn output_capacity(size: usize) -> Option<usize> {
        (size <= 2 * 1024 * 1024).then_some(size + size / 8 + 1024)
    }

    /// Compress `input` as [`Compressor`] does at Deflate `level`.
    /// `checkpoint` is asked between blocks of it.
    pub(super) fn compress(
        &mut self,
        input: &[u8],
        level: u8,
        mut checkpoint: impl FnMut() -> io::Result<()>,
    ) -> io::Result<Deflated> {
        checkpoint()?;
        let capacity = Self::output_capacity(input.len())
            .ok_or_else(|| io::Error::other("the entry is too large to be compressed whole"))?;
        let mut output = Vec::new();
        output
            .try_reserve_exact(capacity)
            .map_err(io::Error::other)?;
        let way = zip_deflate_way(u32::from(level));
        let output = match way.backend {
            DeflateBackend::MinizOxide => {
                let mut encoder = MinizWriter::new(output, DataFormat::Raw, way.level);
                feed(&mut encoder, input, &mut checkpoint)?;
                encoder.finish()?
            }
            DeflateBackend::ZlibRs => {
                let mut encoder = match self.idle.take() {
                    Some((kept, mut encoder)) if kept == way.level => {
                        // The state was reset when the last entry ended.
                        *encoder.get_mut() = output;
                        encoder
                    }
                    _ => DeflateEncoder::new(output, Compression::new(u32::from(way.level))),
                };
                feed(&mut encoder, input, &mut checkpoint)?;
                let output = encoder.reset(Vec::new())?;
                self.idle = Some((way.level, encoder));
                output
            }
        };
        Ok(Deflated {
            output,
            size: input.len() as u64,
            crc32: crc32fast::hash(input),
        })
    }
}

fn feed(
    encoder: &mut impl Write,
    input: &[u8],
    checkpoint: &mut impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    for chunk in input.chunks(64 * 1024) {
        checkpoint()?;
        encoder.write_all(chunk)?;
    }
    Ok(())
}
