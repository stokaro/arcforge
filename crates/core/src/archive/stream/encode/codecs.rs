//! The encoders of every stream format that is not Deflate. A build that
//! leaves those formats out has `absent.rs` in place of this file, and none
//! of their libraries.

use std::io::{self, Read, Write};

use super::super::super::ArchiveError;
use super::super::StreamFormat;
use super::KeptHeader;

pub(in crate::archive) enum Encoder<W: Write> {
    Bzip2(bzip2::write::BzEncoder<W>),
    // The LZMA and Brotli encoders keep kilobytes of state inline; box
    // them so the enum stays small.
    Xz(Box<lzma_rust2::XzWriter<W>>),
    Lzip(Box<lzma_rust2::LzipWriter<W>>),
    Brotli(Box<brotli::CompressorWriter<W>>),
}

/// The XZ check type with `id`, among those [`super::writes_xz_check`]
/// names.
fn xz_check_type(id: u8) -> Option<lzma_rust2::CheckType> {
    match id {
        0x01 => Some(lzma_rust2::CheckType::Crc32),
        0x04 => Some(lzma_rust2::CheckType::Crc64),
        0x0a => Some(lzma_rust2::CheckType::Sha256),
        _ => None,
    }
}

impl<W: Write> Encoder<W> {
    pub(super) fn new(
        format: StreamFormat,
        level: u32,
        inner: W,
        kept: Option<&KeptHeader>,
    ) -> Result<Self, ArchiveError> {
        Ok(match format {
            StreamFormat::Bzip2 => Self::Bzip2(bzip2::write::BzEncoder::new(
                inner,
                bzip2::Compression::new(level),
            )),
            StreamFormat::Xz => {
                let mut options = lzma_rust2::XzOptions::with_preset(level);
                if let Some(kept) = kept {
                    if let Some(check) = kept.xz_check.and_then(xz_check_type) {
                        options.set_check_sum_type(check);
                    }
                    if let Some(size) = kept.dictionary() {
                        options.lzma_options.dict_size = size;
                    }
                }
                Self::Xz(Box::new(
                    lzma_rust2::XzWriter::new(inner, options).map_err(ArchiveError::from)?,
                ))
            }
            StreamFormat::Lzip => {
                let mut options = lzma_rust2::LzipOptions::with_preset(level);
                if let Some(size) = kept.and_then(KeptHeader::dictionary) {
                    options.lzma_options.dict_size = size;
                }
                Self::Lzip(Box::new(lzma_rust2::LzipWriter::new(inner, options)))
            }
            StreamFormat::Brotli => Self::Brotli(Box::new(brotli::CompressorWriter::new(
                inner,
                64 * 1024,
                level,
                22,
            ))),
            _ => {
                return Err(ArchiveError::Unsupported(format!(
                    "no push encoder for {}",
                    format.label()
                )));
            }
        })
    }

    pub(super) fn writer(&mut self) -> &mut dyn Write {
        match self {
            Self::Bzip2(encoder) => encoder,
            Self::Xz(encoder) => encoder.as_mut(),
            Self::Lzip(encoder) => encoder.as_mut(),
            Self::Brotli(encoder) => encoder.as_mut(),
        }
    }

    pub(super) fn finish(self) -> io::Result<W> {
        match self {
            Self::Bzip2(encoder) => encoder.finish(),
            Self::Xz(encoder) => (*encoder).finish(),
            Self::Lzip(encoder) => (*encoder).finish(),
            Self::Brotli(encoder) => Ok((*encoder).into_inner()),
        }
    }
}

/// Compress `source` as one Zstandard frame at the fastest level, the only
/// one ruzstd implements.
pub(super) fn zstd(source: &mut impl Read, target: &mut impl Write) {
    ruzstd::encoding::compress(source, target, ruzstd::encoding::CompressionLevel::Fastest);
}
