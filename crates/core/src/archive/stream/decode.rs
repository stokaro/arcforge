//! Bounded decoding for every stream family, with one typed result for each
//! kind of damage.
//!
//! [`Input`] is the only reader the codecs see. It counts and limits input
//! bytes, checks cancellation and the deadline on every refill, and lets a
//! decoder that reads ahead give back what it did not use, so each family
//! can find where a member ends and what follows it.

use std::io::{self, BufRead, Read, Seek, SeekFrom, Write};
use std::time::Instant;

use serde::Serialize;

use super::super::{ArchiveError, CancellationToken, DecoderMemory};
use super::{StreamFailure, StreamFormat};

#[cfg_attr(arcforge_variant = "unpacker-free", path = "decode/absent.rs")]
mod codecs;
mod inflate;
mod points;

#[cfg(all(test, not(arcforge_variant = "unpacker-free")))]
pub(in crate::archive) use codecs::{lz4_tests, lzop_tests};
use points::Place;
pub(in crate::archive) use points::{Point, Points};

pub(super) const CHUNK: usize = 64 * 1024;
/// The most of a gzip file name or comment that Info shows. The whole text
/// stays in the file, and a save copies all of it.
const SHOWN_HEADER_TEXT: usize = 1024;

/// The limits one decode runs under. Each limit's name is the text of the
/// [`StreamFailure::Limit`] it produces.
#[derive(Clone, Copy, Debug)]
pub struct DecodeBudget<'a> {
    pub max_output: u64,
    pub output_limit: &'a str,
    pub max_input: u64,
    pub input_limit: &'a str,
    /// When the work must end; `None` for work the user started and can
    /// cancel, which runs as long as it needs.
    pub deadline: Option<Instant>,
    pub time_limit: &'a str,
    pub cancel: &'a CancellationToken,
    /// What a member's dictionary or window may take.
    pub memory: DecoderMemory,
    /// The payload's size where the stream records it ([`StreamFacts`]):
    /// output stops there, so no window holds more than that.
    pub recorded_size: Option<u64>,
}

impl DecodeBudget<'_> {
    /// Whether the deadline, if there is one, has passed.
    fn expired(&self) -> bool {
        self.deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
    }

    /// The most data one member decodes here: the payload's size where
    /// `size` or the stream gives it, and what the decoder decodes before
    /// output stops at `max_output`, at most a chunk past it. A window
    /// never holds more than the data decoded so far.
    fn data_bound(&self, size: Option<u64>) -> Option<u64> {
        let data = size.or(self.recorded_size).map(|size| size.max(MIN_WINDOW));
        let output =
            (self.max_output < u64::MAX).then(|| self.max_output.saturating_add(CHUNK as u64));
        data.into_iter().chain(output).min()
    }

    /// Refuse a member that needs `needed` bytes, before anything is
    /// allocated, when the caller does not allow that much.
    fn take(&self, needed: u64) -> Result<(), StreamFailure> {
        match self.memory.limit_for(needed) {
            None => Ok(()),
            Some(limit) => Err(StreamFailure::Memory { needed, limit }),
        }
    }

    /// The window an lzip member is given for a dictionary of `declared`
    /// bytes: cut to the data it decodes ([`data_bound`]). The decoder
    /// never grows its window past it.
    ///
    /// [`data_bound`]: Self::data_bound
    fn bounded_lzip_window(&self, declared: u64) -> u64 {
        self.data_bound(None)
            .map_or(declared, |bound| declared.min(bound))
    }

    /// The memory an XZ block whose LZMA2 dictionary takes `declared`
    /// bytes ([`xz_block_memory`]) takes here: the decoder grows its window
    /// with the data, so where the data is bounded, no more than
    /// [`grown_window`] of it and its state.
    fn xz_memory(&self, declared: u64) -> u64 {
        self.data_bound(None).map_or(declared, |size| {
            declared.min(grown_window(size).saturating_add(LZMA_STATE))
        })
    }

    /// The memory an `.lzma` stream with a dictionary of `dictionary`
    /// bytes and `lc_lp` literal bits takes here: the decoder grows its
    /// window with the data to [`grown_window`] of it at most.
    fn lzma_alone_memory(&self, dictionary: u64, size: Option<u64>, lc_lp: u32) -> u64 {
        let window = self
            .data_bound(size)
            .map_or(dictionary, |bound| dictionary.min(grown_window(bound)));
        lzma_memory(window, lc_lp)
    }

    /// What decoding takes at most for a part that declares `declared`
    /// bytes, in the terms of [`declared_memory`].
    pub(in crate::archive) fn memory_for(&self, format: StreamFormat, declared: u64) -> u64 {
        match format {
            StreamFormat::Xz => {
                self.xz_memory(xz_block_memory(u32::try_from(declared).unwrap_or(u32::MAX)))
            }
            StreamFormat::Lzip => lzip_memory(self.bounded_lzip_window(declared)),
            _ => declared,
        }
    }
}

/// The smallest dictionary the LZMA decoders keep.
const MIN_WINDOW: u64 = 4096;

/// The LZMA decoder's state besides its window and literal tables: the
/// other probabilities and the range decoder, as lzma-rust2 counts them
/// for LZMA2.
const LZMA_STATE: u64 = 40 * 1024;

/// lzip fixes lc 3 and lp 0.
const LZIP_LC_LP: u32 = 3;

/// What lzma-rust2 takes for an LZMA window of `window` bytes with
/// `lc_lp` literal context and position bits: the window, which it grows
/// with the data and never past this size, and the literal probabilities,
/// 0x300 of two bytes for each literal state.
pub(in crate::archive) fn lzma_memory(window: u64, lc_lp: u32) -> u64 {
    let literals = (0x300_u64 * 2) << lc_lp.min(12);
    window.saturating_add(literals).saturating_add(LZMA_STATE)
}

/// [`lzma_memory`] for `size` bytes of data, which bound the window.
pub(in crate::archive) fn lzma_memory_for(window: u64, lc_lp: u32, size: u64) -> u64 {
    lzma_memory(window.min(grown_window(size.max(MIN_WINDOW))), lc_lp)
}

/// The dictionary that an LZMA2 property byte names.
pub(in crate::archive) fn lzma2_window(property: u8) -> Option<u32> {
    match property {
        0..40 => Some((2 | u32::from(property & 1)) << (property / 2 + 11)),
        40 => Some(u32::MAX),
        _ => None,
    }
}

/// What a raw LZMA2 stream with this dictionary takes for `size` bytes of
/// data.
pub(in crate::archive) fn lzma2_memory_for(window: u32, size: u64) -> u64 {
    xz_block_memory(window).min(grown_window(size.max(MIN_WINDOW)).saturating_add(LZMA_STATE))
}

/// lzip fixes lc + lp and the backend aligns its window to 16 bytes.
fn lzip_memory(window: u64) -> u64 {
    lzma_memory(window.max(MIN_WINDOW).next_multiple_of(16), LZIP_LC_LP)
}

/// What lzma-rust2 counts for an XZ block's LZMA2 dictionary of `dictionary`
/// bytes, as it compares it with its memory limit: the dictionary rounded
/// up to 16 bytes, at least 4 KiB, and 40 KiB of state.
fn xz_block_memory(dictionary: u32) -> u64 {
    let rounded = if dictionary >= u32::MAX - 15 {
        u32::MAX
    } else {
        (dictionary.max(4096) + 15) & !15
    };
    (40 + u64::from(rounded / 1024)) * 1024
}

/// The most an LZMA2 window grows to for `size` bytes of output: it
/// doubles from 64 KiB to a chunk past the output at most, so up to twice
/// the data.
fn grown_window(size: u64) -> u64 {
    size.saturating_add(CHUNK as u64)
        .checked_next_power_of_two()
        .unwrap_or(u64::MAX)
}

/// A complete decode.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Decoded {
    pub bytes: u64,
    pub input_bytes: u64,
    /// Members, streams or frames, skippable frames excluded.
    pub members: u64,
    /// Every decoded byte is covered by a check the format records.
    pub checked: bool,
    /// Zstandard and LZ4 skippable frames, whose data is not part of the
    /// payload.
    pub skipped: u64,
    /// Where data that is no part of the stream follows it, except padding.
    /// [`decode`] fails with [`StreamFailure::TrailingData`] for both.
    pub trailing: Option<u64>,
}

/// What a stream's headers and trailers say without decoding it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StreamFacts {
    pub format: StreamFormat,
    /// The name a gzip header stores, read as ISO 8859-1, its first 1,024
    /// bytes and an ellipsis when it is longer. Shown; never used to choose
    /// an output path.
    pub stored_name: Option<String>,
    /// A gzip header's modification time in seconds since 1970.
    pub stored_modified: Option<i64>,
    /// The gzip comment, shown as the name is.
    pub stored_comment: Option<String>,
    /// What the format checks, in words.
    pub check: Option<&'static str>,
    /// The dictionary, window or block size the first member declares.
    pub window_bytes: Option<u64>,
    /// The payload's size, where the format records it for the whole
    /// stream and decoding checks it.
    pub size: Option<u64>,
    /// Members counted from trailers, where the format allows it.
    pub members: Option<u64>,
    /// What the entry does not show.
    pub warning: Option<String>,
    /// The CRC-32 of the whole payload, where one lzip member records it.
    pub crc32: Option<u32>,
    /// The memory decoding the first member takes for its dictionary or
    /// window and its tables, where the headers say, as the decoder's
    /// library allocates it: the declared size, or less where the recorded
    /// payload size is smaller. Later members are checked before an
    /// extraction or a test starts ([`declared_memory`]).
    pub decoder_memory: Option<u64>,
    /// The largest dictionary needed by any lzip member or XZ block,
    /// when a complete header and trailer or index walk found it.
    #[serde(skip)]
    pub(in crate::archive) dictionary_window: Option<u64>,
    /// The first header's fields a writer keeps or reports changing.
    #[serde(skip)]
    pub(in crate::archive) header: StreamHeader,
}

/// What a stream's first header records besides the data: what a TAR save
/// writes again in the same format keeps, or reports changing before it
/// saves.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(in crate::archive) struct StreamHeader {
    /// The first gzip member's header.
    pub gzip: Option<GzipFields>,
    /// The zlib CMF and FLG bytes: the window and the level flag.
    pub zlib: Option<[u8; 2]>,
    /// The bzip2 block size in units of 100 kB, which is its level.
    pub bzip2_level: Option<u8>,
    /// The check ID of the first XZ stream.
    pub xz_check: Option<u8>,
    /// The filter IDs of the first XZ block, in order.
    pub xz_filters: Option<Vec<u64>>,
    /// The LZMA2 dictionary of the first XZ block, or an lzip dictionary.
    pub dictionary: Option<u32>,
    /// The blocks the XZ indexes record, in every stream.
    pub xz_blocks: Option<u64>,
    /// The first Zstandard frame's descriptor byte, and its window byte
    /// when the frame has one.
    pub zstd: Option<(u8, Option<u8>)>,
}

/// A gzip member's header (RFC 1952).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(in crate::archive) struct GzipFields {
    pub name: Option<HeaderText>,
    pub comment: Option<HeaderText>,
    pub modified: u32,
    pub extra: Option<Vec<u8>>,
    /// The operating system byte.
    pub os: u8,
    /// The extra flags byte: 2 for the best compression, 4 for the fastest.
    pub xfl: u8,
    /// The FTEXT flag: the compressor guessed the data is text.
    pub text: bool,
    /// The header carries a CRC-16 of itself.
    pub header_crc: bool,
}

/// A gzip file name or comment: text ended by a zero byte, of any length
/// (RFC 1952 sets none). Only where it is and what it holds are kept, so a
/// header of any length costs a few bytes of memory; a save copies the text
/// from the file as a stream.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(in crate::archive) struct HeaderText {
    /// Where the text starts in the file.
    pub offset: u64,
    /// Its length in bytes, without the zero byte that ends it.
    pub length: u64,
    /// Its first bytes, at most [`SHOWN_HEADER_TEXT`], for Info.
    pub shown: Vec<u8>,
    /// The CRC-32 of the whole text, which a save checks as it copies it.
    pub crc32: u32,
}

impl HeaderText {
    /// The text as Info shows it: ISO 8859-1, cut after 1,024 bytes.
    fn display(&self) -> String {
        let mut text = latin1(&self.shown);
        if self.length > self.shown.len() as u64 {
            text.push('…');
        }
        text
    }
}

/// The reader every codec reads from.
struct Input<'a> {
    inner: &'a mut dyn Read,
    buffer: Vec<u8>,
    start: usize,
    end: usize,
    /// Bytes handed to decoders: the position in the stream.
    position: u64,
    /// Bytes read from `inner`.
    read: u64,
    budget: DecodeBudget<'a>,
    /// Why the last refill failed, when a limit or the source stopped it.
    stop: Option<StreamFailure>,
    /// Zstandard and LZ4 skippable frames passed over.
    skipped: u64,
    /// Where other data follows the stream.
    after: Option<After>,
}

/// What follows a complete stream.
#[derive(Clone, Copy)]
struct After {
    start: u64,
    /// It is only what fills up a block: see [`pass_end`].
    padding: bool,
}

impl After {
    fn data(start: u64) -> Self {
        Self {
            start,
            padding: false,
        }
    }
}

impl<'a> Input<'a> {
    fn new(inner: &'a mut dyn Read, budget: DecodeBudget<'a>) -> Self {
        Self {
            inner,
            buffer: vec![0; CHUNK],
            start: 0,
            end: 0,
            position: 0,
            read: 0,
            budget,
            stop: None,
            skipped: 0,
            after: None,
        }
    }

    /// Room to [`peek`](Self::peek) at `count` bytes. A buffer that grows by
    /// itself takes up to twice as much.
    #[cfg_attr(arcforge_variant = "unpacker-free", allow(dead_code))]
    fn reserve(&mut self, count: usize) {
        let more = count
            .next_multiple_of(CHUNK)
            .saturating_sub(self.buffer.len());
        self.buffer.reserve_exact(more);
    }

    fn stopped(&mut self, failure: StreamFailure) -> io::Error {
        self.stop = Some(failure);
        io::Error::other("stream input stopped")
    }

    /// Read more after the buffered bytes. Only a zero-byte read means EOF.
    fn refill(&mut self) -> io::Result<bool> {
        if self.start > 0 {
            self.buffer.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
        }
        if self.end == self.buffer.len() {
            self.buffer.resize(self.buffer.len() + CHUNK, 0);
        }
        let room = (self.buffer.len() - self.end) as u64;
        let allowed = self.budget.max_input.saturating_sub(self.read).min(room);
        // Probe one byte at the limit to distinguish exact consumption
        // from a longer input. Never expose that byte to the decoder.
        let end = self.end + allowed.max(1) as usize;
        loop {
            if self.budget.cancel.is_cancelled() {
                return Err(self.stopped(StreamFailure::Cancelled));
            }
            if self.budget.expired() {
                return Err(self.stopped(StreamFailure::limit(self.budget.time_limit)));
            }
            match self.inner.read(&mut self.buffer[self.end..end]) {
                Ok(0) => return Ok(false),
                Ok(_) if allowed == 0 => {
                    return Err(self.stopped(StreamFailure::limit(self.budget.input_limit)));
                }
                Ok(count) => {
                    self.end += count;
                    self.read += count as u64;
                    return Ok(true);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    return Err(self.stopped(StreamFailure::Io {
                        detail: error.to_string(),
                    }));
                }
            }
        }
    }

    /// Read more, with a failure when a limit or the source stops it.
    fn more(&mut self) -> Result<bool, StreamFailure> {
        self.refill().map_err(|error| self.failure(&error))
    }

    /// At least `count` buffered bytes, or fewer at the end of the input.
    fn peek(&mut self, count: usize) -> Result<&[u8], StreamFailure> {
        while self.end - self.start < count {
            if !self.more()? {
                break;
            }
        }
        let available = (self.end - self.start).min(count);
        Ok(&self.buffer[self.start..self.start + available])
    }

    /// The buffered bytes, read first when there are none.
    fn available(&mut self) -> Result<&[u8], StreamFailure> {
        if self.start == self.end {
            self.more()?;
        }
        Ok(&self.buffer[self.start..self.end])
    }

    fn at_end(&mut self) -> Result<bool, StreamFailure> {
        Ok(self.peek(1)?.is_empty())
    }

    /// Put back bytes a decoder read ahead and did not use.
    fn unread(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if self.start >= bytes.len() {
            self.start -= bytes.len();
            self.buffer[self.start..self.start + bytes.len()].copy_from_slice(bytes);
        } else {
            let mut buffer = Vec::with_capacity(bytes.len() + self.end - self.start + CHUNK);
            buffer.extend_from_slice(bytes);
            buffer.extend_from_slice(&self.buffer[self.start..self.end]);
            self.end = buffer.len();
            buffer.resize(self.end.max(CHUNK), 0);
            self.buffer = buffer;
            self.start = 0;
        }
        self.position -= bytes.len() as u64;
    }

    fn read_exact_or_truncated(&mut self, buffer: &mut [u8]) -> Result<(), StreamFailure> {
        let available = self.peek(buffer.len())?;
        if available.len() < buffer.len() {
            return Err(StreamFailure::Truncated);
        }
        buffer.copy_from_slice(available);
        self.consume(buffer.len());
        Ok(())
    }

    /// The failure for an error from a decoder reading this input: the stop
    /// reason when a limit or the source caused it, otherwise `None`.
    fn take_stop(&mut self) -> Option<StreamFailure> {
        self.stop.take()
    }

    fn failure(&mut self, error: &io::Error) -> StreamFailure {
        self.take_stop().unwrap_or_else(|| StreamFailure::Io {
            detail: error.to_string(),
        })
    }
}

impl Read for Input<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let available = self.fill_buf()?;
        let count = available.len().min(buffer.len());
        buffer[..count].copy_from_slice(&available[..count]);
        self.consume(count);
        Ok(count)
    }
}

impl BufRead for Input<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.start == self.end {
            self.refill()?;
        }
        Ok(&self.buffer[self.start..self.end])
    }

    fn consume(&mut self, amount: usize) {
        let amount = amount.min(self.end - self.start);
        self.start += amount;
        self.position += amount as u64;
    }
}

/// Where decoded bytes go: counted, limited and reported.
struct Output<'a> {
    sink: &'a mut dyn Write,
    written: u64,
    budget: DecodeBudget<'a>,
    progress: &'a mut dyn FnMut(u64),
    /// Where to note the places a later decode can start at.
    points: Option<&'a Points>,
}

impl Output<'_> {
    /// Whether it is time for another point.
    fn due(&self) -> bool {
        self.points.is_some_and(|points| points.due(self.written))
    }

    fn keep(&self, point: Point) {
        if let Some(points) = self.points {
            points.add(point);
        }
    }

    /// A decoder can start here, at the byte `input` of the stream.
    fn point(&self, input: u64, place: impl FnOnce() -> Place) {
        if self.due() {
            self.keep(Point {
                output: self.written,
                input,
                place: place(),
            });
        }
    }

    /// Cancellation and the deadline.
    fn check(&self) -> Result<(), StreamFailure> {
        self.budget
            .cancel
            .check()
            .map_err(|_| StreamFailure::Cancelled)?;
        if self.budget.expired() {
            return Err(StreamFailure::limit(self.budget.time_limit));
        }
        Ok(())
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), StreamFailure> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.check()?;
        let written = self.written + bytes.len() as u64;
        if written > self.budget.max_output {
            return Err(StreamFailure::limit(self.budget.output_limit));
        }
        // A window grows with the output: stopping at the recorded size
        // keeps it within the memory that size was checked for.
        if self.budget.recorded_size.is_some_and(|size| written > size) {
            return Err(StreamFailure::CheckMismatch {
                check: "recorded size",
            });
        }
        self.sink.write_all(bytes).map_err(sink_failure)?;
        self.written = written;
        (self.progress)(written);
        Ok(())
    }
}

/// A write to the destination failed. A sink that stopped because the
/// destination is low on free space keeps that reason.
fn sink_failure(error: io::Error) -> StreamFailure {
    if let Some(ArchiveError::InsufficientSpace {
        available, reserve, ..
    }) = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<ArchiveError>())
    {
        return StreamFailure::InsufficientSpace {
            available: *available,
            reserve: *reserve,
        };
    }
    StreamFailure::Io {
        detail: error.to_string(),
    }
}

/// How a family names an error its decoder returned.
type Classify = fn(&io::Error) -> StreamFailure;

/// Copy one member's decoded bytes, passing each chunk to `check`.
fn copy_member(
    decoder: &mut dyn Read,
    output: &mut Output<'_>,
    check: &mut dyn FnMut(&[u8]),
) -> Result<u64, CopyError> {
    let mut chunk = vec![0; CHUNK];
    let mut total = 0_u64;
    loop {
        let count = match decoder.read(&mut chunk) {
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(CopyError::Read(error)),
        };
        if count == 0 {
            return Ok(total);
        }
        check(&chunk[..count]);
        output.write(&chunk[..count]).map_err(CopyError::Stop)?;
        total += count as u64;
    }
}

enum CopyError {
    /// The decoder failed; the input may hold the reason.
    Read(io::Error),
    Stop(StreamFailure),
}

impl CopyError {
    fn into_failure(self, input: &mut Input<'_>, classify: Classify) -> StreamFailure {
        match self {
            Self::Stop(failure) => failure,
            Self::Read(error) => input.take_stop().unwrap_or_else(|| classify(&error)),
        }
    }
}

/// A Zstandard dictionary that the user chose for a stream whose frame
/// names it (#380), checked when it was chosen: the dictionary magic
/// number, the ID the frame names and tables that decode. It stays in
/// memory for the stream's session; a frame naming another ID still needs
/// its own.
#[derive(Clone, Debug)]
pub(in crate::archive) struct ZstdDictionary {
    id: u32,
    bytes: std::sync::Arc<[u8]>,
}

impl ZstdDictionary {
    /// The largest dictionary file read. `zstd --train` writes 110 KiB by
    /// default.
    pub(in crate::archive) const MAX_BYTES: u64 = 32 << 20;
    const MAGIC: u32 = 0xec30_a437;

    /// Check `bytes` as the dictionary with `id`. The error completes "the
    /// chosen file …".
    pub(in crate::archive) fn check(bytes: Vec<u8>, id: u32) -> Result<Self, String> {
        let magic = bytes
            .get(..4)
            .map(|magic| u32::from_le_bytes([magic[0], magic[1], magic[2], magic[3]]));
        if magic != Some(Self::MAGIC) || bytes.len() < 8 {
            return Err("is not a Zstandard dictionary".into());
        }
        let found = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if found != id {
            return Err(format!(
                "is dictionary {found}, and the frame needs dictionary {id}"
            ));
        }
        codecs::check_zstd_dictionary(&bytes)
            .map_err(|problem| format!("is a damaged Zstandard dictionary: {problem}"))?;
        Ok(Self {
            id,
            bytes: bytes.into(),
        })
    }

    pub(in crate::archive) fn id(&self) -> u32 {
        self.id
    }

    pub(in crate::archive) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// What a frame decoder holds for it besides its window: the parsed
    /// dictionary and the copy of its content the decoder starts from.
    pub(super) fn memory(&self) -> u64 {
        2 * self.bytes.len() as u64
    }
}

/// Decode a whole stream into `sink`. `progress` gets the bytes written so
/// far. Every member is decoded and checked; the result says whether a
/// format check covered every byte.
pub fn decode(
    format: StreamFormat,
    input: &mut dyn Read,
    sink: &mut dyn Write,
    budget: &DecodeBudget<'_>,
    progress: &mut dyn FnMut(u64),
) -> Result<Decoded, StreamFailure> {
    let mut input = Input::new(input, *budget);
    let mut output = Output {
        sink,
        written: 0,
        budget: *budget,
        progress,
        points: None,
    };
    let decoded = decode_from(format, &mut input, &mut output, (None, None), None)?;
    match input.after {
        None => Ok(decoded),
        Some(after) => Err(StreamFailure::TrailingData {
            offset: Some(after.start),
        }),
    }
}

/// [`decode`] of a file of its own, which can have padding or other data
/// behind the stream: see [`Decoded::trailing`]. `dictionary_window` is a
/// bound from a walk over the members or blocks, and `zstd_dictionary` the
/// one that the user chose. A bad bound can only shrink the decoder's window.
/// A raw LZMA2 stream has no header, so for one it is the dictionary itself.
/// The decoder still validates the format's checks, member trailers, and
/// index records.
pub(in crate::archive) fn decode_with(
    format: StreamFormat,
    input: &mut dyn Read,
    sink: &mut dyn Write,
    budget: &DecodeBudget<'_>,
    dictionary_window: Option<u64>,
    zstd_dictionary: Option<&ZstdDictionary>,
    progress: &mut dyn FnMut(u64),
) -> Result<Decoded, StreamFailure> {
    let mut input = Input::new(input, *budget);
    let mut output = Output {
        sink,
        written: 0,
        budget: *budget,
        progress,
        points: None,
    };
    let options = (dictionary_window, zstd_dictionary);
    decode_from(format, &mut input, &mut output, options, None)
}

/// Decode the rest of a stream from a point on, or all of it without one,
/// and note where later decodes can start. At a point, `input` starts with
/// the point's byte, and the positions in the result count from the start of
/// the stream. Its number of members does not.
pub(in crate::archive) fn decode_part(
    format: StreamFormat,
    input: &mut dyn Read,
    sink: &mut dyn Write,
    budget: &DecodeBudget<'_>,
    dictionary_window: Option<u64>,
    from: Option<&Point>,
    points: Option<&Points>,
) -> Result<Decoded, StreamFailure> {
    let mut input = Input::new(input, *budget);
    let mut output = Output {
        sink,
        written: 0,
        budget: *budget,
        progress: &mut |_| {},
        points,
    };
    if let Some(point) = from {
        input.position = point.input;
        output.written = point.output;
    }
    let options = (dictionary_window, None);
    let place = from.map(|point| &point.place);
    decode_from(format, &mut input, &mut output, options, place)
}

fn decode_from(
    format: StreamFormat,
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    options: (Option<u64>, Option<&ZstdDictionary>),
    from: Option<&Place>,
) -> Result<Decoded, StreamFailure> {
    let (members, checked) = match format {
        StreamFormat::Gzip => gzip(input, output, from)?,
        StreamFormat::Zlib => zlib(input, output)?,
        StreamFormat::Bzip2
        | StreamFormat::Xz
        | StreamFormat::LzmaAlone
        | StreamFormat::Zstd
        | StreamFormat::Brotli
        | StreamFormat::Lzip
        | StreamFormat::Lz4
        | StreamFormat::Lzop
        | StreamFormat::Szdd
        | StreamFormat::DeflateRaw
        | StreamFormat::Lzma2Raw
        | StreamFormat::Compress => codecs::decode(format, input, output, options, from)?,
    };
    output.sink.flush().map_err(|error| StreamFailure::Io {
        detail: error.to_string(),
    })?;
    Ok(Decoded {
        bytes: output.written,
        input_bytes: input.position,
        members,
        checked,
        skipped: input.skipped,
        trailing: (input.after)
            .filter(|after| !after.padding)
            .map(|after| after.start),
    })
}

/// Whether another member follows a complete one. The input is at its end
/// when none does: see [`pass_end`].
fn next_member(input: &mut Input<'_>, signature: &[u8]) -> Result<bool, StreamFailure> {
    let head = input.peek(signature.len())?;
    if head == signature {
        return Ok(true);
    }
    if !head.is_empty() && signature.starts_with(head) {
        return Err(StreamFailure::Truncated);
    }
    pass_end(input)?;
    Ok(false)
}

/// Whether `byte` fills up the end of a file: a zero byte, or the Ctrl-Z that
/// ended a file on CP/M and DOS.
pub(in crate::archive) fn is_padding(byte: u8) -> bool {
    matches!(byte, 0 | 0x1a)
}

/// Note what follows the last member. Zero bytes and Ctrl-Z characters fill
/// the last block of a disk, a tape or an old transfer, and mean nothing.
fn pass_end(input: &mut Input<'_>) -> Result<(), StreamFailure> {
    let start = input.position;
    loop {
        let bytes = input.available()?;
        let run = bytes.iter().take_while(|&&byte| is_padding(byte)).count();
        let (padding, ended) = (run == bytes.len(), bytes.is_empty());
        input.consume(run);
        if !padding || ended {
            if input.position > start || !ended {
                input.after = Some(After { start, padding });
            }
            return Ok(());
        }
    }
}

fn deflate_error(error: &io::Error) -> StreamFailure {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => StreamFailure::Truncated,
        _ => StreamFailure::damaged("the Deflate data is invalid"),
    }
}

// gzip (RFC 1952) -------------------------------------------------------

const GZIP_SIGNATURE: &[u8] = &[0x1f, 0x8b];

fn gzip_header(input: &mut Input<'_>) -> Result<GzipFields, StreamFailure> {
    let mut fixed = [0; 10];
    input.read_exact_or_truncated(&mut fixed)?;
    let mut crc = crc32fast::Hasher::new();
    crc.update(&fixed);
    if fixed[..2] != *GZIP_SIGNATURE {
        return Err(StreamFailure::damaged(
            "a gzip member does not start with its signature",
        ));
    }
    if fixed[2] != 8 {
        return Err(StreamFailure::Unsupported {
            detail: format!("gzip compression method {} is not Deflate", fixed[2]),
        });
    }
    let flags = fixed[3];
    if flags & 0xe0 != 0 {
        return Err(StreamFailure::damaged("a gzip header sets reserved flags"));
    }
    let modified = u32::from_le_bytes([fixed[4], fixed[5], fixed[6], fixed[7]]);
    let extra = if flags & 0x04 != 0 {
        let mut length = [0; 2];
        input.read_exact_or_truncated(&mut length)?;
        crc.update(&length);
        let mut extra = vec![0; usize::from(u16::from_le_bytes(length))];
        input.read_exact_or_truncated(&mut extra)?;
        crc.update(&extra);
        Some(extra)
    } else {
        None
    };
    // The text is passed a buffer at a time, so a header of any length
    // reads in fixed memory; each refill checks Cancel and the deadline.
    let mut text = |input: &mut Input<'_>| -> Result<HeaderText, StreamFailure> {
        let mut text = HeaderText {
            offset: input.position,
            ..HeaderText::default()
        };
        let mut digest = crc32fast::Hasher::new();
        loop {
            let bytes = input.available()?;
            if bytes.is_empty() {
                return Err(StreamFailure::Truncated);
            }
            let end = bytes.iter().position(|&byte| byte == 0);
            let part = &bytes[..end.unwrap_or(bytes.len())];
            crc.update(part);
            digest.update(part);
            let room = SHOWN_HEADER_TEXT - text.shown.len();
            text.shown.extend_from_slice(&part[..room.min(part.len())]);
            text.length += part.len() as u64;
            let used = part.len();
            if end.is_some() {
                crc.update(&[0]);
                input.consume(used + 1);
                text.crc32 = digest.finalize();
                return Ok(text);
            }
            input.consume(used);
        }
    };
    let name = if flags & 0x08 != 0 {
        Some(text(input)?)
    } else {
        None
    };
    let comment = if flags & 0x10 != 0 {
        Some(text(input)?)
    } else {
        None
    };
    if flags & 0x02 != 0 {
        let mut stored = [0; 2];
        input.read_exact_or_truncated(&mut stored)?;
        if u16::from_le_bytes(stored) != (crc.finalize() & 0xffff) as u16 {
            return Err(StreamFailure::CheckMismatch {
                check: "gzip header CRC",
            });
        }
    }
    Ok(GzipFields {
        name,
        comment,
        modified,
        extra,
        os: fixed[9],
        xfl: fixed[8],
        text: flags & 0x01 != 0,
        header_crc: flags & 0x02 != 0,
    })
}

fn gzip(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    from: Option<&Place>,
) -> Result<(u64, bool), StreamFailure> {
    let mut members = 0;
    let mut member = if let Some(Place::Deflate(restart)) = from {
        inflate::Member::resume(restart, input, output)?
    } else {
        output.point(input.position, || Place::Member);
        gzip_header(input)?;
        inflate::Member::new()
    };
    loop {
        member.run(input, output)?;
        let mut trailer = [0; 8];
        input.read_exact_or_truncated(&mut trailer)?;
        if u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]])
            != member.crc.clone().finalize()
        {
            return Err(StreamFailure::CheckMismatch {
                check: "gzip CRC-32",
            });
        }
        if u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]])
            != member.size as u32
        {
            return Err(StreamFailure::CheckMismatch {
                check: "gzip size (ISIZE)",
            });
        }
        members += 1;
        if !next_member(input, GZIP_SIGNATURE)? {
            return Ok((members, true));
        }
        output.point(input.position, || Place::Member);
        gzip_header(input)?;
        member.restart();
    }
}

// zlib (RFC 1950) -------------------------------------------------------

fn zlib_header(header: [u8; 2]) -> Result<bool, StreamFailure> {
    let [method, flags] = header;
    if method & 0x0f != 8 || method >> 4 > 7 {
        return Err(StreamFailure::damaged(
            "the zlib header does not name Deflate",
        ));
    }
    if (u16::from(method) << 8 | u16::from(flags)) % 31 != 0 {
        return Err(StreamFailure::damaged("the zlib header check fails"));
    }
    Ok(flags & 0x20 != 0)
}

fn adler32(state: &mut (u32, u32), bytes: &[u8]) {
    const MODULUS: u32 = 65_521;
    // 5552 is the most bytes the sums can take before they overflow.
    for block in bytes.chunks(5552) {
        for &byte in block {
            state.0 += u32::from(byte);
            state.1 += state.0;
        }
        state.0 %= MODULUS;
        state.1 %= MODULUS;
    }
}

fn zlib(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(u64, bool), StreamFailure> {
    let mut header = [0; 2];
    input.read_exact_or_truncated(&mut header)?;
    if zlib_header(header)? {
        let mut id = [0; 4];
        input.read_exact_or_truncated(&mut id)?;
        return Err(StreamFailure::NeedsDictionary {
            id: Some(u32::from_be_bytes(id)),
        });
    }
    let mut adler = (1_u32, 0_u32);
    let mut decoder = flate2::bufread::DeflateDecoder::new(&mut *input);
    let copied = copy_member(&mut decoder, output, &mut |chunk| {
        adler32(&mut adler, chunk)
    });
    drop(decoder);
    copied.map_err(|error| error.into_failure(input, deflate_error))?;
    let mut trailer = [0; 4];
    input.read_exact_or_truncated(&mut trailer)?;
    if u32::from_be_bytes(trailer) != adler.1 << 16 | adler.0 {
        return Err(StreamFailure::CheckMismatch {
            check: "zlib Adler-32",
        });
    }
    // zlib defines no concatenation: anything after the check is extra.
    pass_end(input)?;
    Ok((1, true))
}

// XZ --------------------------------------------------------------------

const XZ_MAGIC: [u8; 6] = [0xfd, b'7', b'z', b'X', b'Z', 0];

/// The check type in an XZ stream header: none, CRC32, CRC64 or SHA-256.
fn xz_check(header: &[u8]) -> Option<u8> {
    (header.len() >= 8 && header[..6] == XZ_MAGIC).then(|| header[7] & 0x0f)
}

// LZMA (.lzma) -----------------------------------------------------------

/// The literal context and position bits an LZMA properties byte codes,
/// added: what the literal probabilities grow with.
pub(in crate::archive) fn lzma_lc_lp(properties: u8) -> u32 {
    let lc = properties % 9;
    let lp = (properties / 9) % 5;
    u32::from(lc + lp)
}

/// An `.lzma` header: properties, dictionary size and declared size.
fn lzma_header(header: &[u8]) -> Option<(u8, u32, Option<u64>)> {
    let header: &[u8; 13] = header.get(..13)?.try_into().ok()?;
    let properties = header[0];
    if properties >= 9 * 5 * 5 {
        return None;
    }
    let dictionary = u32::from_le_bytes([header[1], header[2], header[3], header[4]]);
    let size = u64::from_le_bytes(header[5..13].try_into().ok()?);
    Some((properties, dictionary, (size != u64::MAX).then_some(size)))
}

// lzip ------------------------------------------------------------------

const LZIP_SIGNATURE: &[u8] = b"LZIP";

/// The dictionary size an lzip header codes, when it is valid.
fn lzip_dictionary(header: &[u8]) -> Option<u32> {
    if header.len() < 6 || header[..4] != *LZIP_SIGNATURE || header[4] != 1 {
        return None;
    }
    let exponent = u32::from(header[5] & 0x1f);
    if !(12..=29).contains(&exponent) {
        return None;
    }
    let base = 1_u32 << exponent;
    let size = base - (base / 16) * u32::from(header[5] >> 5);
    (4096..=1 << 29).contains(&size).then_some(size)
}

// Zstandard -------------------------------------------------------------

const ZSTD_MAGIC: u32 = 0xfd2f_b528;

/// What a Zstandard frame header declares (RFC 8878 3.1.1.1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) struct ZstdFrame {
    /// The header's length, from the magic number to the content size.
    pub length: usize,
    /// The window the decoder keeps: the window descriptor's, or the
    /// content size in a single-segment frame.
    pub window: u64,
    pub content_size: Option<u64>,
    pub single_segment: bool,
    /// The dictionary the frame names; zero names none.
    pub dictionary_id: Option<u32>,
}

impl ZstdFrame {
    /// The longest frame header: magic, descriptor, window, a 4-byte
    /// dictionary ID and an 8-byte content size.
    pub(in crate::archive) const MAX_LENGTH: usize = 18;

    /// The header that starts `bytes`, or `None` when they end before it
    /// does or it is not a frame header.
    pub(in crate::archive) fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.get(..4)? != ZSTD_MAGIC.to_le_bytes() {
            return None;
        }
        let descriptor = *bytes.get(4)?;
        let single_segment = descriptor & 0x20 != 0;
        let dictionary = [0, 1, 2, 4][usize::from(descriptor & 0x03)];
        let size_bytes = match descriptor >> 6 {
            0 => usize::from(single_segment),
            1 => 2,
            2 => 4,
            _ => 8,
        };
        let at = 5 + usize::from(!single_segment) + dictionary;
        let mut id = [0; 4];
        id[..dictionary].copy_from_slice(bytes.get(at - dictionary..at)?);
        let dictionary_id = Some(u32::from_le_bytes(id)).filter(|&id| id != 0);
        let field = bytes.get(at..at + size_bytes)?;
        let mut size = [0; 8];
        size[..size_bytes].copy_from_slice(field);
        let content_size = (size_bytes > 0).then(|| {
            let size = u64::from_le_bytes(size);
            if size_bytes == 2 { size + 256 } else { size }
        });
        let window = if single_segment {
            content_size?
        } else {
            let descriptor = bytes[5];
            let base = 1_u64 << (10 + u32::from(descriptor >> 3));
            base + base / 8 * u64::from(descriptor & 0x07)
        };
        Some(Self {
            length: at + size_bytes,
            window,
            content_size,
            single_segment,
            dictionary_id,
        })
    }

    /// The window the decoder keeps: the declared window, or the content
    /// size where that is smaller, as the decoder then reads the frame as a
    /// single segment.
    pub(super) fn window_kept(self) -> u64 {
        self.content_size
            .map_or(self.window, |size| self.window.min(size))
    }

    /// The memory decoding the frame takes ([`zstd_memory`]).
    pub(super) fn memory(self) -> u64 {
        zstd_memory(self.window_kept())
    }
}

/// ruzstd keeps a ring buffer this much larger than a power of two, twice
/// its largest block, where a window commonly settles.
const ZSTD_SLACK: u64 = 2 * 128 * 1024;
/// The most one call to decode blocks adds to the buffer past the window
/// before it is drained: a chunk, and the block that passes it.
const ZSTD_OVERRUN: u64 = CHUNK as u64 + 128 * 1024;
/// The decoder's memory besides its ring buffer: its Huffman and FSE
/// tables, a block's literals, sequences and bytes.
const ZSTD_TABLES: u64 = 2 * 1024 * 1024;

/// The capacity ruzstd 0.9's ring buffer takes to hold `required` bytes,
/// growing from `capacity` (`RingBuffer::reserve_amortized`).
fn zstd_capacity(capacity: u64, required: u64) -> u64 {
    let power = |bytes: u64| bytes.checked_next_power_of_two().unwrap_or(u64::MAX);
    if required <= ZSTD_SLACK {
        power(capacity).max(power(required)) + 1
    } else {
        power(required - ZSTD_SLACK).saturating_add(ZSTD_SLACK + 1)
    }
}

/// The memory ruzstd takes for a frame whose window is `window` bytes. Each
/// frame gets a new decoder, whose first reset reserves the window in one
/// allocation of [`zstd_capacity`]: up to twice the window, but a power of
/// two and 256 KiB for most. Where the window and what one decode adds do
/// not fit in that, the buffer grows once more, and both are held while
/// it copies. The decoder's tables come on top.
pub(in crate::archive) fn zstd_memory(window: u64) -> u64 {
    let reserved = zstd_capacity(0, window.saturating_add(1));
    let most = window.saturating_add(ZSTD_OVERRUN);
    let buffer = if most < reserved {
        reserved
    } else {
        reserved.saturating_add(zstd_capacity(reserved, most.saturating_add(1)))
    };
    buffer.saturating_add(ZSTD_TABLES)
}

// LZ4 -------------------------------------------------------------------

const LZ4_MAGIC: u32 = 0x184d_2204;
/// The frame that `lz4 -l` writes. Linux kernels have it.
const LZ4_LEGACY_MAGIC: u32 = 0x184c_2102;
/// The data of every block of a legacy frame except the last one.
const LZ4_LEGACY_BLOCK: usize = 8 << 20;
/// How far a block can refer back.
const LZ4_HISTORY: usize = 64 * 1024;

/// The most bytes that a legacy block takes: LZ4's own bound for data that
/// does not compress.
const LZ4_LEGACY_PACKED: usize = LZ4_LEGACY_BLOCK + LZ4_LEGACY_BLOCK / 255 + 16;

/// Whether `rest` can follow the magic number of a legacy LZ4 frame: the end
/// of the file, or the size of a block.
pub(super) fn lz4_legacy_start(rest: &[u8]) -> bool {
    rest.first_chunk().is_none_or(|&size| {
        matches!(u32::from_le_bytes(size) as usize, 1..=LZ4_LEGACY_PACKED)
            || is_lz4_frame(u32::from_le_bytes(size))
    })
}

/// Whether a frame with this magic number can be in an LZ4 file.
fn is_lz4_frame(magic: u32) -> bool {
    matches!(
        magic,
        LZ4_MAGIC | LZ4_LEGACY_MAGIC | 0x184d_2a50..=0x184d_2a5f
    )
}

/// What an LZ4 frame header declares (LZ4 frame format 1.6.4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Lz4Frame {
    /// The header's length, from the magic number to its check byte.
    length: usize,
    /// The most data of a block.
    block: usize,
    /// No block refers to the data of another one.
    independent: bool,
    block_checks: bool,
    content_check: bool,
    content_size: Option<u64>,
    /// The dictionary that the frame names; zero names none.
    dictionary_id: Option<u32>,
    /// Version 1 of the format gives every field a meaning.
    defined: bool,
}

impl Lz4Frame {
    /// The longest header: magic, flags, block size, an 8-byte content size, a
    /// 4-byte dictionary ID and the check byte.
    const MAX_LENGTH: usize = 19;

    /// The header that starts `bytes`, or `None` when they end before it does
    /// or it is not a frame header. The decoder compares its check byte.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let (magic, rest) = bytes.split_first_chunk()?;
        let &[flags, sizes, ref rest @ ..] = rest else {
            return None;
        };
        if u32::from_le_bytes(*magic) != LZ4_MAGIC {
            return None;
        }
        let set = |bit: u8| flags & bit != 0;
        let (content_size, rest) = if set(0x08) {
            let (size, rest) = rest.split_first_chunk()?;
            // `lz4` takes zero for a size that is not known.
            let size = Some(u64::from_le_bytes(*size)).filter(|&size| size != 0);
            (size, rest)
        } else {
            (None, rest)
        };
        let (dictionary_id, rest) = if set(0x01) {
            let (id, rest) = rest.split_first_chunk()?;
            (Some(u32::from_le_bytes(*id)), rest)
        } else {
            (None, rest)
        };
        Some(Self {
            length: bytes.len() - rest.split_first()?.1.len(),
            block: 1 << (8 + 2 * (sizes >> 4 & 7)),
            independent: set(0x20),
            block_checks: set(0x10),
            content_check: set(0x04),
            content_size,
            dictionary_id: dictionary_id.filter(|&id| id != 0),
            defined: flags & 0xc2 == 0x40 && sizes & 0x8f == 0 && sizes >= 0x40,
        })
    }

    /// What the frame checks, in words.
    fn check(self) -> Option<&'static str> {
        match (self.content_check, self.block_checks) {
            (true, true) => Some("XXH32 content checksum of each frame and XXH32 of each block"),
            (true, false) => Some("XXH32 content checksum of each frame"),
            (false, true) => Some("XXH32 of each block, none of the whole content"),
            (false, false) => None,
        }
    }
}

/// The data that a decoder keeps for blocks of at most `block` bytes: the
/// block, what it can refer to, and as much again, so that the data before a
/// block moves less often.
fn lz4_window(block: usize) -> usize {
    2 * LZ4_HISTORY + block
}

/// The memory for blocks of at most `block` bytes that take `packed` bytes in
/// the file.
fn lz4_memory(block: usize, packed: usize) -> u64 {
    (lz4_window(block) + (packed + 8).next_multiple_of(CHUNK)) as u64
}

/// Whether the file is Zstandard or LZ4, which share the skippable frames that
/// it starts with: the first other frame says it.
fn behind_skippable(
    file: &mut (impl Read + Seek),
    length: u64,
    budget: &DecodeBudget<'_>,
) -> Result<Option<StreamFormat>, StreamFailure> {
    let start = first_frame(file, length, budget)?;
    let mut reader = FactReader::new(file, length, budget);
    let format = reader
        .bytes(start, 8)?
        .and_then(StreamFormat::from_signature);
    Ok(format.filter(|format| matches!(format, StreamFormat::Zstd | StreamFormat::Lz4)))
}

/// Where the first frame with data starts, after any skippable frames.
fn first_frame(
    file: &mut (impl Read + Seek),
    length: u64,
    budget: &DecodeBudget<'_>,
) -> Result<u64, StreamFailure> {
    let mut reader = FactReader::new(file, length, budget);
    let mut at = 0_u64;
    while let Some(&[0x50..=0x5f, 0x2a, 0x4d, 0x18, a, b, c, d]) = reader.bytes(at, 8)? {
        at += 8 + u64::from(u32::from_le_bytes([a, b, c, d]));
    }
    Ok(at)
}

// lzop ------------------------------------------------------------------

pub(super) const LZOP_MAGIC: [u8; 9] = *b"\x89LZO\0\r\n\x1a\n";

/// What lzop writes before each file.
#[derive(Clone, Debug, Eq, PartialEq)]
struct LzopHeader {
    /// From the magic number to the checksum of the header.
    length: usize,
    version: u16,
    method: u8,
    flags: u32,
    filter: Option<u32>,
    modified: u64,
    name: Vec<u8>,
}

impl LzopHeader {
    const DATA_ADLER32: u32 = 1;
    const PACKED_ADLER32: u32 = 2;
    const EXTRA: u32 = 0x40;
    const DATA_CRC32: u32 = 0x100;
    const PACKED_CRC32: u32 = 0x200;
    /// lzop wrote more than one file.
    const SEVERAL: u32 = 0x400;
    const FILTER: u32 = 0x800;
    const HEADER_CRC32: u32 = 0x1000;
    /// With a filter and the longest name.
    const MAX_LENGTH: usize = LZOP_MAGIC.len() + 29 + 255 + 4;
    /// The oldest version whose header has all of these fields.
    const OLDEST: u16 = 0x0940;

    /// The header that starts `bytes`, or `None` when they end before it does.
    /// The decoder compares its checksum.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let mut rest = bytes.strip_prefix(&LZOP_MAGIC)?;
        let mut take = |count: usize| {
            let (field, after) = rest.split_at_checked(count)?;
            rest = after;
            Some(
                field
                    .iter()
                    .fold(0_u64, |value, byte| value << 8 | u64::from(*byte)),
            )
        };
        let version = take(2)? as u16;
        // The versions of the library and of the program that is needed.
        take(4)?;
        let method = take(1)? as u8;
        let _level = take(1)?;
        let flags = take(4)? as u32;
        let filter = if flags & Self::FILTER == 0 {
            None
        } else {
            Some(take(4)? as u32)
        };
        let _mode = take(4)?;
        let modified = take(4)? | take(4)? << 32;
        let name = take(1)? as usize;
        let (name, rest) = rest.split_at_checked(name)?;
        let (_checksum, rest) = rest.split_at_checked(4)?;
        Some(Self {
            length: bytes.len() - rest.len(),
            version,
            method,
            flags,
            filter,
            modified,
            name: name.to_vec(),
        })
    }

    /// How many of these checksums a block has.
    fn sums(&self, bits: u32) -> u64 {
        u64::from((self.flags & bits).count_ones())
    }

    /// What is checked, in words.
    fn check(&self) -> Option<&'static str> {
        if self.flags & Self::DATA_CRC32 != 0 {
            Some("CRC-32 of each block")
        } else if self.flags & Self::DATA_ADLER32 != 0 {
            Some("Adler-32 of each block")
        } else {
            None
        }
    }
}

// SZDD ------------------------------------------------------------------

pub(super) const SZDD_MAGIC: [u8; 8] = *b"SZDD\x88\xf0\x27\x33";
/// The magic number, the method, the letter that the name lost and the size.
const SZDD_HEADER: usize = 14;
const SZDD_WINDOW: usize = 4096;

// Facts -----------------------------------------------------------------

/// Whether `prefix` can start a stream of a format without a signature.
pub(super) fn plausible_start(format: StreamFormat, prefix: &[u8]) -> bool {
    match format {
        StreamFormat::Zlib => prefix.len() >= 2 && zlib_header([prefix[0], prefix[1]]).is_ok(),
        StreamFormat::LzmaAlone => {
            lzma_header(prefix).is_some_and(|(_, dictionary, _)| dictionary >= 4096)
        }
        // RFC 7932 leaves one window code invalid, low bits 0010001, which
        // the large-window extension uses. Any other first byte can start a
        // stream, so only the suffix chooses Brotli.
        StreamFormat::Brotli => prefix.first().is_some_and(|&byte| byte & 0x7f != 0x11),
        _ => StreamFormat::from_signature(prefix) == Some(format),
    }
}

/// Read what the stream's first header and, where the format allows it, its
/// trailers record. Reads a few KiB, plus each lzip trailer or XZ footer,
/// index and header for at most `MAX_TRAILERS` of them, any XZ stream
/// padding, and a gzip header whole, however long its name and comment
/// are, all under the read budget, the deadline and cancellation.
/// `progress` gets the bytes of a gzip header read so far, as they are read.
pub fn read_facts(
    format: StreamFormat,
    file: &mut (impl Read + Seek),
    budget: &DecodeBudget<'_>,
    progress: &mut dyn FnMut(u64),
) -> Result<StreamFacts, StreamFailure> {
    read_facts_with_xz_windows(format, file, budget, progress, None)
}

/// Also walk XZ block headers when the caller will decode the stream.
pub(in crate::archive) fn read_facts_with_xz_windows(
    format: StreamFormat,
    file: &mut (impl Read + Seek),
    budget: &DecodeBudget<'_>,
    progress: &mut dyn FnMut(u64),
    xz_windows: Option<XzWindows>,
) -> Result<StreamFacts, StreamFailure> {
    let io = |error: io::Error| StreamFailure::Io {
        detail: error.to_string(),
    };
    if !StreamFormat::ALL.contains(&format) {
        return Err(StreamFailure::Unsupported {
            detail: format!(
                "this edition of ArcForge does not read a {}",
                format.label()
            ),
        });
    }
    let length = file.seek(SeekFrom::End(0)).map_err(io)?;
    file.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut facts = StreamFacts {
        format,
        stored_name: None,
        stored_modified: None,
        stored_comment: None,
        check: None,
        window_bytes: None,
        size: None,
        members: None,
        warning: None,
        crc32: None,
        decoder_memory: None,
        dictionary_window: None,
        header: StreamHeader::default(),
    };
    // A raw stream has no header. Listing never needs to start its decoder.
    if format.explicit_only() {
        #[cfg(not(arcforge_variant = "unpacker-free"))]
        if format == StreamFormat::Lzma2Raw {
            facts.window_bytes = Some(u64::from(codecs::RAW_LZMA2_DICT));
            facts.decoder_memory = Some(codecs::raw_lzma2_memory());
        } else {
            facts.window_bytes = Some(32 * 1024);
            facts.decoder_memory = Some(codecs::RAW_DEFLATE_MEMORY);
        }
        return Ok(facts);
    }
    let mut head = Vec::new();
    (&mut *file).take(18).read_to_end(&mut head).map_err(io)?;
    let format = match (format, &head[..]) {
        (StreamFormat::Zstd | StreamFormat::Lz4, [0x50..=0x5f, 0x2a, 0x4d, 0x18, ..]) => {
            behind_skippable(file, length, budget)?.unwrap_or(format)
        }
        _ => format,
    };
    facts.format = format;
    // What a decode of the whole stream with no output bound takes, once
    // the payload's size is known.
    let whole = |size| DecodeBudget {
        max_output: u64::MAX,
        recorded_size: size,
        ..*budget
    };
    match format {
        StreamFormat::Gzip => {
            file.seek(SeekFrom::Start(0)).map_err(io)?;
            // RFC 1952 sets no length for the name or the comment, so the
            // header is read to its end, reporting as it goes.
            let mut reporting = Reporting {
                inner: &mut *file,
                read: 0,
                progress,
            };
            let header = gzip_header(&mut Input::new(&mut reporting, *budget))?;
            facts.stored_name = header.name.as_ref().map(HeaderText::display);
            facts.stored_comment = header.comment.as_ref().map(HeaderText::display);
            facts.stored_modified = (header.modified != 0).then_some(i64::from(header.modified));
            facts.header.gzip = Some(header);
            facts.check = Some("CRC-32 and size of each gzip member");
        }
        StreamFormat::Zlib => {
            facts.check = Some("Adler-32");
            facts.header.zlib = head.get(..2).and_then(|bytes| bytes.try_into().ok());
        }
        StreamFormat::Bzip2 => {
            facts.header.bzip2_level = head
                .get(3)
                .and_then(|level| level.checked_sub(b'0'))
                .filter(|level| (1..=9).contains(level));
            facts.window_bytes = facts
                .header
                .bzip2_level
                .map(|level| u64::from(level) * 100_000);
            facts.check = Some("CRC of each block and of the stream");
        }
        StreamFormat::Xz => {
            facts.check = match xz_check(&head) {
                Some(0) => None,
                Some(1) => Some("CRC-32 of each block"),
                Some(4) => Some("CRC-64 of each block"),
                Some(10) => Some("SHA-256 of each block"),
                _ => Some("an unknown check"),
            };
            facts.header.xz_check = xz_check(&head);
            if let Some(block) = xz_first_block(file, length)? {
                facts.header.xz_filters = Some(block.filters);
                facts.header.dictionary = block.dictionary;
            }
            let index = xz_walk(file, length, budget, MAX_TRAILERS, xz_windows)?;
            facts.size = index.as_ref().map(|walk| walk.size);
            facts.header.xz_blocks = index.as_ref().map(|walk| walk.blocks);
            facts.dictionary_window = index.as_ref().and_then(|walk| walk.dictionary_window);
            facts.decoder_memory = index
                .and_then(|walk| walk.first_window)
                .or(facts.header.dictionary.map(u64::from))
                .map(|dictionary| whole(facts.size).memory_for(StreamFormat::Xz, dictionary));
        }
        StreamFormat::LzmaAlone => {
            if let Some((properties, dictionary, size)) = lzma_header(&head) {
                facts.window_bytes = Some(u64::from(dictionary));
                facts.size = size;
                facts.decoder_memory = Some(whole(size).lzma_alone_memory(
                    u64::from(dictionary),
                    size,
                    lzma_lc_lp(properties),
                ));
            }
        }
        StreamFormat::Lzip => {
            facts.header.dictionary = lzip_dictionary(&head);
            facts.window_bytes = facts.header.dictionary.map(u64::from);
            facts.check = Some("CRC-32 and sizes of each lzip member");
            if let Some(walk) = lzip_members(file, length, budget, MAX_TRAILERS)? {
                facts.members = Some(walk.members);
                facts.size = Some(walk.size);
                facts.crc32 = walk.crc32.filter(|_| walk.members == 1);
                facts.dictionary_window = Some(walk.window);
                facts.decoder_memory = Some(lzip_memory(walk.first_window));
            } else {
                facts.decoder_memory = facts.window_bytes.map(lzip_memory);
            }
        }
        StreamFormat::Zstd => {
            if head.len() >= 5
                && u32::from_le_bytes([head[0], head[1], head[2], head[3]]) == ZSTD_MAGIC
            {
                let descriptor = head[4];
                if descriptor & 0x04 != 0 {
                    facts.check = Some("XXH64 content checksum of each frame");
                }
                let single_segment = descriptor & 0x20 != 0;
                facts.header.zstd =
                    Some((descriptor, head.get(5).copied().filter(|_| !single_segment)));
                if let Some(frame) = ZstdFrame::parse(&head) {
                    if !single_segment {
                        facts.window_bytes = Some(frame.window);
                    }
                    facts.decoder_memory = Some(frame.memory());
                }
            }
        }
        StreamFormat::Lz4 => {
            let start = first_frame(file, length, budget)?;
            head.clear();
            file.seek(SeekFrom::Start(start)).map_err(io)?;
            (&mut *file)
                .take(Lz4Frame::MAX_LENGTH as u64)
                .read_to_end(&mut head)
                .map_err(io)?;
            if let Some(frame) = Lz4Frame::parse(&head).filter(|frame| frame.defined) {
                facts.check = frame.check();
                facts.window_bytes = Some(frame.block as u64);
                facts.decoder_memory = Some(lz4_memory(frame.block, frame.block));
            } else if head.starts_with(&LZ4_LEGACY_MAGIC.to_le_bytes()) {
                facts.window_bytes = Some(LZ4_LEGACY_BLOCK as u64);
                facts.decoder_memory = Some(lz4_memory(LZ4_LEGACY_BLOCK, LZ4_LEGACY_PACKED));
            }
        }
        StreamFormat::Brotli => {
            facts.window_bytes = head.first().map(|&byte| brotli_window(byte));
        }
        StreamFormat::Compress => {
            facts.window_bytes = head.get(2).map(|flags| 1_u64 << (flags & 0x1f));
        }
        StreamFormat::Lzop => {
            head.clear();
            file.seek(SeekFrom::Start(0)).map_err(io)?;
            (&mut *file)
                .take(LzopHeader::MAX_LENGTH as u64 + 4)
                .read_to_end(&mut head)
                .map_err(io)?;
            if let Some(header) = LzopHeader::parse(&head) {
                facts.check = header.check();
                facts.stored_name = (!header.name.is_empty()).then(|| latin1(&header.name));
                facts.stored_modified = i64::try_from(header.modified)
                    .ok()
                    .filter(|&time| time != 0);
                facts.window_bytes = head[header.length..]
                    .first_chunk()
                    .map(|size| u64::from(u32::from_be_bytes(*size)));
                if header.flags & LzopHeader::SEVERAL != 0 {
                    facts.members = lzop_members(file, length, budget)?;
                    let count = facts.members.map_or("several".into(), |n| n.to_string());
                    facts.warning = Some(format!(
                        "lzop put {count} files into this one. ArcForge reads them as one file, the data of each one behind the one before."
                    ));
                }
            }
        }
        StreamFormat::Szdd => {
            facts.size = head[..head.len().min(SZDD_HEADER)]
                .last_chunk()
                .filter(|_| head.len() >= SZDD_HEADER)
                .map(|size| u64::from(u32::from_le_bytes(*size)));
            facts.window_bytes = Some(SZDD_WINDOW as u64);
        }
        StreamFormat::DeflateRaw | StreamFormat::Lzma2Raw => unreachable!("no header"),
    }
    file.seek(SeekFrom::Start(0)).map_err(io)?;
    Ok(facts)
}

/// A reader that reports the bytes read so far after each read.
struct Reporting<'a, R> {
    inner: &'a mut R,
    read: u64,
    progress: &'a mut dyn FnMut(u64),
}

impl<R: Read> Read for Reporting<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.read += count as u64;
        (self.progress)(self.read);
        Ok(count)
    }
}

/// What an XZ block header records of how the block was compressed.
struct XzBlock {
    /// The filter IDs, in order.
    filters: Vec<u64>,
    /// The LZMA2 filter's dictionary.
    dictionary: Option<u32>,
}

/// The first XZ block's header, after the 12-byte stream header. `None`
/// when the header cannot be read whole or does not parse; decoding then
/// reports why.
fn xz_first_block(
    file: &mut (impl Read + Seek),
    length: u64,
) -> Result<Option<XzBlock>, StreamFailure> {
    let io = |error: io::Error| StreamFailure::Io {
        detail: error.to_string(),
    };
    if length < 13 {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(12)).map_err(io)?;
    let mut size = [0];
    if !read_whole(file.read_exact(&mut size))? || size[0] == 0 {
        // A zero byte starts the index: the stream has no block.
        return Ok(None);
    }
    let mut header = vec![0; (usize::from(size[0]) + 1) * 4 - 1];
    if !read_whole(file.read_exact(&mut header))? {
        return Ok(None);
    }
    Ok(parse_xz_block_header(&header))
}

/// Whether `read` got all it asked for. False only when the file ends first.
fn read_whole(read: io::Result<()>) -> Result<bool, StreamFailure> {
    match read {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(StreamFailure::Io {
            detail: error.to_string(),
        }),
    }
}

/// Parse an XZ block header after its size byte (xz file format 3.1).
fn parse_xz_block_header(header: &[u8]) -> Option<XzBlock> {
    let mut at = 0_usize;
    let vli = |bytes: &[u8], at: &mut usize| -> Option<u64> {
        let mut value = 0_u64;
        for shift in 0..9 {
            let byte = *bytes.get(*at)?;
            *at += 1;
            value |= u64::from(byte & 0x7f) << (shift * 7);
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    };
    let flags = *header.get(at)?;
    at += 1;
    if flags & 0x40 != 0 {
        vli(header, &mut at)?;
    }
    if flags & 0x80 != 0 {
        vli(header, &mut at)?;
    }
    let mut filters = Vec::new();
    let mut dictionary = None;
    for _ in 0..=(flags & 0x03) {
        let id = vli(header, &mut at)?;
        let size = usize::try_from(vli(header, &mut at)?).ok()?;
        let properties = header.get(at..at.checked_add(size)?)?;
        at += size;
        if id == 0x21 {
            let byte = *properties.first()?;
            dictionary = match byte {
                40 => Some(u32::MAX),
                0..=39 => Some((2 | (u32::from(byte) & 1)) << (u32::from(byte) / 2 + 11)),
                _ => None,
            };
        }
        filters.push(id);
    }
    Some(XzBlock {
        filters,
        dictionary,
    })
}

/// RFC 7932's WBITS from the first byte: the window is 2^WBITS - 16.
fn brotli_window(byte: u8) -> u64 {
    let bits = if byte & 1 == 0 {
        16
    } else if byte & 0x0e != 0 {
        17 + u32::from((byte >> 1) & 7)
    } else if byte & 0x70 != 0 {
        8 + u32::from((byte >> 4) & 7)
    } else {
        17
    };
    (1_u64 << bits) - 16
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

/// What the trailers and headers of an lzip file's members record.
struct LzipWalk {
    members: u64,
    /// The sum of the data sizes.
    size: u64,
    /// The CRC-32 of the first member's data.
    crc32: Option<u32>,
    /// The smaller of the first member's dictionary and decoded size.
    first_window: u64,
    /// The largest such window across all members.
    window: u64,
}

/// Walk lzip members back from the end through the member sizes their
/// trailers record, for at most `max_members` of them. `None` when the
/// walk does not land exactly on the start: trailing data or damage, which
/// decoding then reports, or more members than that.
fn lzip_members(
    file: &mut (impl Read + Seek),
    length: u64,
    budget: &DecodeBudget<'_>,
    max_members: u64,
) -> Result<Option<LzipWalk>, StreamFailure> {
    let mut end = length;
    let mut members = 0_u64;
    let mut size = 0_u64;
    let mut crc32 = None;
    let mut window = 0_u64;
    let mut largest = 0_u64;
    let mut reads = 0_u64;
    while end > 0 {
        budget
            .cancel
            .check()
            .map_err(|_| StreamFailure::Cancelled)?;
        if budget.expired() {
            return Err(StreamFailure::limit(budget.time_limit));
        }
        reads += 26;
        if reads > budget.max_input {
            return Err(StreamFailure::limit(budget.input_limit));
        }
        if end < 26 {
            return Ok(None);
        }
        let mut trailer = [0; 20];
        let read = file
            .seek(SeekFrom::Start(end - 20))
            .and_then(|_| file.read_exact(&mut trailer));
        if !read_whole(read)? {
            return Ok(None);
        }
        let member_size = u64::from_le_bytes(trailer[12..20].try_into().unwrap_or_default());
        if member_size < 26 || member_size > end {
            return Ok(None);
        }
        let start = end - member_size;
        let mut header = [0; 6];
        let read = file
            .seek(SeekFrom::Start(start))
            .and_then(|_| file.read_exact(&mut header));
        if !read_whole(read)? {
            return Ok(None);
        }
        let Some(dictionary) = lzip_dictionary(&header) else {
            return Ok(None);
        };
        let decoded = u64::from_le_bytes(trailer[4..12].try_into().unwrap_or_default());
        window = u64::from(dictionary).min(decoded.max(MIN_WINDOW));
        largest = largest.max(window);
        let Some(total) = size.checked_add(decoded) else {
            return Ok(None);
        };
        size = total;
        crc32 = Some(u32::from_le_bytes(
            trailer[..4].try_into().unwrap_or_default(),
        ));
        members += 1;
        if members > max_members {
            return Ok(None);
        }
        end = start;
    }
    Ok((members > 0).then_some(LzipWalk {
        members,
        size,
        crc32,
        first_window: window,
        window: largest,
    }))
}

/// Count the files that lzop put one behind the other. `None` when the blocks
/// do not lead to the end of the last one.
fn lzop_members(
    file: &mut (impl Read + Seek),
    length: u64,
    budget: &DecodeBudget<'_>,
) -> Result<Option<u64>, StreamFailure> {
    let (mut at, mut members, mut reads) = (0_u64, 0, 0);
    while at < length {
        let mut head = vec![0; (length - at).min(LzopHeader::MAX_LENGTH as u64) as usize];
        if !read_fact_bytes(file, at, &mut head, &mut reads, budget)? {
            return Ok(None);
        }
        let Some(header) = LzopHeader::parse(&head) else {
            break;
        };
        at += header.length as u64;
        loop {
            let mut sizes = [0; 8];
            let count = length.saturating_sub(at).min(8) as usize;
            if count < 4 || !read_fact_bytes(file, at, &mut sizes[..count], &mut reads, budget)? {
                return Ok(None);
            }
            let sizes = u64::from_be_bytes(sizes);
            let (size, packed) = (sizes >> 32, sizes & 0xffff_ffff);
            if size == 0 {
                at += 4;
                break;
            }
            let mut sums = header.sums(LzopHeader::DATA_ADLER32 | LzopHeader::DATA_CRC32);
            if packed < size {
                sums += header.sums(LzopHeader::PACKED_ADLER32 | LzopHeader::PACKED_CRC32);
            }
            at += 8 + 4 * sums + packed;
        }
        members += 1;
    }
    Ok((members > 0).then_some(members))
}

/// At most this many lzip members or XZ streams are walked back from the
/// end to sum the recorded size; past it the size is left unknown, so a
/// file of many tiny members still opens within its time limit.
const MAX_TRAILERS: u64 = 4096;
/// An XZ index larger than this leaves the size unknown.
const MAX_XZ_INDEX: u64 = 1 << 20;

/// Read `buffer.len()` bytes at `offset` for the facts walk, charged to the
/// read budget. False when the file cannot supply them.
fn read_fact_bytes(
    file: &mut (impl Read + Seek),
    offset: u64,
    buffer: &mut [u8],
    reads: &mut u64,
    budget: &DecodeBudget<'_>,
) -> Result<bool, StreamFailure> {
    budget
        .cancel
        .check()
        .map_err(|_| StreamFailure::Cancelled)?;
    if budget.expired() {
        return Err(StreamFailure::limit(budget.time_limit));
    }
    *reads = reads.saturating_add(buffer.len() as u64);
    if *reads > budget.max_input {
        return Err(StreamFailure::limit(budget.input_limit));
    }
    let read = file
        .seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_exact(buffer));
    read_whole(read)
}

/// An XZ multibyte integer at the start of `bytes`, and its length.
fn xz_integer(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0_u64;
    for (index, &byte) in bytes.iter().take(9).enumerate() {
        value |= u64::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            // A zero continuation byte is not the shortest encoding.
            return (index == 0 || byte != 0).then_some((value, index + 1));
        }
    }
    None
}

/// The uncompressed size, the padded size of the blocks and the number
/// of blocks one XZ index records, when the index and its CRC32 are
/// valid. `each` gets every block's padded and decoded size, in order.
fn xz_index_totals(index: &[u8], each: &mut dyn FnMut(u64, u64)) -> Option<(u64, u64, u64)> {
    let (body, crc) = index.split_at(index.len().checked_sub(4)?);
    if index.first() != Some(&0)
        || u32::from_le_bytes(crc.try_into().ok()?) != crc32fast::hash(body)
    {
        return None;
    }
    let (records, mut at) = xz_integer(body.get(1..)?)?;
    at += 1;
    let (mut uncompressed, mut blocks) = (0_u64, 0_u64);
    for _ in 0..records {
        let (unpadded, used) = xz_integer(body.get(at..)?)?;
        at += used;
        let (size, used) = xz_integer(body.get(at..)?)?;
        at += used;
        if unpadded == 0 {
            return None;
        }
        let padded = unpadded.checked_add(3)? & !3;
        uncompressed = uncompressed.checked_add(size)?;
        blocks = blocks.checked_add(padded)?;
        each(padded, size);
    }
    // Up to three zero bytes pad the index to a multiple of four.
    let padding = body.get(at..)?;
    (padding.len() < 4 && padding.iter().all(|&byte| byte == 0)).then_some((
        uncompressed,
        blocks,
        records,
    ))
}

/// What the indexes of an XZ file record, and its block headers declare.
struct XzWalk {
    /// The uncompressed size of every stream.
    size: u64,
    /// The blocks the indexes record.
    blocks: u64,
    /// The first block's dictionary, when headers were read.
    first_window: Option<u64>,
    /// The largest LZMA2 dictionary a block needs, when headers were read.
    dictionary_window: Option<u64>,
}

/// Whether the caller can enforce a dictionary bound during XZ decoding.
#[derive(Clone, Copy)]
pub(in crate::archive) enum XzWindows {
    Declared,
    Bounded,
}

/// The size and the number of blocks the indexes of an XZ file record,
/// walking at most `max_streams` streams back from the end under the read
/// budget, the deadline and cancellation, and with `headers` the
/// dictionary of every block, read from its header where the index puts
/// it. `None` when the structure is not as the format requires; decoding
/// then reports what is wrong. Decoding also checks each index record
/// against the block it describes.
fn xz_walk(
    file: &mut (impl Read + Seek),
    length: u64,
    budget: &DecodeBudget<'_>,
    max_streams: u64,
    windows: Option<XzWindows>,
) -> Result<Option<XzWalk>, StreamFailure> {
    if !length.is_multiple_of(4) {
        return Ok(None);
    }
    let mut end = length;
    let mut size = 0_u64;
    let mut records = 0_u64;
    let mut streams = 0_u64;
    let mut reads = 0_u64;
    let mut dictionary_window = 0_u64;
    let mut first_window = None;
    let mut chunk = vec![0; 4096];
    while end > 0 {
        let mut footer = [0; 12];
        if end < 32 || !read_fact_bytes(file, end - 12, &mut footer, &mut reads, budget)? {
            return Ok(None);
        }
        // Stream padding, groups of four zero bytes, is scanned for only
        // when the bytes before `end` are not a footer.
        if footer[10..] != *b"YZ" {
            loop {
                let take = end.min(chunk.len() as u64) as usize;
                if !read_fact_bytes(
                    file,
                    end - take as u64,
                    &mut chunk[..take],
                    &mut reads,
                    budget,
                )? {
                    return Ok(None);
                }
                match chunk[..take].iter().rposition(|&byte| byte != 0) {
                    Some(last) => {
                        let data_end = end - take as u64 + last as u64 + 1;
                        if !(end - data_end).is_multiple_of(4) {
                            return Ok(None);
                        }
                        end = data_end;
                        break;
                    }
                    None if end > take as u64 => end -= take as u64,
                    None => return Ok(None),
                }
            }
            if end < 32 || !read_fact_bytes(file, end - 12, &mut footer, &mut reads, budget)? {
                return Ok(None);
            }
        }
        if footer[10..] != *b"YZ"
            || footer[8] != 0
            || u32::from_le_bytes([footer[0], footer[1], footer[2], footer[3]])
                != crc32fast::hash(&footer[4..10])
        {
            return Ok(None);
        }
        let index_size = (u64::from(u32::from_le_bytes([
            footer[4], footer[5], footer[6], footer[7],
        ])) + 1)
            * 4;
        if index_size > MAX_XZ_INDEX || index_size + 24 > end {
            return Ok(None);
        }
        let index_start = end - 12 - index_size;
        let mut index = vec![0; index_size as usize];
        if !read_fact_bytes(file, index_start, &mut index, &mut reads, budget)? {
            return Ok(None);
        }
        let Some((uncompressed, blocks, count)) = xz_index_totals(&index, &mut |_, _| {}) else {
            return Ok(None);
        };
        records = records.saturating_add(count);
        let Some(start) = index_start
            .checked_sub(blocks)
            .and_then(|start| start.checked_sub(12))
        else {
            return Ok(None);
        };
        let mut header = [0; 12];
        if !read_fact_bytes(file, start, &mut header, &mut reads, budget)? {
            return Ok(None);
        }
        if header[..6] != XZ_MAGIC
            || header[6..8] != footer[8..10]
            || u32::from_le_bytes([header[8], header[9], header[10], header[11]])
                != crc32fast::hash(&header[6..8])
        {
            return Ok(None);
        }
        if let Some(windows) = windows {
            let mut offset = start + 12;
            let mut padded = Vec::new();
            xz_index_totals(&index, &mut |stored, decoded| {
                padded.push((stored, decoded))
            });
            for (block, (stored, decoded)) in padded.into_iter().enumerate() {
                let Some(declared) = xz_block_header_dictionary(file, offset, &mut reads, budget)?
                else {
                    return Ok(None);
                };
                let bound = match windows {
                    XzWindows::Declared => u64::from(declared),
                    XzWindows::Bounded => {
                        // The backend checks the limit in whole KiB.
                        let rounded = decoded.max(MIN_WINDOW).saturating_add(1023) & !1023;
                        u64::from(declared).min(rounded)
                    }
                };
                if block == 0 {
                    first_window = Some(bound);
                }
                dictionary_window = dictionary_window.max(bound);
                offset += stored;
            }
        }
        let Some(total) = size.checked_add(uncompressed) else {
            return Ok(None);
        };
        size = total;
        streams += 1;
        if streams > max_streams {
            return Ok(None);
        }
        end = start;
    }
    Ok(Some(XzWalk {
        size,
        blocks: records,
        first_window,
        dictionary_window: windows.map(|_| dictionary_window),
    }))
}

/// The LZMA2 dictionary the XZ block at `offset` declares. `None` when the
/// header cannot be read whole or names no dictionary.
fn xz_block_header_dictionary(
    file: &mut (impl Read + Seek),
    offset: u64,
    reads: &mut u64,
    budget: &DecodeBudget<'_>,
) -> Result<Option<u32>, StreamFailure> {
    let mut size = [0];
    if !read_fact_bytes(file, offset, &mut size, reads, budget)? || size[0] == 0 {
        return Ok(None);
    }
    let mut header = vec![0; (usize::from(size[0]) + 1) * 4 - 1];
    if !read_fact_bytes(file, offset + 1, &mut header, reads, budget)? {
        return Ok(None);
    }
    Ok(parse_xz_block_header(&header).and_then(|block| block.dictionary))
}

struct MemoryProbe<'a, R> {
    file: &'a mut R,
    bytes_read: &'a mut u64,
}

impl<R: Read> Read for MemoryProbe<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.file.read(buffer)?;
        *self.bytes_read = self.bytes_read.saturating_add(read as u64);
        Ok(read)
    }
}

impl<R: Seek> Seek for MemoryProbe<'_, R> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

/// The most memory decoding the whole input takes, from what its headers,
/// trailers and indexes declare, without decoding it: the largest of what
/// each lzip member or XZ block needs for its dictionary, or the memory
/// each Zstandard frame ([`zstd_memory`]) needs,
/// which [`DecodeBudget::memory_for`] turns into what the decoder then
/// takes. Reads each member's trailer and header, each XZ index and block
/// header, and each Zstandard block header, so it is work in proportion
/// to their number, under the read budget, the deadline and
/// cancellation. `None` for another format, and when the structure cannot
/// be followed to the end, or an XZ index is past 1 MiB: decoding then
/// checks each part as it starts, and says what is wrong.
pub(in crate::archive) fn declared_memory(
    format: StreamFormat,
    file: &mut (impl Read + Seek),
    budget: &DecodeBudget<'_>,
    bytes_read: &mut u64,
    xz_windows: XzWindows,
) -> Result<Option<u64>, StreamFailure> {
    let io = |error: io::Error| StreamFailure::Io {
        detail: error.to_string(),
    };
    let mut file = MemoryProbe { file, bytes_read };
    let length = file.seek(SeekFrom::End(0)).map_err(io)?;
    let declared = match format {
        StreamFormat::Lzip => {
            lzip_members(&mut file, length, budget, u64::MAX)?.map(|walk| walk.window)
        }
        StreamFormat::Xz => xz_walk(&mut file, length, budget, u64::MAX, Some(xz_windows))?
            .and_then(|walk| walk.dictionary_window),
        StreamFormat::Zstd => zstd_frames(&mut file, length, budget)?,
        _ => None,
    };
    file.seek(SeekFrom::Start(0)).map_err(io)?;
    Ok(declared)
}

/// The most memory a Zstandard frame of the file takes ([`zstd_memory`]),
/// walking frame headers and passing each block by its 3-byte header,
/// and skippable frames by their size. Reads a few KiB at a time where a
/// header is, so blocks smaller than that are passed from one read.
fn zstd_frames(
    file: &mut (impl Read + Seek),
    length: u64,
    budget: &DecodeBudget<'_>,
) -> Result<Option<u64>, StreamFailure> {
    let mut reader = FactReader::new(file, length, budget);
    let mut at = 0_u64;
    let mut most = None;
    while at < length {
        let Some(&[a, b, c, d]) = reader.bytes(at, 4)? else {
            return Ok(None);
        };
        match u32::from_le_bytes([a, b, c, d]) {
            ZSTD_MAGIC => {
                let head = reader.bytes(at, ZstdFrame::MAX_LENGTH)?;
                let Some(frame) = head.and_then(ZstdFrame::parse) else {
                    return Ok(None);
                };
                let checksum = head.is_some_and(|head| head[4] & 0x04 != 0);
                most = most.max(Some(frame.memory()));
                at += frame.length as u64;
                loop {
                    let Some(&[a, b, c]) = reader.bytes(at, 3)? else {
                        return Ok(None);
                    };
                    let header = u32::from_le_bytes([a, b, c, 0]);
                    let size = u64::from(header >> 3);
                    // Raw and compressed blocks hold their size; an RLE
                    // block holds one byte; the fourth type is reserved.
                    let content = match (header >> 1) & 3 {
                        0 | 2 => size,
                        1 => 1,
                        _ => return Ok(None),
                    };
                    at = at.saturating_add(3 + content);
                    if header & 1 != 0 {
                        break;
                    }
                }
                if checksum {
                    at = at.saturating_add(4);
                }
            }
            0x184d_2a50..=0x184d_2a5f => {
                let Some(&[_, _, _, _, a, b, c, d]) = reader.bytes(at, 8)? else {
                    return Ok(None);
                };
                let size = u32::from_le_bytes([a, b, c, d]);
                at = at.saturating_add(8 + u64::from(size));
            }
            // Trailing data: decoding says where.
            _ => return Ok(None),
        }
    }
    Ok(most.filter(|_| at == length))
}

/// Reads for a walk over a file's headers, a few KiB at a time, charged to
/// the read budget.
struct FactReader<'a, F> {
    file: &'a mut F,
    length: u64,
    budget: &'a DecodeBudget<'a>,
    reads: u64,
    buffer: Vec<u8>,
    /// Where `buffer` starts in the file.
    start: u64,
}

impl<'a, F: Read + Seek> FactReader<'a, F> {
    const READ: u64 = 4096;

    fn new(file: &'a mut F, length: u64, budget: &'a DecodeBudget<'a>) -> Self {
        Self {
            file,
            length,
            budget,
            reads: 0,
            buffer: Vec::new(),
            start: 0,
        }
    }

    /// The `count` bytes at `offset`, or fewer where the file ends before
    /// them; `None` when the file ends there or cannot supply them.
    fn bytes(&mut self, offset: u64, count: usize) -> Result<Option<&[u8]>, StreamFailure> {
        if offset >= self.length {
            return Ok(None);
        }
        let wanted = (count as u64).min(self.length - offset);
        let end = self.start + self.buffer.len() as u64;
        if offset < self.start || offset + wanted > end {
            let take = Self::READ.max(wanted).min(self.length - offset);
            self.buffer.resize(take as usize, 0);
            self.start = offset;
            if !read_fact_bytes(
                self.file,
                offset,
                &mut self.buffer,
                &mut self.reads,
                self.budget,
            )? {
                self.buffer.clear();
                return Ok(None);
            }
        }
        let at = (offset - self.start) as usize;
        Ok(Some(&self.buffer[at..at + wanted as usize]))
    }
}
