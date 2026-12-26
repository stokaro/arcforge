//! Independently compressed file blocks, including the tail of a file in
//! a shared fragment. No block can make the decoder read its neighbor.
use super::super::index::{Span, bad};
use super::ahead::{Blocks, Decoded, SHARED};
use super::decoder::Decoder;
use crate::archive::{
    ArchiveError, CancellationToken, DecoderMemory, StreamTotals, backends,
    derived::Output,
    source::ReadSource,
    stream::{DecodeBudget, StreamFormat, decode},
};
use std::time::Instant;

pub(super) const WORKSPACE: u64 = 1 << 20;
/// What a bzip2 decoder of 900 kB blocks holds, as for DMG images.
const BZIP2_WORKSPACE: u64 = 6 << 20;
const MAX: u64 = 1 << 20;
/// How much of a block goes to the output at a time.
const SEND: usize = 128 * 1024;

/// How a block is compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::archive::views) enum Codec {
    /// A zlib stream (SquashFS, CramFS, VMDK).
    Zlib,
    /// A Deflate stream without a header (QCOW).
    Deflate,
    /// An XZ stream (SquashFS).
    Xz,
    /// The header of an `.lzma` file and its data (SquashFS).
    Lzma,
    /// An LZO1X stream (SquashFS).
    Lzo,
    /// An LZ4 block without a frame (SquashFS).
    Lz4,
    /// A Zstandard frame (SquashFS, QCOW2).
    Zstd,
    /// A chunk of Apple file compression (decmpfs) with zlib: a first byte
    /// whose low four bits are all set marks the rest as stored.
    AppleZlib,
    /// A decmpfs chunk with LZVN: a first byte of 6 marks the rest as stored.
    AppleLzvn,
    /// A decmpfs chunk that is an LZFSE stream.
    AppleLzfse,
    /// An ISZ bzip2 chunk, a bzip2 stream whose "BZh" signature was
    /// overwritten.
    IszBzip2,
}

impl Codec {
    pub fn name(self) -> &'static str {
        match self {
            Self::Zlib | Self::Deflate | Self::AppleZlib => "deflate",
            Self::Xz => "lzma2",
            Self::Lzma => "lzma",
            Self::Lzo => "lzo",
            Self::Lz4 => "lz4",
            Self::Zstd => "zstd",
            // The LZFSE backend decodes both, as for Apple Archive.
            Self::AppleLzvn | Self::AppleLzfse => "lzfse",
            Self::IszBzip2 => "bzip2",
        }
    }

    /// What decoding a block of `decoded` bytes takes besides its input and
    /// output.
    pub(super) fn workspace(self, decoded: u64) -> u64 {
        match self {
            Self::IszBzip2 => BZIP2_WORKSPACE,
            // The window grows with the data to at most twice its size.
            Self::Xz | Self::Lzma => WORKSPACE + 2 * decoded,
            _ => WORKSPACE,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::archive::views) struct Block {
    pub source: Span,
    pub codec: Codec,
    /// The size of the data, or of the part that files use.
    decoded: u32,
    /// The most that the data can have. More than `decoded` where nothing
    /// records the size.
    most: u32,
    start: u32,
    size: u32,
}

impl Block {
    pub fn new(source: Span, decoded: u64, start: u64, size: u64) -> Result<Self, ArchiveError> {
        Self::coded(Codec::Zlib, source, decoded, start, size)
    }
    pub fn coded(
        codec: Codec,
        source: Span,
        decoded: u64,
        start: u64,
        size: u64,
    ) -> Result<Self, ArchiveError> {
        if decoded > MAX
            || source.len == 0
            || source.len > MAX
            || start > decoded
            || size == 0
            || size > decoded - start
        {
            return Err(bad("invalid compressed file block"));
        }
        Ok(Self {
            source,
            codec,
            decoded: decoded as u32,
            most: decoded as u32,
            start: start as u32,
            size: size as u32,
        })
    }
    /// The same block, whose data can go on to `most` bytes.
    pub fn up_to(self, most: u64) -> Result<Self, ArchiveError> {
        if most > MAX || most < u64::from(self.decoded) {
            return Err(bad("invalid compressed file block"));
        }
        Ok(Self {
            most: most as u32,
            ..self
        })
    }
    /// The same block of an ISZ bzip2 chunk.
    pub fn isz_bzip2(self) -> Result<Self, ArchiveError> {
        if self.source.len < 4 {
            return Err(bad("short bzip2 chunk"));
        }
        Ok(Self {
            codec: Codec::IszBzip2,
            ..self
        })
    }
    pub fn len(&self) -> u64 {
        self.size.into()
    }
    pub fn extra(&self) -> u64 {
        u64::from(self.decoded - self.size)
    }
    /// What it takes while it is decoded ahead of its turn.
    pub(super) fn held(&self) -> u64 {
        self.source.len + u64::from(self.most)
    }
    /// Whether other files have a part of the block.
    fn shared(&self) -> bool {
        self.size < self.decoded || self.decoded < self.most
    }
    pub fn memory(&self) -> u64 {
        let kept = if self.shared() { SHARED } else { 0 };
        let most = u64::from(self.most);
        self.source.len + most + self.codec.workspace(most) + kept
    }

    pub(super) fn decode(
        &self,
        decoder: &mut Decoder,
        bytes: &mut [u8],
        decoded: &mut Vec<u8>,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<(), ArchiveError> {
        let length = self.decoded as usize;
        decoded.clear();
        let stored = match (self.codec, bytes.first()) {
            (Codec::AppleZlib, Some(b)) => b & 0x0f == 0x0f,
            (Codec::AppleLzvn, Some(&b)) => b == 6,
            _ => false,
        };
        if stored {
            if bytes.len() - 1 != length {
                return Err(bad("wrong stored chunk length"));
            }
            decoded.extend_from_slice(&bytes[1..]);
            return Ok(());
        }
        match self.codec {
            Codec::IszBzip2 => {
                // UltraISO overwrites the signature; libmirage restores it.
                bytes[..3].copy_from_slice(b"BZh");
                bzip2(bytes, decoded, length as u64, cancel, deadline)?;
            }
            Codec::AppleLzvn | Codec::AppleLzfse => {
                if let Some(reason) = backends::codec_failure_here("lzfse") {
                    return Err(ArchiveError::ProviderUnavailable {
                        provider: super::PROVIDER.into(),
                        reason,
                    });
                }
                decoded.resize(length, 0);
                if self.codec == Codec::AppleLzfse {
                    crate::archive::package::lzfse_block(bytes, decoded)?;
                } else if ferrosys_lzfse::decompress_lzvn(bytes, decoded).ok() != Some(length) {
                    return Err(bad("invalid LZVN chunk"));
                }
            }
            codec => {
                let used = decoder.decode(codec, bytes, decoded, self.most as usize)?;
                if used != bytes.len() {
                    return Err(bad("invalid compressed block boundary"));
                }
            }
        }
        if decoded.len() < length || decoded.len() > self.most as usize {
            return Err(bad("wrong file block length"));
        }
        Ok(())
    }

    /// The compressed bytes of the block.
    pub(super) fn read(
        &self,
        source: &dyn ReadSource,
        bytes: &mut Vec<u8>,
        cancel: &CancellationToken,
    ) -> Result<(), ArchiveError> {
        bytes.resize(self.source.len as usize, 0);
        let mut at = self.source.at;
        let mut rest = &mut bytes[..];
        while !rest.is_empty() {
            cancel.check()?;
            let n = source.read_at(at, rest)?;
            if n == 0 || n > rest.len() {
                return Err(bad("short compressed block"));
            }
            at += n as u64;
            rest = &mut rest[n..];
        }
        Ok(())
    }

    pub fn copy(
        &self,
        source: &dyn ReadSource,
        blocks: &mut Blocks,
        totals: &mut StreamTotals,
        out: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        if let Some(kept) = blocks.kept(self.source) {
            return self.send(kept, totals, out);
        }
        out.check()?;
        let decoded = blocks.take(self, source, out);
        totals.bytes_read += source.stored_bytes(self.source.at, self.source.len);
        let Decoded { data, result } = decoded;
        let before = *out.written;
        let result = result.and_then(|()| {
            // The other files of the block count here, and no more when
            // the block is still there for them.
            let others = data.len() as u64 - u64::from(self.size);
            totals.bytes_discarded += others;
            let result = self.send(&data, totals, out);
            totals.bytes_discarded -= others;
            result
        });
        // A canceled writer, a corrupt trailer or a shared fragment can all
        // leave decoded bytes that the sink never accepted.
        totals.bytes_discarded += data.len() as u64 - (*out.written - before);
        blocks.give_back(self.source, data, self.shared() && result.is_ok());
        result
    }

    fn send(
        &self,
        decoded: &[u8],
        totals: &StreamTotals,
        out: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        let start = self.start as usize;
        let part = decoded
            .get(start..start + self.size as usize)
            .ok_or_else(|| bad("wrong file block length"))?;
        for chunk in part.chunks(SEND) {
            out.send(chunk, totals.bytes_discarded)?;
        }
        Ok(())
    }
}

fn bzip2(
    bytes: &[u8],
    output: &mut Vec<u8>,
    size: u64,
    cancel: &CancellationToken,
    deadline: Option<Instant>,
) -> Result<(), ArchiveError> {
    backends::require_stream(StreamFormat::Bzip2)?;
    let limits = DecodeBudget {
        max_input: bytes.len() as u64,
        input_limit: "file block input",
        // Format bounds report a corrupt image.
        max_output: u64::MAX,
        output_limit: "file block output",
        time_limit: "file block decode time",
        cancel,
        deadline,
        memory: DecoderMemory::Allowed(BZIP2_WORKSPACE),
        recorded_size: Some(size),
    };
    let decoded = decode(
        StreamFormat::Bzip2,
        &mut &bytes[..],
        output,
        &limits,
        &mut |_| {},
    )?;
    if decoded.input_bytes != bytes.len() as u64 || decoded.members != 1 {
        return Err(bad("invalid compressed block boundary"));
    }
    Ok(())
}
