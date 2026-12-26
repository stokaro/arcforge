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

    /// Every unit is a hole, or it has LZNT1 data and a hole after it, or it is
    /// stored as it is and has no hole. The last one can end early.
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
            let holes = runs.parts(at, runs.unit).any(|(_, area)| area.is_none());
            let data = if stored > 0 && !holes {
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
                    let decoded = lznt1(&input[..stored], &mut output)
                        .ok_or_else(|| bad("LZNT1 data is damaged"))?;
                    if decoded < written {
                        return Err(bad("LZNT1 data ends before the file does"));
                    }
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
        let mut head = [0; 8];
        if self.size > u64::from(u32::MAX) {
            self.read(source, 0, &mut head, &mut totals.bytes_read)?;
        }
        let width = entry_width(self.size, head);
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

/// The size of an entry in the table of a file of `size` bytes, which starts
/// with `head`. Over 4 GiB the entries can have 8 bytes, as in a WIM file. No
/// chunk is empty, so the second half of the first one tells.
fn entry_width(size: u64, head: [u8; 8]) -> u64 {
    let wide = le32(&head, 0) != 0 && le32(&head, 4) == 0;
    if size > u64::from(u32::MAX) && wide {
        8
    } else {
        4
    }
}

/// Decode LZNT1 as Microsoft describes it in [MS-XCA], and return how far
/// `output` is filled. Every chunk but the last stands for 4 KiB. `None` for
/// data that is no LZNT1.
fn lznt1(mut input: &[u8], output: &mut [u8]) -> Option<usize> {
    const CHUNK: usize = 4096;
    let mut filled = 0;
    for (n, out) in output.chunks_mut(CHUNK).enumerate() {
        if input.len() < 2 {
            return Some(filled);
        }
        let header = le16(input, 0) as usize;
        if header == 0 {
            return Some(filled);
        }
        if header >> 12 & 7 != 3 {
            return None;
        }
        let (chunk, rest) = input[2..].split_at_checked((header & 0xfff) + 1)?;
        input = rest;
        if header & 0x8000 == 0 {
            out.get_mut(..chunk.len())?.copy_from_slice(chunk);
            filled = n * CHUNK + chunk.len();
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
        filled = n * CHUNK + to;
    }
    Some(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_file_can_have_a_table_of_either_width() {
        let narrow = [1, 2, 0, 0, 9, 3, 0, 0];
        let wide = [1, 2, 0, 0, 0, 0, 0, 0];
        assert_eq!(entry_width(5 << 30, wide), 8);
        assert_eq!(entry_width(5 << 30, narrow), 4);
        assert_eq!(entry_width(1 << 32, wide), 8);
        assert_eq!(entry_width((1 << 32) - 1, wide), 4);
    }

    #[test]
    fn lznt1_decodes_the_example_of_its_specification() {
        // The example named LZNT1 in [MS-XCA].
        let packed = [
            0x38, 0xb0, 0x88, 0x46, 0x23, 0x20, 0x00, 0x20, 0x47, 0x20, 0x41, 0x00, 0x10, 0xa2,
            0x47, 0x01, 0xa0, 0x45, 0x20, 0x44, 0x00, 0x08, 0x45, 0x01, 0x50, 0x79, 0x00, 0xc0,
            0x45, 0x20, 0x05, 0x24, 0x13, 0x88, 0x05, 0xb4, 0x02, 0x4a, 0x44, 0xef, 0x03, 0x58,
            0x02, 0x8c, 0x09, 0x16, 0x01, 0x48, 0x45, 0x00, 0xbe, 0x00, 0x9e, 0x00, 0x04, 0x01,
            0x18, 0x90, 0x00,
        ];
        let text = b"F# F# G A A G F# E D D E F# F# E E F# F# G A A G F# E D D E F# E D D E E F# D E F# G F# D E F# G F# E D E A F# F# G A A G F# E D D E F# E D D\0";
        let mut output = vec![0; 4096];
        assert_eq!(lznt1(&packed, &mut output), Some(text.len()));
        assert_eq!(&output[..text.len()], text);
        assert!(output[text.len()..].iter().all(|&byte| byte == 0));
        // A distance before the start, and a chunk that is cut.
        assert!(lznt1(&[0x02, 0xb0, 0x01, 0x00, 0x00], &mut output).is_none());
        assert!(lznt1(&packed[..20], &mut output).is_none());
    }
}
