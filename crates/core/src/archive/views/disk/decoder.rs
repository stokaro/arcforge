//! Decode one block that lies in memory as a whole. The room for its data is
//! known, so no codec needs a window of its own, and one decoder serves all
//! blocks of a reader.
use super::super::index::bad;
use super::lzo;
use super::packed::Codec;
use crate::archive::{ArchiveError, backends, stream::StreamFormat};
use flate2::{Decompress, FlushDecompress, Status};
use std::io::Read as _;

#[derive(Default)]
pub(in crate::archive::views) struct Decoder {
    inflate: Option<Decompress>,
    zstd: Option<Box<zstd_codec::Decoder>>,
}

impl std::fmt::Debug for Decoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Decoder")
    }
}

fn damaged(codec: &str) -> ArchiveError {
    bad(&format!("damaged {codec} block"))
}

fn too_long(codec: &str) -> ArchiveError {
    bad(&format!("a {codec} block is longer than its recorded size"))
}

impl Decoder {
    /// Decode `packed` into `out`, which holds the data afterward, at most
    /// `most` bytes. The result is how many bytes of `packed` the block takes:
    /// some formats fill the rest of a sector.
    pub fn decode(
        &mut self,
        codec: Codec,
        packed: &[u8],
        out: &mut Vec<u8>,
        most: usize,
    ) -> Result<usize, ArchiveError> {
        if let Some(format) = codec.stream() {
            backends::require_stream(format)?;
        }
        out.resize(most, 0);
        let result = match codec {
            Codec::Deflate => self.inflate(false, packed, out),
            Codec::Xz => xz(packed, out),
            Codec::Lzma => lzma(packed, out),
            Codec::Lz4 => lz4(packed, out),
            Codec::Zstd => self.zstd(packed, out),
            Codec::Lzo => lzo::decode(packed, out).map_err(|failure| match failure {
                lzo::Failure::Damaged => damaged("LZO"),
                lzo::Failure::TooLong => too_long("LZO"),
            }),
            _ => self.inflate(true, packed, out),
        };
        match result {
            Ok((used, len)) => {
                out.truncate(len);
                Ok(used)
            }
            Err(error) => {
                out.clear();
                Err(error)
            }
        }
    }

    /// Decode raw Deflate data that can lack its end mark. It has to fill the
    /// `size` bytes of `out`.
    pub fn inflate_unmarked(
        &mut self,
        packed: &[u8],
        out: &mut Vec<u8>,
        size: usize,
    ) -> Result<(), ArchiveError> {
        backends::require_stream(StreamFormat::DeflateRaw)?;
        out.resize(size, 0);
        let decoder = self.inflate.get_or_insert_with(|| Decompress::new(false));
        decoder.reset(false);
        let status = decoder.decompress(packed, out, FlushDecompress::Finish);
        let whole = decoder.total_out() as usize == size
            // Data that is left over belongs to a longer block.
            && (matches!(status, Ok(Status::StreamEnd))
                || status.is_ok() && decoder.total_in() as usize == packed.len());
        if !whole {
            out.clear();
            return Err(damaged("Deflate"));
        }
        Ok(())
    }

    fn inflate(
        &mut self,
        zlib: bool,
        packed: &[u8],
        out: &mut [u8],
    ) -> Result<(usize, usize), ArchiveError> {
        let decoder = self.inflate.get_or_insert_with(|| Decompress::new(zlib));
        decoder.reset(zlib);
        let status = decoder.decompress(packed, out, FlushDecompress::Finish);
        let len = decoder.total_out() as usize;
        match status {
            Ok(Status::StreamEnd) => Ok((decoder.total_in() as usize, len)),
            Ok(_) if len == out.len() => Err(too_long("Deflate")),
            _ => Err(damaged("Deflate")),
        }
    }

    /// The data goes straight to its place, so the window takes no memory.
    fn zstd(&mut self, packed: &[u8], out: &mut [u8]) -> Result<(usize, usize), ArchiveError> {
        let end = frame_end(packed).ok_or_else(|| damaged("Zstandard"))?;
        let decoder = self.zstd.get_or_insert_with(Box::default);
        match decoder.decode(&packed[..end], out) {
            Ok(len) => Ok((end, len)),
            Err(zstd_codec::Error::OutputTooSmall) => Err(too_long("Zstandard")),
            Err(zstd_codec::Error::WindowTooLarge | zstd_codec::Error::Dictionary) => {
                Err(ArchiveError::Unsupported(
                    "A Zstandard block needs a dictionary or a window that ArcForge does not have."
                        .into(),
                ))
            }
            Err(_) => Err(damaged("Zstandard")),
        }
    }
}

/// Where the Zstandard frame at the start of `packed` ends: behind its last
/// block and its checksum. A cluster of QCOW2 has the rest of a sector there.
fn frame_end(packed: &[u8]) -> Option<usize> {
    let descriptor = *packed.get(4)?;
    let single = descriptor & 0x20 != 0;
    let size = match descriptor >> 6 {
        0 => usize::from(single),
        kind => 1 << kind,
    };
    let dictionary = [0, 1, 2, 4][usize::from(descriptor & 3)];
    let mut at = 5 + usize::from(!single) + dictionary + size;
    loop {
        let head = packed.get(at..at + 3)?;
        let head = usize::from(head[0]) | usize::from(head[1]) << 8 | usize::from(head[2]) << 16;
        // A block of one repeated byte has that byte.
        at += 3 + if head >> 1 & 3 == 1 { 1 } else { head >> 3 };
        if head & 1 == 1 {
            break;
        }
    }
    at += if descriptor & 4 != 0 { 4 } else { 0 };
    (at <= packed.len()).then_some(at)
}

fn lz4(packed: &[u8], out: &mut [u8]) -> Result<(usize, usize), ArchiveError> {
    match lz4_flex::block::decompress_into(packed, out) {
        Ok(len) => Ok((packed.len(), len)),
        Err(lz4_flex::block::DecompressError::OutputTooSmall { .. }) => Err(too_long("LZ4")),
        Err(_) => Err(damaged("LZ4")),
    }
}

/// The window grows with the data, so the declared dictionary costs nothing.
fn xz(packed: &[u8], out: &mut [u8]) -> Result<(usize, usize), ArchiveError> {
    use lzma_rust2::{Action, Status, XzStream};
    let mut decoder = XzStream::new(false);
    let (mut used, mut len) = (0, 0);
    // Behind a filter the decoder reads the end of the stream only when it has
    // room for more data.
    let mut spare = [0];
    loop {
        let full = len == out.len();
        let room = if full { &mut spare } else { &mut out[len..] };
        let step = decoder
            .process(&packed[used..], room, Action::Finish)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::Unsupported => ArchiveError::Unsupported(format!(
                    "An XZ block uses a feature that ArcForge does not read: {error}"
                )),
                _ => damaged("XZ"),
            })?;
        if full && step.bytes_produced != 0 {
            return Err(too_long("XZ"));
        }
        used += step.bytes_consumed;
        len += step.bytes_produced;
        if step.status == Status::StreamEnd {
            return Ok((used, len));
        }
        if step.bytes_consumed == 0 && step.bytes_produced == 0 {
            return Err(damaged("XZ"));
        }
    }
}

/// The form of `.lzma` files: a header with the size, or an end mark.
fn lzma(packed: &[u8], out: &mut [u8]) -> Result<(usize, usize), ArchiveError> {
    let mut decoder = lzma_rust2::LzmaReader::new_mem_limit(packed, u32::MAX, None)
        .map_err(|_| damaged("LZMA"))?;
    let mut len = 0;
    while len < out.len() {
        match decoder.read(&mut out[len..]) {
            Ok(0) => return Ok((packed.len(), len)),
            Ok(count) => len += count,
            Err(_) => return Err(damaged("LZMA")),
        }
    }
    match decoder.read(&mut [0]) {
        Ok(0) => Ok((packed.len(), len)),
        Ok(_) => Err(too_long("LZMA")),
        Err(_) => Err(damaged("LZMA")),
    }
}

impl Codec {
    /// The stream format whose decoder it uses.
    pub(super) fn stream(self) -> Option<StreamFormat> {
        Some(match self {
            Self::Zlib | Self::AppleZlib => StreamFormat::Zlib,
            Self::Deflate => StreamFormat::DeflateRaw,
            Self::Xz => StreamFormat::Xz,
            Self::Lzma => StreamFormat::LzmaAlone,
            Self::Lz4 => StreamFormat::Lz4,
            Self::Zstd => StreamFormat::Zstd,
            Self::IszBzip2 => StreamFormat::Bzip2,
            Self::Lzo | Self::AppleLzvn | Self::AppleLzfse => return None,
        })
    }
}
