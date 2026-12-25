//! Apple compression frames around an archive. Each chunk has an independent
//! pair of big-endian sizes. Raw chunks have equal sizes. pbzx typically
//! carries XZ, while the other tags select an Apple codec or zlib.

use super::super::super::stream::decode;
use super::{
    DecodeBudget, Decoded, Read, StreamFailure, StreamFormat, Write, copy, read_failure, stop,
};
use std::io;
use std::sync::{
    Arc,
    atomic::{AtomicU8, AtomicU64, Ordering},
};
use std::time::Instant;

type Failure = StreamFailure;
const MIB: u64 = 1 << 20;
/// Only the block codecs need both buffers at once. Apple's default block
/// is 4 MiB. Keep an independent ceiling even for user-initiated work.
const MAX_BLOCK: u64 = 64 * MIB;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive::package) enum Frame {
    Xz,
    Lzfse,
    Lz4,
    Zlib,
}

impl Frame {
    pub(in crate::archive::package) fn of(head: &[u8]) -> Option<Self> {
        match head.get(..4)? {
            b"pbzx" => Some(Self::Xz),
            b"pbze" => Some(Self::Lzfse),
            b"pbz4" => Some(Self::Lz4),
            b"pbzz" => Some(Self::Zlib),
            _ => None,
        }
    }

    pub(in crate::archive::package) const fn label(self) -> &'static str {
        match self {
            Self::Xz => "pbzx (XZ in chunks)",
            Self::Lzfse => "pbze (LZFSE or LZVN)",
            Self::Lz4 => "pbz4 (LZ4)",
            Self::Zlib => "pbzz (zlib)",
        }
    }

    pub(super) const fn codec(self) -> &'static str {
        match self {
            Self::Xz => "lzma2",
            Self::Lzfse => "lzfse",
            Self::Lz4 => "lz4",
            Self::Zlib => "deflate",
        }
    }

    pub(super) const fn stream(self) -> Option<StreamFormat> {
        match self {
            Self::Xz => Some(StreamFormat::Xz),
            Self::Zlib => Some(StreamFormat::Zlib),
            _ => None,
        }
    }
}

fn damaged(reason: &str) -> Failure {
    Failure::Damaged {
        detail: format!("Apple compression: {reason}"),
    }
}

fn time(budget: &DecodeBudget<'_>) -> Result<(), Failure> {
    stop(budget.cancel)?;
    if budget.deadline.is_some_and(|end| Instant::now() >= end) {
        return Err(Failure::Limit {
            limit: budget.time_limit.to_owned(),
        });
    }
    Ok(())
}

/// All chunks are visited while listing, before any preview can start.
#[derive(Debug, Default)]
pub(super) struct Observed {
    peak: AtomicU64,
    codecs: AtomicU8,
}

const XZ: u8 = 1;
const LZFSE: u8 = 2;
impl Observed {
    pub(super) fn memory(&self) -> u64 {
        self.peak.load(Ordering::Relaxed)
    }

    pub(super) fn description(&self, frame: Frame) -> (&'static str, &'static str) {
        match (frame, self.codecs.load(Ordering::Relaxed)) {
            (Frame::Xz, LZFSE) => ("pbzx (LZFSE or LZVN)", "lzfse"),
            (Frame::Xz, combined) if combined == XZ | LZFSE => {
                ("pbzx (XZ and LZFSE or LZVN)", "pbzx")
            }
            _ => (frame.label(), frame.codec()),
        }
    }
}

pub(super) struct Reader {
    frame: Frame,
    observed: Arc<Observed>,
    failed: Vec<(Frame, String)>,
}

impl Reader {
    /// Carry the caller's known-answer results to the worker. A pbzx tag
    /// alone says nothing about which of the decoders will be needed.
    pub(super) fn new(frame: Frame, observed: Arc<Observed>) -> Self {
        let failed = std::iter::once(frame)
            .chain((frame == Frame::Xz).then_some(Frame::Lzfse))
            .filter_map(|codec| {
                crate::archive::backends::codec_failure_here(codec.codec())
                    .map(|reason| (codec, reason))
            })
            .collect();
        Self {
            frame,
            observed,
            failed,
        }
    }
    pub(super) fn chunks(
        self,
        input: &mut dyn Read,
        sink: &mut dyn Write,
        budget: &DecodeBudget<'_>,
    ) -> Result<Decoded, Failure> {
        let frame = self.frame;
        let mut head = [0; 12];
        if fill(input, &mut head)? != head.len() || Frame::of(&head) != Some(frame) {
            return Err(Failure::Truncated);
        }
        let block = u64::from_be_bytes(head[4..].try_into().unwrap());
        if block == 0 || block > 1 << 32 {
            return Err(damaged("invalid block size"));
        }
        let mut total = Decoded {
            bytes: 0,
            input_bytes: 12,
            members: 0,
            checked: true,
            skipped: 0,
            trailing: None,
        };
        loop {
            time(budget)?;
            let mut sizes = [0; 16];
            match fill(input, &mut sizes)? {
                0 if total.members > 0 => return Ok(total),
                16 => {}
                _ => return Err(Failure::Truncated),
            }
            let size = u64::from_be_bytes(sizes[..8].try_into().unwrap());
            let stored = u64::from_be_bytes(sizes[8..].try_into().unwrap());
            if stored == 0 || stored > size || size > block {
                return Err(damaged("inconsistent chunk sizes"));
            }
            total.input_bytes = total
                .input_bytes
                .checked_add(16 + stored)
                .ok_or_else(|| damaged("input size overflow"))?;
            if total.input_bytes > budget.max_input {
                return Err(Failure::Limit {
                    limit: budget.input_limit.to_owned(),
                });
            }
            total.bytes = total
                .bytes
                .checked_add(size)
                .ok_or_else(|| damaged("output size overflow"))?;
            if total.bytes > budget.max_output {
                return Err(Failure::Limit {
                    limit: budget.output_limit.to_owned(),
                });
            }
            let mut chunk = Read::take(&mut *input, stored);
            if stored == size {
                total.checked = false;
                if copy(&mut chunk, sink, budget)?.bytes != stored {
                    return Err(Failure::Truncated);
                }
            } else {
                let mut first = [0; 4];
                if fill(&mut chunk, &mut first)? != 4 {
                    return Err(Failure::Truncated);
                }
                let mut joined = first.as_slice().chain(&mut chunk);
                // Identify the actual block before selecting a stream decoder.
                let codec = if frame == Frame::Xz && first.starts_with(b"bvx") {
                    Frame::Lzfse
                } else {
                    frame
                };
                if let Some((_, reason)) = self.failed.iter().find(|(which, _)| *which == codec) {
                    return Err(Failure::ProviderUnavailable {
                        provider: super::super::CONTAINER_PROVIDER,
                        reason: reason.clone(),
                    });
                }
                if frame == Frame::Xz {
                    self.observed.codecs.fetch_or(
                        if codec == Frame::Xz { XZ } else { LZFSE },
                        Ordering::Relaxed,
                    );
                }
                if let Some(format) = codec.stream() {
                    let limits = DecodeBudget {
                        max_input: stored,
                        max_output: size,
                        recorded_size: None,
                        ..*budget
                    };
                    if format == StreamFormat::Xz {
                        // One chunk may have several XZ blocks. The window can
                        // grow only to the bounded output, regardless of dictionary.
                        let memory = limits.memory_for(format, u64::from(u32::MAX));
                        self.observed.peak.fetch_max(memory, Ordering::Relaxed);
                    }
                    let out = decode(format, &mut joined, sink, &limits, &mut |_| {})?;
                    if out.bytes != size || out.input_bytes != stored {
                        return Err(damaged("wrong stream length"));
                    }
                    total.checked &= out.checked;
                } else {
                    total.checked = false;
                    self.observed
                        .peak
                        .fetch_max(workspace(stored, size)?, Ordering::Relaxed);
                    block_bytes(codec, &mut joined, sink, stored, size, budget)?;
                }
            }
            if chunk.limit() != 0 {
                return Err(Failure::Truncated);
            }
            total.members += 1;
        }
    }
}
fn workspace(stored: u64, size: u64) -> Result<u64, Failure> {
    if size > MAX_BLOCK || stored > size {
        return Err(Failure::Unsupported {
            detail: "Apple LZFSE and LZ4 blocks over 64 MiB are not supported".into(),
        });
    }
    // Allow room for the entropy tables as well as both buffers.
    Ok(stored + size + 256 * 1024)
}

fn block_bytes(
    frame: Frame,
    input: &mut dyn Read,
    sink: &mut dyn Write,
    stored: u64,
    size: u64,
    budget: &DecodeBudget<'_>,
) -> Result<(), Failure> {
    let needed = workspace(stored, size)?;
    if let Some(limit) = budget.memory.limit_for(needed) {
        return Err(Failure::Memory { needed, limit });
    }
    let mut bytes = vec![0; stored as usize];
    if fill(input, &mut bytes)? != bytes.len() {
        return Err(Failure::Truncated);
    }
    time(budget)?;
    let mut output = vec![0; size as usize];
    if frame == Frame::Lzfse {
        lzfse_block(&bytes, &mut output)?;
    } else {
        lz4(&bytes, &mut output, budget)?;
    }
    for bytes in output.chunks(64 * 1024) {
        time(budget)?;
        sink.write_all(bytes).map_err(read_failure)?;
    }
    Ok(())
}

pub(in crate::archive) fn lzfse_block(bytes: &[u8], output: &mut [u8]) -> Result<(), Failure> {
    envelope(bytes, output.len() as u64)?;
    let n = ferrosys_lzfse::decompress_lzfse(bytes, output)
        .map_err(|_| damaged("invalid LZFSE or LZVN block"))?;
    if n != output.len() {
        return Err(damaged("wrong LZFSE output size"));
    }
    Ok(())
}

fn word(bytes: &[u8], at: usize) -> Result<usize, Failure> {
    let number = bytes
        .get(at..)
        .and_then(|b| b.get(..4))
        .ok_or(Failure::Truncated)?;
    Ok(u32::from_le_bytes(number.try_into().unwrap()) as usize)
}

/// The reference decoder stops at the first end block. Check block boundaries
/// separately so a second stream or garbage inside a chunk cannot disappear.
fn envelope(mut bytes: &[u8], size: u64) -> Result<(), Failure> {
    let mut produced = 0;
    loop {
        let n = match bytes.get(..4).ok_or(Failure::Truncated)? {
            b"bvx$" if bytes.len() == 4 && produced == size => return Ok(()),
            b"bvx$" => return Err(damaged("unexpected LZFSE end block")),
            b"bvx-" => word(bytes, 4)?.checked_add(8).ok_or(Failure::Truncated)?,
            b"bvxn" => word(bytes, 8)?.checked_add(12).ok_or(Failure::Truncated)?,
            b"bvx2" => {
                let header = word(bytes, 24)?;
                if header < 32 {
                    return Err(damaged("short LZFSE header"));
                }
                let literals = (word(bytes, 10)? >> 4) & 0xfffff;
                let commands = word(bytes, 21)? & 0xfffff;
                header
                    .checked_add(literals + commands)
                    .ok_or(Failure::Truncated)?
            }
            b"bvx1" => {
                return Err(Failure::Unsupported {
                    detail: "LZFSE version 1 blocks are not supported".into(),
                });
            }
            _ => return Err(damaged("unknown LZFSE block")),
        };
        produced += word(bytes, 4)? as u64;
        if produced > size {
            return Err(damaged("LZFSE output exceeds its chunk"));
        }
        bytes = bytes.get(n..).ok_or(Failure::Truncated)?;
    }
}

fn lz4(mut bytes: &[u8], output: &mut [u8], budget: &DecodeBudget<'_>) -> Result<(), Failure> {
    let mut pos = 0;
    loop {
        time(budget)?;
        let compressed = match bytes.get(..4).ok_or(Failure::Truncated)? {
            b"bv4$" if bytes.len() == 4 && pos == output.len() => return Ok(()),
            b"bv4$" => return Err(damaged("unexpected LZ4 end block")),
            b"bv41" => true,
            b"bv4-" => false,
            _ => return Err(damaged("unknown LZ4 block")),
        };
        let size = word(bytes, 4)?;
        let (header, packed) = if compressed {
            (12, word(bytes, 8)?)
        } else {
            (8, size)
        };
        let (past, rest) = output.split_at_mut(pos);
        let target = rest
            .get_mut(..size)
            .ok_or_else(|| damaged("LZ4 block exceeds its chunk"))?;
        let source = bytes
            .get(header..)
            .and_then(|b| b.get(..packed))
            .ok_or(Failure::Truncated)?;
        if compressed {
            let dictionary = &past[past.len().saturating_sub(65536)..];
            let n = lz4_flex::block::decompress_into_with_dict(source, target, dictionary)
                .map_err(|_| damaged("bad LZ4 block"))?;
            if n != size {
                return Err(damaged("wrong LZ4 output size"));
            }
        } else {
            target.copy_from_slice(source);
        }
        bytes = &bytes[header + packed..];
        pos += size;
    }
}

/// Fill `buffer`, or return how many bytes there were before the end.
fn fill(input: &mut dyn Read, buffer: &mut [u8]) -> Result<usize, StreamFailure> {
    let mut filled = 0;
    while filled < buffer.len() {
        match input.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(read_failure(error)),
        }
    }
    Ok(filled)
}
