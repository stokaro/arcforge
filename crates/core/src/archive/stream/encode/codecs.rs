//! The encoders of every stream format that is not Deflate. A build that
//! leaves those formats out has `absent.rs` in place of this file, and none
//! of their libraries.

use std::io::{self, BufWriter, Read, Write};

use super::super::super::{ArchiveError, CreateCompression};
use super::super::StreamFormat;
use super::KeptHeader;

pub(in crate::archive) enum Encoder<W: Write> {
    Bzip2(bzip2::write::BzEncoder<W>),
    // The LZMA and Brotli encoders keep kilobytes of state inline; box
    // them so the enum stays small.
    Xz(Box<lzma_rust2::XzWriter<W>>),
    Lzip(Box<lzma_rust2::LzipWriter<W>>),
    Brotli(Box<brotli::CompressorWriter<W>>),
    Zstd(Box<zstd_codec::Writer<W>>),
}

/// ZIP needs a push writer at every level. Standalone streams and TAR
/// keep their original pull encoder at level 1 (#380).
fn zstd_level(level: u32) -> zstd_codec::Level {
    match level {
        1 => zstd_codec::Level::Fast,
        2 => zstd_codec::Level::Better,
        _ => zstd_codec::Level::Best,
    }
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
            // One frame without a declared size, which ends with its
            // checksum, as the reference tool writes by default. Level 1
            // pulls its input through [`zstd`].
            StreamFormat::Zstd if level >= 2 => Self::Zstd(Box::new(
                zstd_codec::Writer::with_state(
                    inner,
                    None,
                    zstd_codec::Encoder::new(zstd_level(level)),
                )
                .checksum(true),
            )),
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
            Self::Zstd(encoder) => encoder.as_mut(),
        }
    }

    pub(super) fn finish(self) -> io::Result<W> {
        match self {
            Self::Bzip2(encoder) => encoder.finish(),
            Self::Xz(encoder) => (*encoder).finish(),
            Self::Lzip(encoder) => (*encoder).finish(),
            Self::Brotli(encoder) => Ok((*encoder).into_inner()),
            Self::Zstd(encoder) => Ok((*encoder).finish()?.0),
        }
    }
}

/// Compress `source` as one Zstandard frame at level 1, with ruzstd's
/// fastest encoder: the frames ArcForge has always written, which a TAR's
/// save writes again with the same header.
pub(super) fn zstd(source: &mut impl Read, target: &mut impl Write) {
    ruzstd::encoding::compress(source, target, ruzstd::encoding::CompressionLevel::Fastest);
}

/// ZIP encoders other than Stored and Deflate.
pub(in crate::archive) enum ZipEncoder<W: Write> {
    Bzip2(bzip2::write::BzEncoder<W>),
    /// The range coder writes single bytes.
    Lzma(Box<lzma_rust2::LzmaWriter<BufWriter<W>>>),
    Zstd(Box<zstd_codec::Writer<W>>),
}

/// The LZMA settings of `level` for an entry of `size` bytes, where it is
/// known. A dictionary larger than the entry only takes memory, here and
/// where the entry is read.
fn zip_lzma_options(level: u8, size: Option<u64>) -> lzma_rust2::LzmaOptions {
    let mut options = lzma_rust2::LzmaOptions::with_preset(u32::from(level));
    if let Some(size) = size.and_then(|size| u32::try_from(size).ok()) {
        let whole = size
            .checked_next_power_of_two()
            .unwrap_or(u32::MAX)
            .max(lzma_rust2::DICT_SIZE_MIN);
        options.dict_size = options.dict_size.min(whole);
    }
    options
}

/// The longest dictionary of LZMA `level` in a ZIP.
pub(in crate::archive) fn zip_lzma_dictionary(level: u8) -> u64 {
    zip_lzma_options(level, None).dict_size.into()
}

/// The memory that compressing an entry of `size` bytes takes, or one of any
/// size. `None` for a method that takes little.
pub(in crate::archive) fn zip_encoder_memory(
    compression: CreateCompression,
    size: Option<u64>,
) -> Option<u64> {
    match compression {
        CreateCompression::Lzma { level } => {
            Some(u64::from(zip_lzma_options(level, size).get_memory_usage()) * 1024)
        }
        // libbzip2 names 400 kB and eight times the block, of 100 kB for
        // each level.
        CreateCompression::Bzip2 { level } => Some(400_000 + 800_000 * u64::from(level)),
        // zstd-codec 0.10.2 uses about 0.8, 1.4 or 3.3 MiB plus
        // two windows (512 KiB or 2 MiB each) and a 128 KiB block.
        // Round up with room for the writer even for unpledged input.
        CreateCompression::Zstd { level: 1 } => Some(3 << 20),
        CreateCompression::Zstd { level: 2 } => Some(7 << 20),
        CreateCompression::Zstd { .. } => Some(9 << 20),
        CreateCompression::Stored | CreateCompression::Deflate { .. } => None,
    }
}

impl<W: Write> ZipEncoder<W> {
    pub(in crate::archive) fn new(
        compression: CreateCompression,
        size: Option<u64>,
        mut inner: W,
    ) -> Result<Self, ArchiveError> {
        match compression {
            CreateCompression::Bzip2 { level } => Ok(Self::Bzip2(bzip2::write::BzEncoder::new(
                inner,
                bzip2::Compression::new(u32::from(level)),
            ))),
            CreateCompression::Lzma { level } => {
                let options = zip_lzma_options(level, size);
                // The version of the LZMA SDK, the length of the properties
                // and the properties (APPNOTE 5.8.8). The end marker says
                // where the data ends, and a flag of the entry that it is
                // there.
                let mut header = [9, 20, 5, 0, options.get_props(), 0, 0, 0, 0];
                header[5..].copy_from_slice(&options.dict_size.to_le_bytes());
                inner.write_all(&header)?;
                Ok(Self::Lzma(Box::new(
                    lzma_rust2::LzmaWriter::new_no_header(BufWriter::new(inner), &options, true)
                        .map_err(ArchiveError::from)?,
                )))
            }
            CreateCompression::Zstd { level } => Ok(Self::Zstd(Box::new(
                zstd_codec::Writer::with_state(
                    inner,
                    size,
                    zstd_codec::Encoder::new(zstd_level(u32::from(level))),
                )
                .checksum(true),
            ))),
            CreateCompression::Stored | CreateCompression::Deflate { .. } => Err(
                ArchiveError::Unsupported("no other encoder for this ZIP method".into()),
            ),
        }
    }

    pub(in crate::archive) fn finish(self) -> io::Result<W> {
        match self {
            Self::Zstd(encoder) => Ok((*encoder).finish()?.0),
            Self::Bzip2(encoder) => encoder.finish(),
            Self::Lzma(encoder) => (*encoder)
                .finish()?
                .into_inner()
                .map_err(|error| error.into_error()),
        }
    }
}

impl<W: Write> Write for ZipEncoder<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Bzip2(encoder) => encoder.write(bytes),
            Self::Lzma(encoder) => encoder.write(bytes),
            Self::Zstd(encoder) => encoder.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
