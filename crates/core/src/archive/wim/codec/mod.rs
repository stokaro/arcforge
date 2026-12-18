//! The chunk codecs of WIM. Every chunk of a resource is compressed alone,
//! so a decoder keeps nothing from one chunk to the next.

mod encode;
mod huffman;
mod lzms;
mod lzx;
mod xpress;

use super::super::ArchiveError;

pub(super) use encode::ChunkEncoder;

/// How the chunks of a resource are compressed.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) enum Codec {
    Stored,
    Xpress,
    Lzx,
    Lzms,
}

/// The chunk size of a file whose header gives none, as early writers left it.
const DEFAULT_CHUNK: u32 = 32 * 1024;

impl Codec {
    /// The identity in support records and entry facts.
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Stored => "stored",
            Self::Xpress => "xpress",
            Self::Lzx => "lzx",
            Self::Lzms => "lzms",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Stored => "None",
            Self::Xpress => "XPRESS",
            Self::Lzx => "LZX",
            Self::Lzms => "LZMS",
        }
    }

    /// The codec a solid resource's own header names.
    pub(super) fn from_number(number: u32) -> Option<Self> {
        Some(match number {
            0 => Self::Stored,
            1 => Self::Xpress,
            2 => Self::Lzx,
            3 => Self::Lzms,
            _ => return None,
        })
    }

    /// The chunk size to read with, when `chunk` is one this codec has.
    pub(super) fn chunk_size(self, chunk: u32) -> Result<u32, ArchiveError> {
        let (least, most) = match self {
            // Stored resources have no chunks; a reader takes them in steps
            // of its own.
            Self::Stored => return Ok(DEFAULT_CHUNK),
            Self::Xpress => (1 << 12, 1 << 16),
            Self::Lzx => (1 << 15, 1 << 21),
            Self::Lzms => (1 << 15, lzms::MAX_BUFFER_SIZE as u32),
        };
        let chunk = if chunk == 0 { DEFAULT_CHUNK } else { chunk };
        if chunk.is_power_of_two() && (least..=most).contains(&chunk) {
            Ok(chunk)
        } else {
            Err(ArchiveError::Unsupported(format!(
                "{} with chunks of {chunk} bytes",
                self.label()
            )))
        }
    }
}

/// The tables LZMS keeps between chunks.
const LZMS_TABLES: u64 = 320 * 1024;

/// What decoding one chunk takes: the chunk as stored and decoded, neither
/// more than `chunk` bytes, and the decoder's tables.
pub(super) fn decoder_memory(codec: Codec, chunk: u64) -> u64 {
    2 * chunk + if codec == Codec::Lzms { LZMS_TABLES } else { 0 }
}

/// Decodes chunks, keeping the tables LZMS needs between them.
#[derive(Default)]
pub(super) struct ChunkDecoder {
    lzms: Option<Box<lzms::Decompressor>>,
}

impl ChunkDecoder {
    /// Decode `input` into `output`, which has the chunk's decoded size.
    /// `go_on` is asked during a long decode whether to continue.
    pub(super) fn decode(
        &mut self,
        codec: Codec,
        chunk: u32,
        input: &[u8],
        output: &mut [u8],
        go_on: &mut dyn FnMut() -> bool,
    ) -> Result<(), String> {
        match codec {
            Codec::Stored => Err("it is compressed, and the image names no compression".into()),
            Codec::Xpress => xpress::decompress(input, output),
            Codec::Lzx => {
                let order = lzx::window_order(chunk)
                    .ok_or_else(|| format!("LZX has no window for chunks of {chunk} bytes"))?;
                lzx::decompress(input, output, order)
            }
            Codec::Lzms => self
                .lzms
                .get_or_insert_with(|| Box::new(lzms::Decompressor::new()))
                .decompress(input, output, go_on)
                .map_err(|error| error.to_string()),
        }
    }
}
