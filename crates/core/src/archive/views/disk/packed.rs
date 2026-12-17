//! Independently compressed file blocks, including the tail of a file in
//! a shared fragment. No block can make the decoder read its neighbor.
use super::super::index::{Span, bad};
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

/// How a block is compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::archive::views) enum Codec {
    /// A zlib stream (SquashFS, CramFS).
    Zlib,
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
            Self::Zlib | Self::AppleZlib => "deflate",
            // The LZFSE backend decodes both, as for Apple Archive.
            Self::AppleLzvn | Self::AppleLzfse => "lzfse",
            Self::IszBzip2 => "bzip2",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::archive::views) struct Block {
    pub source: Span,
    pub codec: Codec,
    decoded: u32,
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
            start: start as u32,
            size: size as u32,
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
    pub fn memory(&self) -> u64 {
        let workspace = if self.codec == Codec::IszBzip2 {
            BZIP2_WORKSPACE
        } else {
            WORKSPACE
        };
        self.source.len + u64::from(self.decoded) + workspace
    }

    fn decode(
        &self,
        bytes: &mut [u8],
        decoded: &mut Vec<u8>,
        out: &Output<'_>,
    ) -> Result<(), ArchiveError> {
        let length = self.decoded as usize;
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
            Codec::Zlib | Codec::AppleZlib => inflate(
                bytes,
                decoded,
                length as u64,
                u64::MAX,
                out.cancel,
                out.deadline,
            ),
            Codec::IszBzip2 => {
                // UltraISO overwrites the signature; libmirage restores it.
                bytes[..3].copy_from_slice(b"BZh");
                unpack(
                    StreamFormat::Bzip2,
                    BZIP2_WORKSPACE,
                    bytes,
                    decoded,
                    length as u64,
                    u64::MAX,
                    out.cancel,
                    out.deadline,
                )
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
                Ok(())
            }
        }
    }

    pub fn copy(
        &self,
        source: &dyn ReadSource,
        totals: &mut StreamTotals,
        out: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        let mut bytes = vec![0; self.source.len as usize];
        let mut at = self.source.at;
        for mut buf in bytes.chunks_mut(32768) {
            while !buf.is_empty() {
                out.check()?;
                let n = source.read_at(at, buf)?;
                if n == 0 || n > buf.len() {
                    return Err(bad("short compressed block"));
                }
                totals.bytes_read += source.stored_bytes(at, n as u64);
                at += n as u64;
                buf = &mut buf[n..];
            }
        }
        let mut decoded = Vec::with_capacity(self.decoded as usize);
        let before = *out.written;
        let result = self.decode(&mut bytes, &mut decoded, out).and_then(|()| {
            if decoded.len() != self.decoded as usize {
                return Err(bad("wrong file block length"));
            }
            let start = self.start as usize;
            let discard = totals.bytes_discarded + self.extra();
            for chunk in decoded[start..start + self.size as usize].chunks(32768) {
                out.send(chunk, discard)?;
            }
            Ok(())
        });
        // A canceled writer, a corrupt trailer or a shared fragment can all
        // leave decoded bytes that the sink never accepted.
        totals.bytes_discarded += decoded.len() as u64 - (*out.written - before);
        result
    }
}

pub(super) fn inflate(
    bytes: &[u8],
    output: &mut Vec<u8>,
    block_limit: u64,
    allowance: u64,
    cancel: &CancellationToken,
    deadline: Option<Instant>,
) -> Result<(), ArchiveError> {
    unpack(
        StreamFormat::Zlib,
        WORKSPACE,
        bytes,
        output,
        block_limit,
        allowance,
        cancel,
        deadline,
    )
}

#[allow(clippy::too_many_arguments)]
fn unpack(
    format: StreamFormat,
    workspace: u64,
    bytes: &[u8],
    output: &mut Vec<u8>,
    block_limit: u64,
    allowance: u64,
    cancel: &CancellationToken,
    deadline: Option<Instant>,
) -> Result<(), ArchiveError> {
    backends::require_stream(format)?;
    let limits = DecodeBudget {
        max_input: bytes.len() as u64,
        input_limit: "file block input",
        // Format bounds report a corrupt image. The user's smaller
        // metadata allowance is the only output limit in this decode.
        max_output: if allowance < block_limit {
            allowance
        } else {
            u64::MAX
        },
        output_limit: "file block output",
        time_limit: "file block decode time",
        cancel,
        deadline,
        memory: DecoderMemory::Allowed(workspace),
        recorded_size: Some(block_limit),
    };
    let decoded = decode(format, &mut &bytes[..], output, &limits, &mut |_| {})?;
    if decoded.input_bytes != bytes.len() as u64 || decoded.members != 1 {
        return Err(bad("invalid compressed block boundary"));
    }
    Ok(())
}
