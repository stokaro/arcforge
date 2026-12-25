//! The compressed section of a CHM file, ported from chm-rs 0.3.0
//! (Apache-2.0); see `docs/reference/chm-rs-reuse.md`. It is one LZX stream
//! of frames of 32 KiB. The decoder starts anew every few frames, and a
//! table says where each frame is, so a file is read from the last such
//! point before it and not from the start.

use std::panic::{AssertUnwindSafe, catch_unwind};

use super::format::{Record, Section, read_at, u32_at, u64_at};
use super::invalid;
use crate::archive::ArchiveError;
use crate::archive::cab::decode::lzx_window;
use crate::archive::members::Decoded;
use crate::archive::provider::BudgetReader;

pub(super) const FRAME: usize = 0x8000;
/// The most a frame takes when it is packed.
const MAX_PACKED: u64 = 0x1_0000;
const CONTROL: usize = 24;
const TABLE_HEADER: usize = 0x28;

/// The streams that describe the section, and the section itself.
const CONTROL_DATA: &[u8] = b"::DataSpace/Storage/MSCompressed/ControlData";
const RESET_TABLE: &[u8] = b"::DataSpace/Storage/MSCompressed/Transform/{7FC28940-9D31-11D0-9B27-00A0C91E9C7C}/InstanceData/ResetTable";
const CONTENT: &[u8] = b"::DataSpace/Storage/MSCompressed/Content";

#[derive(Debug)]
pub(super) struct Compression {
    window: u8,
    /// The decoder starts anew at every frame whose number this divides.
    reset_every: u64,
    /// The size of the section when it is decoded.
    pub span: u64,
    content_at: u64,
    content_len: u64,
    table_at: u64,
    table_stride: u64,
    table_count: u64,
}

/// A decoder and the frame it decoded last.
#[derive(Default)]
pub(super) struct Frames {
    last: Option<(u64, Box<lzxd::Lzxd>)>,
    /// A frame that did not decode, and why. The frames after it, up to the
    /// next start of the decoder, need it.
    damage: Option<(u64, ArchiveError)>,
    bytes: Vec<u8>,
    packed: Vec<u8>,
}

impl Compression {
    /// `None` when no file is compressed.
    pub(super) fn read(
        reader: &mut BudgetReader,
        data_at: u64,
        records: &[Record],
    ) -> Result<Option<Self>, ArchiveError> {
        if !records
            .iter()
            .any(|record| record.section == Section::Lzx && record.size > 0)
        {
            return Ok(None);
        }
        let find = |name: &[u8], least: usize| {
            records
                .iter()
                .find(|record| record.name == name)
                .filter(|record| record.section == Section::Stored && record.size >= least as u64)
                .ok_or_else(|| invalid("the description of its compressed files is missing"))
        };
        let place = |record: &Record| {
            data_at
                .checked_add(record.offset)
                .ok_or_else(|| invalid("a file is outside the archive"))
        };
        let damaged = || invalid("the description of its compressed files is damaged");
        let unsupported = |what: &str| {
            ArchiveError::Unsupported(format!("the compressed files of the CHM file use {what}"))
        };

        let mut control = [0; CONTROL];
        let at = place(find(CONTROL_DATA, CONTROL)?)?;
        read_at(reader, at, &mut control, "the description of its files")?;
        let word = |bytes: &[u8], at| u32_at(bytes, at).unwrap_or_default();
        if &control[4..8] != b"LZXC" {
            return Err(damaged());
        }
        // Version 2 counts in frames.
        let unit = match word(&control, 8) {
            1 => 1,
            2 => FRAME as u64,
            _ => return Err(unsupported("another version of LZX")),
        };
        let reset_every = u64::from(word(&control, 12)) * unit;
        let window = u64::from(word(&control, 16)) * unit;
        let window = window
            .is_power_of_two()
            .then(|| window.trailing_zeros() as u8)
            .filter(|&bits| lzx_window(bits).is_some())
            .ok_or_else(|| unsupported("an LZX window of another size"))?;
        if reset_every == 0 || !reset_every.is_multiple_of(FRAME as u64) {
            return Err(damaged());
        }

        let table = find(RESET_TABLE, TABLE_HEADER)?;
        let content = find(CONTENT, 0)?;
        let mut header = [0; TABLE_HEADER];
        read_at(
            reader,
            place(table)?,
            &mut header,
            "the table of its compressed files",
        )?;
        let long = |at| u64_at(&header, at).unwrap_or_default();
        if !matches!(word(&header, 0), 2 | 3) || long(32) != FRAME as u64 {
            return Err(unsupported("another layout"));
        }
        let table_count = u64::from(word(&header, 4));
        let table_stride = u64::from(word(&header, 8));
        let first = u64::from(word(&header, 12));
        let span = long(16);
        let content_len = long(24);
        if !matches!(table_stride, 4 | 8)
            || first < TABLE_HEADER as u64
            || first + table_stride * table_count > table.size
            || table_count < span.div_ceil(FRAME as u64)
            || content_len > content.size
        {
            return Err(damaged());
        }
        Ok(Some(Self {
            window,
            reset_every: reset_every / FRAME as u64,
            span,
            content_at: place(content)?,
            content_len,
            table_at: place(table)?.checked_add(first).ok_or_else(damaged)?,
            table_stride,
            table_count,
        }))
    }

    /// The memory of a decoder: its window, a packed and a decoded frame.
    pub(super) fn memory(&self) -> u64 {
        (1 << self.window) + MAX_PACKED + FRAME as u64
    }

    pub(super) fn window(&self) -> u64 {
        1 << self.window
    }

    /// What a new decoder decodes in front of `offset`.
    pub(super) fn before(&self, offset: u64) -> u64 {
        offset % (self.reset_every.saturating_mul(FRAME as u64))
    }

    /// Give `output` the `size` bytes at `offset` of the decoded section.
    pub(super) fn copy(
        &self,
        frames: &mut Frames,
        reader: &mut BudgetReader,
        mut offset: u64,
        size: u64,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let end = offset
            .checked_add(size)
            .filter(|&end| end <= self.span)
            .ok_or_else(|| invalid("a file goes on past the end of the compressed data"))?;
        let mut first = true;
        while offset < end {
            reader.check()?;
            self.frame(frames, reader, offset / FRAME as u64, output)?;
            let start = (offset % FRAME as u64) as usize;
            if std::mem::take(&mut first) && start > 0 {
                output.pass(start as u64)?;
            }
            let left = usize::try_from(end - offset).unwrap_or(usize::MAX);
            let bytes = frames.bytes.get(start..).unwrap_or_default();
            let bytes = &bytes[..bytes.len().min(left)];
            if bytes.is_empty() {
                return Err(invalid("the compressed data ends early"));
            }
            output.take(bytes)?;
            offset += bytes.len() as u64;
        }
        Ok(())
    }

    /// Decode frame `number` into `frames.bytes`.
    fn frame(
        &self,
        frames: &mut Frames,
        reader: &mut BudgetReader,
        number: u64,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        if matches!(&frames.last, Some((last, _)) if *last == number) {
            return Ok(());
        }
        if let Some((damaged, error)) = &frames.damage
            && *damaged <= number
            && damaged / self.reset_every == number / self.reset_every
        {
            return Err(error.clone());
        }
        let size = usize::try_from(self.span - number * FRAME as u64)
            .unwrap_or(FRAME)
            .min(FRAME);
        let result = self.decode(frames, reader, number, FRAME, output);
        let result = match result {
            // Most programs fill the last frame up. Some write it shorter,
            // which only a decoder that expects that length accepts.
            Err(ArchiveError::InvalidArchive(_)) if size < FRAME => {
                self.decode(frames, reader, number, size, output)
            }
            result => result,
        };
        if let Err(error @ ArchiveError::InvalidArchive(_)) = &result {
            frames.damage = Some((number, error.clone()));
        }
        result
    }

    /// Decode on to frame `number`, the last of them to `size` bytes, from
    /// the frame decoded last or from the last start of the decoder. A
    /// decoder that fails is dropped.
    fn decode(
        &self,
        frames: &mut Frames,
        reader: &mut BudgetReader,
        number: u64,
        size: usize,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let reset = number - number % self.reset_every;
        let (mut next, mut decoder) = match frames.last.take() {
            Some((last, decoder)) if (reset..number).contains(&last) => (last + 1, decoder),
            _ => {
                let window = lzx_window(self.window)
                    .ok_or_else(|| invalid("the LZX window has no valid size"))?;
                (reset, Box::new(lzxd::Lzxd::new(window)))
            }
        };
        loop {
            let start = self.frame_at(reader, next)?;
            let end = if next + 1 < self.table_count {
                self.frame_at(reader, next + 1)?
            } else {
                self.content_len
            };
            if start >= end || end > self.content_len || end - start > MAX_PACKED {
                return Err(invalid("the table of its compressed files is damaged"));
            }
            frames.packed.resize((end - start) as usize, 0);
            let at = self
                .content_at
                .checked_add(start)
                .ok_or_else(|| invalid("a file is outside the archive"))?;
            read_at(reader, at, &mut frames.packed, "a compressed file")?;
            let wanted = if next == number { size } else { FRAME };
            // lzxd can panic on damaged data. The decoder is then dropped.
            let decoded = catch_unwind(AssertUnwindSafe(|| {
                decoder
                    .decompress_next(&frames.packed, wanted)
                    .map(|bytes| {
                        frames.bytes.clear();
                        frames.bytes.extend_from_slice(bytes);
                    })
            }));
            if !matches!(decoded, Ok(Ok(()))) || frames.bytes.len() != wanted {
                return Err(invalid("a compressed file holds damaged LZX data"));
            }
            if next == number {
                frames.last = Some((number, decoder));
                return Ok(());
            }
            output.pass(FRAME as u64)?;
            next += 1;
        }
    }

    /// Where frame `number` starts in the packed section.
    fn frame_at(&self, reader: &mut BudgetReader, number: u64) -> Result<u64, ArchiveError> {
        let mut bytes = [0; 8];
        let at = number
            .checked_mul(self.table_stride)
            .and_then(|offset| self.table_at.checked_add(offset))
            .ok_or_else(|| invalid("the table of its compressed files is damaged"))?;
        read_at(
            reader,
            at,
            &mut bytes[..self.table_stride as usize],
            "the table of its compressed files",
        )?;
        Ok(u64::from_le_bytes(bytes))
    }
}
