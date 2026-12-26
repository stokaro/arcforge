//! The data of compressed files. NTFS itself compresses runs of clusters
//! with LZNT1. Windows 10 and later also compress whole files with the codecs
//! of WIM and keep the result in a stream of its own (`compact /exe`).
use super::reparse::System;
use super::runs::Runs;
use super::{ArchiveError, bad, le16, le32, le64};
use crate::archive::derived::Output;
use crate::archive::source::ReadSource;
use crate::archive::{StreamTotals, wim};

#[derive(Debug)]
enum Store {
    Runs(Runs),
    /// A stream that is short enough for the record of the file.
    Inline(Vec<u8>),
}

#[derive(Clone, Copy, Debug)]
enum Codec {
    Lznt1,
    System(System),
}

/// The data of one compressed file, decoded as it is read.
#[derive(Debug)]
pub(in crate::archive::views) struct Packed {
    store: Store,
    codec: Codec,
    size: u64,
}

impl Packed {
    /// A file that NTFS compresses.
    pub(super) fn lznt1(runs: Runs) -> Result<Self, ArchiveError> {
        if !(4096..=1 << 20).contains(&runs.unit) {
            return Err(bad("the compression unit has a wrong size"));
        }
        Ok(Self {
            size: runs.size,
            store: Store::Runs(runs),
            codec: Codec::Lznt1,
        })
    }

    /// A file of `size` bytes that Windows compressed into `stream`.
    pub(super) fn system(system: System, stream: super::Stream, size: u64) -> Self {
        Self {
            store: match stream {
                super::Stream::Inline(bytes) => Store::Inline(bytes),
                super::Stream::Mapped(runs) => Store::Runs(runs),
            },
            codec: Codec::System(system),
            size,
        }
    }

    pub fn codec(&self) -> &'static str {
        match self.codec {
            Codec::Lznt1 => "lznt1",
            Codec::System(System::Lzx) => "lzx",
            Codec::System(_) => "xpress",
        }
    }

    pub fn len(&self) -> u64 {
        self.size
    }

    /// The bytes that the volume stores for it.
    pub fn stored(&self) -> u64 {
        match &self.store {
            Store::Runs(runs) => runs.stored(),
            Store::Inline(bytes) => bytes.len() as u64,
        }
    }

    /// How much is decoded at a time.
    fn unit(&self) -> u64 {
        match (&self.codec, &self.store) {
            (Codec::Lznt1, Store::Runs(runs)) => runs.unit,
            (Codec::Lznt1, _) | (Codec::System(System::Lzx), _) => 32768,
            (Codec::System(System::Xpress4k), _) => 4096,
            (Codec::System(System::Xpress8k), _) => 8192,
            (Codec::System(System::Xpress16k), _) => 16384,
        }
    }

    pub fn memory(&self) -> u64 {
        // Two units and the tables of a decoder.
        2 * self.unit() + (64 << 10)
    }

    pub fn copy(
        &self,
        source: &dyn ReadSource,
        totals: &mut StreamTotals,
        out: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        match self.codec {
            Codec::Lznt1 => self.copy_units(source, totals, out),
            Codec::System(system) => self.copy_chunks(system, source, totals, out),
        }
    }

    /// Every unit is stored as it is, as a hole, or as fewer clusters with
    /// LZNT1 data and a hole after them.
    fn copy_units(
        &self,
        source: &dyn ReadSource,
        totals: &mut StreamTotals,
        out: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        let Store::Runs(runs) = &self.store else {
            return Err(bad("compressed clusters are missing"));
        };
        let unit = runs.unit as usize;
        let mut input = vec![0; unit];
        let mut output = vec![0; unit];
        let mut at = 0;
        while at < self.size {
            out.check()?;
            let len = (self.size - at).min(runs.unit) as usize;
            let written = runs.valid.saturating_sub(at).min(len as u64) as usize;
            let stored = if written == 0 {
                0
            } else {
                runs.copy(source, at, &mut input, &mut totals.bytes_read)? as usize
            };
            let data = if stored == unit {
                &mut input
            } else {
                output.fill(0);
                if stored > 0 {
                    // The data comes first, then the hole.
                    let whole = runs
                        .parts(at, stored as u64)
                        .all(|(_, area)| area.is_some());
                    if !whole {
                        return Err(bad("a compressed unit has a hole in its data"));
                    }
                    lznt1(&input[..stored], &mut output)
                        .ok_or_else(|| bad("LZNT1 data is damaged"))?;
                }
                &mut output
            };
            data[written..len].fill(0);
            out.send(&data[..len], totals.bytes_discarded)?;
            at += len as u64;
        }
        Ok(())
    }

    fn read(
        &self,
        source: &dyn ReadSource,
        at: u64,
        buf: &mut [u8],
        charged: &mut u64,
    ) -> Result<(), ArchiveError> {
        let short = || bad("the compressed data of the file is too short");
        match &self.store {
            Store::Inline(bytes) => {
                let start = usize::try_from(at).map_err(|_| short())?;
                let part = bytes.get(start..).and_then(|b| b.get(..buf.len()));
                buf.copy_from_slice(part.ok_or_else(short)?);
            }
            Store::Runs(runs) => {
                if at
                    .checked_add(buf.len() as u64)
                    .is_none_or(|end| end > runs.valid)
                {
                    return Err(short());
                }
                if runs.copy(source, at, buf, charged)? != buf.len() as u64 {
                    return Err(bad("the compressed data of the file has a hole"));
                }
            }
        }
        Ok(())
    }

    /// A table with the end of every chunk but the last, then the chunks. One
    /// that did not get smaller is stored as it is.
    fn copy_chunks(
        &self,
        system: System,
        source: &dyn ReadSource,
        totals: &mut StreamTotals,
        out: &mut Output<'_>,
    ) -> Result<(), ArchiveError> {
        let whole = match &self.store {
            Store::Inline(bytes) => bytes.len() as u64,
            Store::Runs(runs) => runs.size,
        };
        let unit = self.unit();
        let count = self.size.div_ceil(unit);
        let width = if self.size > u64::from(u32::MAX) {
            8
        } else {
            4
        };
        let base = count.saturating_sub(1) * width;
        let mut table = Vec::new();
        let mut input = vec![0; unit as usize];
        let mut output = vec![0; unit as usize];
        let mut start = 0;
        for n in 0..count {
            out.check()?;
            let end = if n + 1 == count {
                whole.checked_sub(base)
            } else {
                // The table is read in parts.
                let within = (n * width % 4096) as usize;
                if within == 0 {
                    table.resize((base - n * width).min(4096) as usize, 0);
                    self.read(source, n * width, &mut table, &mut totals.bytes_read)?;
                }
                Some(if width == 8 {
                    le64(&table, within)
                } else {
                    le32(&table, within)
                })
            };
            let len = (self.size - n * unit).min(unit) as usize;
            let stored = end
                .and_then(|end| end.checked_sub(start))
                .filter(|stored| (1..=len as u64).contains(stored))
                .ok_or_else(|| bad("the table of compressed chunks is damaged"))?
                as usize;
            let bytes = &mut input[..stored];
            self.read(source, base + start, bytes, &mut totals.bytes_read)?;
            start += stored as u64;
            let data = if stored == len {
                &input[..len]
            } else {
                wim::decode_system_chunk(system == System::Lzx, bytes, &mut output[..len])
                    .map_err(|reason| bad(&reason))?;
                &output[..len]
            };
            out.send(data, totals.bytes_discarded)?;
        }
        Ok(())
    }
}

/// Decode LZNT1 as [MS-XCA] section 2.5 describes it. Every chunk stands for
/// 4 KiB; `output` is zero where the data ends early. `None` for data that
/// is no LZNT1.
fn lznt1(mut input: &[u8], output: &mut [u8]) -> Option<()> {
    const CHUNK: usize = 4096;
    for out in output.chunks_mut(CHUNK) {
        if input.len() < 2 {
            return Some(());
        }
        let header = le16(input, 0) as usize;
        if header == 0 {
            return Some(());
        }
        if header >> 12 & 7 != 3 {
            return None;
        }
        let (chunk, rest) = input[2..].split_at_checked((header & 0xfff) + 1)?;
        input = rest;
        if header & 0x8000 == 0 {
            out.get_mut(..chunk.len())?.copy_from_slice(chunk);
            continue;
        }
        let (mut from, mut to) = (0, 0);
        while from < chunk.len() {
            let flags = chunk[from];
            from += 1;
            for bit in 0..8 {
                if from >= chunk.len() {
                    break;
                }
                if flags >> bit & 1 == 0 {
                    *out.get_mut(to)? = chunk[from];
                    (from, to) = (from + 1, to + 1);
                    continue;
                }
                let token = le16(chunk.get(from..from + 2)?, 0) as usize;
                from += 2;
                // The further the chunk is decoded, the more bits the
                // distance takes from the length.
                let bits = (to.checked_sub(1)? | 15).ilog2() - 3;
                let length = (token & (0xfff >> bits)) + 3;
                let distance = (token >> (12 - bits)) + 1;
                let start = to.checked_sub(distance)?;
                if to + length > out.len() {
                    return None;
                }
                for i in 0..length {
                    out[to + i] = out[start + i];
                }
                to += length;
            }
        }
    }
    Some(())
}
