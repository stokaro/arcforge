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
use super::{StreamFailure, StreamFormat, lzw};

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
    fn lzip_window(&self, declared: u64) -> u64 {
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
            StreamFormat::Xz => self.xz_memory(declared),
            StreamFormat::Lzip => lzma_memory(self.lzip_window(declared), LZIP_LC_LP),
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
    /// Zstandard skippable frames, whose data is not part of the payload.
    pub skipped: u64,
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
    /// The CRC-32 of the whole payload, where one lzip member records it.
    pub crc32: Option<u32>,
    /// The memory decoding the first member takes for its dictionary or
    /// window and its tables, where the headers say, as the decoder's
    /// library allocates it: the declared size, or less where the recorded
    /// payload size is smaller. Later members are checked before an
    /// extraction or a test starts ([`declared_memory`]).
    pub decoder_memory: Option<u64>,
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
    /// Zstandard skippable frames passed over.
    skipped: u64,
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
        }
    }

    fn stopped(&mut self, failure: StreamFailure) -> io::Error {
        self.stop = Some(failure);
        io::Error::other("stream input stopped")
    }

    /// Read more after the buffered bytes; false at the end of the input.
    fn refill(&mut self) -> io::Result<bool> {
        if self.budget.cancel.is_cancelled() {
            return Err(self.stopped(StreamFailure::Cancelled));
        }
        if self.budget.expired() {
            return Err(self.stopped(StreamFailure::limit(self.budget.time_limit)));
        }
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
        if allowed == 0 {
            // One byte past the limit tells a full budget from a longer input.
            let mut probe = [0];
            return match self.inner.read(&mut probe) {
                Ok(0) => Ok(false),
                Ok(_) => Err(self.stopped(StreamFailure::limit(self.budget.input_limit))),
                Err(error) => Err(self.stopped(StreamFailure::Io {
                    detail: error.to_string(),
                })),
            };
        }
        let end = self.end + allowed as usize;
        match self.inner.read(&mut self.buffer[self.end..end]) {
            Ok(0) => Ok(false),
            Ok(count) => {
                self.end += count;
                self.read += count as u64;
                Ok(true)
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(true),
            Err(error) => Err(self.stopped(StreamFailure::Io {
                detail: error.to_string(),
            })),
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
}

impl Output<'_> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), StreamFailure> {
        if bytes.is_empty() {
            return Ok(());
        }
        self.budget
            .cancel
            .check()
            .map_err(|_| StreamFailure::Cancelled)?;
        if self.budget.expired() {
            return Err(StreamFailure::limit(self.budget.time_limit));
        }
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
    };
    let (members, checked) = match format {
        StreamFormat::Gzip => gzip(&mut input, &mut output)?,
        StreamFormat::Zlib => zlib(&mut input, &mut output)?,
        StreamFormat::Bzip2 => bzip2(&mut input, &mut output)?,
        StreamFormat::Xz => xz(&mut input, &mut output)?,
        StreamFormat::LzmaAlone => lzma_alone(&mut input, &mut output)?,
        StreamFormat::Zstd => zstd(&mut input, &mut output)?,
        StreamFormat::Brotli => brotli(&mut input, &mut output)?,
        StreamFormat::Lzip => lzip(&mut input, &mut output)?,
        StreamFormat::Compress => compress(&mut input, &mut output)?,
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
    })
}

/// What follows a complete member: the end, another member, or trailing data.
fn next_member(input: &mut Input<'_>, signature: &[u8]) -> Result<bool, StreamFailure> {
    let offset = input.position;
    let head = input.peek(signature.len())?;
    if head.is_empty() {
        Ok(false)
    } else if head == signature {
        Ok(true)
    } else {
        Err(StreamFailure::TrailingData {
            offset: Some(offset),
        })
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

fn gzip(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(u64, bool), StreamFailure> {
    let mut members = 0;
    loop {
        gzip_header(input)?;
        let mut crc = crc32fast::Hasher::new();
        let mut decoder = flate2::bufread::DeflateDecoder::new(&mut *input);
        let copied = copy_member(&mut decoder, output, &mut |chunk| crc.update(chunk));
        drop(decoder);
        let size = copied.map_err(|error| error.into_failure(input, deflate_error))?;
        let mut trailer = [0; 8];
        input.read_exact_or_truncated(&mut trailer)?;
        if u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]) != crc.finalize() {
            return Err(StreamFailure::CheckMismatch {
                check: "gzip CRC-32",
            });
        }
        if u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]) != size as u32 {
            return Err(StreamFailure::CheckMismatch {
                check: "gzip size (ISIZE)",
            });
        }
        members += 1;
        if !next_member(input, GZIP_SIGNATURE)? {
            return Ok((members, true));
        }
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
    if !input.at_end()? {
        return Err(StreamFailure::TrailingData {
            offset: Some(input.position),
        });
    }
    Ok((1, true))
}

// bzip2 -----------------------------------------------------------------

fn bzip2_error(error: &io::Error) -> StreamFailure {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => StreamFailure::Truncated,
        // libbzip2 reports a block or stream CRC mismatch and invalid data
        // with the same code, so the two cannot be told apart.
        _ => StreamFailure::damaged("the bzip2 data or one of its CRCs is invalid"),
    }
}

fn bzip2(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(u64, bool), StreamFailure> {
    let mut members = 0;
    loop {
        let head = input.peek(4)?;
        if StreamFormat::from_signature(head) != Some(StreamFormat::Bzip2) {
            return Err(
                if members == 0 && head.len() < 4 && b"BZh".starts_with(head) {
                    StreamFailure::Truncated
                } else if members == 0 {
                    StreamFailure::damaged("the file does not start with a bzip2 signature")
                } else {
                    StreamFailure::TrailingData {
                        offset: Some(input.position),
                    }
                },
            );
        }
        let mut decoder = bzip2::bufread::BzDecoder::new(&mut *input);
        let copied = copy_member(&mut decoder, output, &mut |_| {});
        drop(decoder);
        copied.map_err(|error| error.into_failure(input, bzip2_error))?;
        members += 1;
        if !next_member(input, b"BZh")? {
            return Ok((members, true));
        }
    }
}

// XZ --------------------------------------------------------------------

fn xz_error(error: &io::Error) -> StreamFailure {
    let message = error.to_string();
    match error.kind() {
        io::ErrorKind::UnexpectedEof => StreamFailure::Truncated,
        io::ErrorKind::OutOfMemory => StreamFailure::limit("decoder memory"),
        io::ErrorKind::Unsupported => StreamFailure::Unsupported {
            detail: format!("the XZ stream uses a feature this build does not decode: {message}"),
        },
        _ if message.contains("index unpadded size")
            || message.contains("index uncompressed size") =>
        {
            StreamFailure::CheckMismatch { check: "XZ index" }
        }
        _ if message.contains("checksum mismatch") || message.contains("CRC32 mismatch") => {
            StreamFailure::CheckMismatch { check: "XZ check" }
        }
        _ => StreamFailure::damaged(message),
    }
}

/// What stopped an XZ stream: a block whose dictionary needs more memory
/// than the caller allows, named with the amount, or [`xz_error`].
fn xz_failure(
    decoder: &lzma_rust2::XzStream,
    error: &io::Error,
    budget: &DecodeBudget<'_>,
) -> StreamFailure {
    if error.kind() == io::ErrorKind::OutOfMemory
        && let Some(kib) = decoder.memory_usage()
    {
        let needed = budget.xz_memory(u64::from(kib) * 1024);
        return StreamFailure::Memory {
            needed,
            limit: budget.memory.refusal(needed),
        };
    }
    xz_error(error)
}

const XZ_MAGIC: [u8; 6] = [0xfd, b'7', b'z', b'X', b'Z', 0];

/// The check type in an XZ stream header: none, CRC32, CRC64 or SHA-256.
fn xz_check(header: &[u8]) -> Option<u8> {
    (header.len() >= 8 && header[..6] == XZ_MAGIC).then(|| header[7] & 0x0f)
}

/// Decode XZ streams one at a time, so each stream's check type is seen:
/// the data is checked only when every stream has a check. XzStream also
/// compares every index record with the block it describes. Between
/// streams only padding in groups of four zero bytes is accepted.
fn xz(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(u64, bool), StreamFailure> {
    let header = input.peek(12)?;
    if xz_check(header).is_none() {
        return Err(
            if header.len() < 12 && header.starts_with(&XZ_MAGIC[..header.len().min(6)]) {
                StreamFailure::Truncated
            } else {
                StreamFailure::damaged("the file does not start with an XZ stream header")
            },
        );
    }
    // The decoder compares each block's dictionary with this limit before
    // it allocates the block's window. The window grows with the data, so
    // with a recorded size, or an output bound, within what the caller
    // allows no block can take more, whatever its dictionary.
    let budget = output.budget;
    let allowance = budget.memory.allowance();
    let memory = match budget.data_bound(None) {
        Some(size) if grown_window(size).saturating_add(LZMA_STATE) <= allowance => u32::MAX,
        _ => u32::try_from(allowance / 1024).unwrap_or(u32::MAX - 1),
    };
    let mut buffer = vec![0; CHUNK];
    let mut streams = 0_u64;
    let mut checked = true;
    loop {
        let mut decoder = lzma_rust2::XzStream::new_mem_limit(false, memory);
        decoder
            .set_stop_after_stream_header(true)
            .map_err(|error| xz_error(&error))?;
        let mut header_seen = false;
        loop {
            let available = input.available()?;
            let action = if available.is_empty() {
                lzma_rust2::Action::Finish
            } else {
                lzma_rust2::Action::Run
            };
            let result = decoder
                .process(available, &mut buffer, action)
                .map_err(|error| xz_failure(&decoder, &error, &budget))?;
            input.consume(result.bytes_consumed);
            output.write(&buffer[..result.bytes_produced])?;
            if !header_seen && decoder.streams_started() > 0 {
                header_seen = true;
                checked &= decoder.check_type() != Some(lzma_rust2::CheckType::None);
            }
            if result.status == lzma_rust2::Status::StreamEnd {
                break;
            }
            if action == lzma_rust2::Action::Finish
                && result.bytes_consumed == 0
                && result.bytes_produced == 0
            {
                return Err(StreamFailure::Truncated);
            }
        }
        streams += 1;
        let padding = input.position;
        let mut zeros = 0_u64;
        loop {
            let bytes = input.available()?;
            let run = bytes.iter().take_while(|&&byte| byte == 0).count();
            let done = bytes.is_empty() || run < bytes.len();
            input.consume(run);
            zeros += run as u64;
            if done {
                break;
            }
        }
        let next = input.peek(XZ_MAGIC.len())?;
        if next.is_empty() && zeros.is_multiple_of(4) {
            return Ok((streams, checked));
        }
        if !zeros.is_multiple_of(4) {
            return Err(StreamFailure::TrailingData {
                offset: Some(padding),
            });
        }
        if next == XZ_MAGIC {
            continue;
        }
        if next.len() < XZ_MAGIC.len() && XZ_MAGIC.starts_with(next) {
            return Err(StreamFailure::Truncated);
        }
        return Err(StreamFailure::TrailingData {
            offset: Some(input.position),
        });
    }
}

// LZMA (.lzma) -----------------------------------------------------------

fn lzma_error(error: &io::Error) -> StreamFailure {
    match error.kind() {
        io::ErrorKind::UnexpectedEof => StreamFailure::Truncated,
        io::ErrorKind::OutOfMemory => StreamFailure::limit("decoder memory"),
        io::ErrorKind::Unsupported => StreamFailure::Unsupported {
            detail: error.to_string(),
        },
        _ => StreamFailure::damaged(format!("the LZMA data is invalid: {error}")),
    }
}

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

fn lzma_alone(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
) -> Result<(u64, bool), StreamFailure> {
    let header = input.peek(13)?;
    let (properties, dictionary, size) = lzma_header(header).ok_or_else(|| {
        if header.len() < 13 {
            StreamFailure::Truncated
        } else {
            StreamFailure::damaged("the file does not start with an LZMA header")
        }
    })?;
    // The decoder grows its window with the data, so a declared size
    // bounds it.
    output.budget.take(output.budget.lzma_alone_memory(
        u64::from(dictionary),
        size,
        lzma_lc_lp(properties),
    ))?;
    let mut decoder = lzma_rust2::LzmaReader::new_mem_limit(&mut *input, u32::MAX, None)
        .map_err(|error| lzma_error(&error))?;
    // At a declared size, require the range coder's finished state, as
    // liblzma does, and accept an end marker after the last byte.
    decoder.set_relaxed_end_condition(false);
    let copied = copy_member(&mut decoder, output, &mut |_| {});
    let (_, unused) = decoder.into_parts();
    let unused = unused.to_vec();
    input.unread(&unused);
    let written = copied.map_err(|error| error.into_failure(input, lzma_error))?;
    if size.is_some_and(|size| size != written) {
        return Err(StreamFailure::CheckMismatch {
            check: "LZMA declared size",
        });
    }
    if !input.at_end()? {
        return Err(StreamFailure::TrailingData {
            offset: Some(input.position),
        });
    }
    Ok((1, false))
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

fn lzip(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(u64, bool), StreamFailure> {
    let mut members = 0;
    loop {
        let start = input.position;
        let header = input.peek(6)?;
        let dictionary = match lzip_dictionary(header) {
            Some(dictionary) => dictionary,
            None if members == 0 => {
                return Err(
                    if header.len() < 6
                        && header.starts_with(&LZIP_SIGNATURE[..header.len().min(4)])
                    {
                        StreamFailure::Truncated
                    } else if header.len() >= 5 && header[..4] == *LZIP_SIGNATURE && header[4] != 1
                    {
                        StreamFailure::Unsupported {
                            detail: format!(
                                "lzip version {}; only version 1 is defined",
                                header[4]
                            ),
                        }
                    } else {
                        StreamFailure::damaged("the file does not start with a valid lzip header")
                    },
                );
            }
            None => {
                return Err(StreamFailure::TrailingData {
                    offset: Some(start),
                });
            }
        };
        // A member holds no more than the payload, so a dictionary larger
        // than that is cut to it, and the window never grows past it.
        let window = output.budget.lzip_window(u64::from(dictionary));
        output.budget.take(lzma_memory(window, LZIP_LC_LP))?;
        let window = u32::try_from(window).unwrap_or(dictionary).min(dictionary);
        input.consume(6);
        let mut crc = crc32fast::Hasher::new();
        // lzip fixes lc 3, lp 0 and pb 2, and always writes an end marker.
        let mut decoder = lzma_rust2::LzmaReader::new(&mut *input, u64::MAX, 3, 0, 2, window, None)
            .map_err(|error| lzma_error(&error))?;
        let copied = copy_member(&mut decoder, output, &mut |chunk| crc.update(chunk));
        let (_, unused) = decoder.into_parts();
        let unused = unused.to_vec();
        input.unread(&unused);
        let size = copied.map_err(|error| error.into_failure(input, lzma_error))?;
        let mut trailer = [0; 20];
        input.read_exact_or_truncated(&mut trailer)?;
        if u32::from_le_bytes(trailer[..4].try_into().unwrap_or_default()) != crc.finalize() {
            return Err(StreamFailure::CheckMismatch {
                check: "lzip CRC-32",
            });
        }
        if u64::from_le_bytes(trailer[4..12].try_into().unwrap_or_default()) != size {
            return Err(StreamFailure::CheckMismatch {
                check: "lzip data size",
            });
        }
        if u64::from_le_bytes(trailer[12..20].try_into().unwrap_or_default())
            != input.position - start
        {
            return Err(StreamFailure::CheckMismatch {
                check: "lzip member size",
            });
        }
        members += 1;
        if !next_member(input, LZIP_SIGNATURE)? {
            return Ok((members, true));
        }
    }
}

// Zstandard -------------------------------------------------------------

const ZSTD_MAGIC: u32 = 0xfd2f_b528;

fn zstd_error(error: &ruzstd::decoding::errors::FrameDecoderError) -> StreamFailure {
    use ruzstd::decoding::errors::FrameDecoderError as E;
    let message = error.to_string();
    match error {
        E::DictNotProvided { dict_id } => StreamFailure::NeedsDictionary { id: Some(*dict_id) },
        E::WindowSizeTooBig { .. } => StreamFailure::limit("decoder memory"),
        _ if ends_early(error) => StreamFailure::Truncated,
        _ if message.contains("failed to fill whole buffer")
            || message.contains("UnexpectedEof")
            || message.contains("unexpected end") =>
        {
            StreamFailure::Truncated
        }
        _ => StreamFailure::damaged(message),
    }
}

/// Whether the input ending early is among an error's causes.
fn ends_early(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(current) = cause {
        if current
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::UnexpectedEof)
        {
            return true;
        }
        cause = current.source();
    }
    false
}

fn zstd_read_error(error: &io::Error) -> StreamFailure {
    let message = error.to_string();
    if error.kind() == io::ErrorKind::UnexpectedEof
        || message.contains("failed to fill whole buffer")
    {
        StreamFailure::Truncated
    } else {
        StreamFailure::damaged(message)
    }
}

/// What a Zstandard frame header declares (RFC 8878 3.1.1.1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ZstdFrame {
    /// The header's length, from the magic number to the content size.
    pub length: usize,
    /// The window the decoder keeps: the window descriptor's, or the
    /// content size in a single-segment frame.
    pub window: u64,
    pub content_size: Option<u64>,
    pub single_segment: bool,
}

impl ZstdFrame {
    /// The longest frame header: magic, descriptor, window, a 4-byte
    /// dictionary ID and an 8-byte content size.
    const MAX_LENGTH: usize = 18;

    /// The header that starts `bytes`, or `None` when they end before it
    /// does or it is not a frame header.
    pub(super) fn parse(bytes: &[u8]) -> Option<Self> {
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
pub(super) fn zstd_memory(window: u64) -> u64 {
    let reserved = zstd_capacity(0, window.saturating_add(1));
    let most = window.saturating_add(ZSTD_OVERRUN);
    let buffer = if most < reserved {
        reserved
    } else {
        reserved.saturating_add(zstd_capacity(reserved, most.saturating_add(1)))
    };
    buffer.saturating_add(ZSTD_TABLES)
}

/// A decoder started on the frame at the input, after checking the memory
/// its window takes. A frame that records a content size smaller than its
/// window is read as a single segment, with the content size as its
/// window, since a frame holds no more than its content. Equivalent for
/// every frame that keeps to its content size; one that does not fails
/// either way.
///
/// The decoder is new for each frame, so an earlier frame's buffer is
/// freed first. It is reset on a copy of the header before the reset that
/// starts the frame: ruzstd then reserves the whole window at once, where
/// a first reset would grow it by doubling, holding the old and the new
/// buffer while it copies.
fn zstd_start(
    input: &mut Input<'_>,
    budget: &DecodeBudget<'_>,
) -> Result<ruzstd::decoding::FrameDecoder, StreamFailure> {
    let mut decoder = ruzstd::decoding::FrameDecoder::new();
    let frame = ZstdFrame::parse(input.peek(ZstdFrame::MAX_LENGTH)?);
    let reset = match frame {
        Some(frame) => {
            budget.take(frame.memory())?;
            decoder.set_max_window_size(frame.window_kept());
            let rewrite =
                !frame.single_segment && frame.content_size.is_some_and(|size| size < frame.window);
            let mut header = input.peek(frame.length)?.to_vec();
            if rewrite {
                header[4] |= 0x20;
                header.remove(5);
            }
            decoder.reset(header.as_slice()).and_then(|()| {
                if rewrite {
                    input.consume(frame.length);
                    decoder.reset(header.as_slice())
                } else {
                    decoder.reset(&mut *input)
                }
            })
        }
        // A header cut short or malformed: the decoder says why, under
        // the allowance.
        None => {
            decoder.set_max_window_size(budget.memory.allowance());
            decoder.reset(&mut *input)
        }
    };
    reset
        .map(|()| decoder)
        .map_err(|error| input.take_stop().unwrap_or_else(|| zstd_error(&error)))
}

fn zstd(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(u64, bool), StreamFailure> {
    let mut frames = 0;
    let mut checked = true;
    let mut first = true;
    loop {
        let offset = input.position;
        let head = input.peek(4)?.to_vec();
        if head.is_empty() && !first {
            return Ok((frames, checked && frames > 0));
        }
        let magic =
            (head.len() == 4).then(|| u32::from_le_bytes([head[0], head[1], head[2], head[3]]));
        match magic {
            Some(ZSTD_MAGIC) => {}
            Some(0x184d_2a50..=0x184d_2a5f) => {
                let mut header = [0; 8];
                input.read_exact_or_truncated(&mut header)?;
                let mut remaining = u64::from(u32::from_le_bytes([
                    header[4], header[5], header[6], header[7],
                ]));
                while remaining > 0 {
                    let available = input.available()?;
                    if available.is_empty() {
                        return Err(StreamFailure::Truncated);
                    }
                    let take = available.len().min(remaining as usize);
                    input.consume(take);
                    remaining -= take as u64;
                }
                input.skipped += 1;
                first = false;
                continue;
            }
            _ if first => {
                return Err(if head.len() < 4 && !head.is_empty() {
                    StreamFailure::Truncated
                } else {
                    StreamFailure::damaged("the file does not start with a Zstandard frame")
                });
            }
            _ => {
                return Err(StreamFailure::TrailingData {
                    offset: Some(offset),
                });
            }
        }
        first = false;
        // The frame header descriptor says whether the frame records its
        // content size; ruzstd reports an absent size as zero.
        let declares_size = input
            .peek(5)?
            .get(4)
            .is_some_and(|&descriptor| descriptor >> 6 != 0 || descriptor & 0x20 != 0);
        let frame_start = output.written;
        let mut decoder = zstd_start(input, &output.budget)?;
        let mut chunk = vec![0; CHUNK];
        loop {
            if !decoder.is_finished()
                && let Err(error) = decoder.decode_blocks(
                    &mut *input,
                    ruzstd::decoding::BlockDecodingStrategy::UptoBytes(CHUNK),
                )
            {
                return Err(input.take_stop().unwrap_or_else(|| zstd_error(&error)));
            }
            loop {
                let count = decoder.read(&mut chunk).map_err(|error| {
                    input.take_stop().unwrap_or_else(|| zstd_read_error(&error))
                })?;
                if count == 0 {
                    break;
                }
                output.write(&chunk[..count])?;
            }
            if decoder.is_finished() && decoder.can_collect() == 0 {
                break;
            }
        }
        match (
            decoder.get_checksum_from_data(),
            decoder.get_calculated_checksum(),
        ) {
            (Some(stored), Some(calculated)) if stored != calculated => {
                return Err(StreamFailure::CheckMismatch {
                    check: "Zstandard content checksum",
                });
            }
            (Some(_), _) => {}
            (None, _) => checked = false,
        }
        if declares_size && output.written - frame_start != decoder.content_size() {
            return Err(StreamFailure::CheckMismatch {
                check: "Zstandard frame content size",
            });
        }
        frames += 1;
    }
}

// Brotli ----------------------------------------------------------------

fn brotli(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(u64, bool), StreamFailure> {
    use brotli::{BrotliDecompressStream, BrotliResult, BrotliState, HeapAlloc, HuffmanCode};

    // A strict state refuses the large-window extension, so the window is
    // at most 16 MiB.
    let mut state = BrotliState::new_strict(
        HeapAlloc::<u8>::default(),
        HeapAlloc::<u32>::default(),
        HeapAlloc::<HuffmanCode>::default(),
    );
    let mut buffer = vec![0; CHUNK];
    let mut total_out = 0;
    loop {
        let available = input.available()?;
        let ended = available.is_empty();
        let mut available_in = available.len();
        let mut input_offset = 0;
        let mut available_out = buffer.len();
        let mut output_offset = 0;
        let result = BrotliDecompressStream(
            &mut available_in,
            &mut input_offset,
            available,
            &mut available_out,
            &mut output_offset,
            &mut buffer,
            &mut total_out,
            &mut state,
        );
        input.consume(input_offset);
        output.write(&buffer[..output_offset])?;
        match result {
            BrotliResult::ResultSuccess => {
                return if input.at_end()? {
                    Ok((1, false))
                } else {
                    Err(StreamFailure::TrailingData {
                        offset: Some(input.position),
                    })
                };
            }
            BrotliResult::NeedsMoreOutput => {}
            BrotliResult::NeedsMoreInput if ended => return Err(StreamFailure::Truncated),
            BrotliResult::NeedsMoreInput => {}
            BrotliResult::ResultFailure => {
                return Err(StreamFailure::damaged(format!(
                    "the Brotli data is invalid ({:?})",
                    state.error_code
                )));
            }
        }
    }
}

// Unix compress -----------------------------------------------------------

fn compress(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(u64, bool), StreamFailure> {
    lzw::decode(input, &mut |bytes| output.write(bytes)).map_err(|failure| match failure {
        lzw::Failure::Stop(failure) => failure,
        lzw::Failure::Read(error) => input.failure(&error),
    })?;
    Ok((1, false))
}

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
    let io = |error: io::Error| StreamFailure::Io {
        detail: error.to_string(),
    };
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
        crc32: None,
        decoder_memory: None,
        header: StreamHeader::default(),
    };
    let mut head = Vec::new();
    (&mut *file).take(18).read_to_end(&mut head).map_err(io)?;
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
            let index = xz_walk(file, length, budget, MAX_TRAILERS, false)?;
            facts.size = index.as_ref().map(|walk| walk.size);
            facts.header.xz_blocks = index.as_ref().map(|walk| walk.blocks);
            facts.decoder_memory = facts
                .header
                .dictionary
                .map(|dictionary| whole(facts.size).xz_memory(xz_block_memory(dictionary)));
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
            }
            facts.decoder_memory = facts
                .window_bytes
                .map(|dictionary| whole(facts.size).memory_for(StreamFormat::Lzip, dictionary));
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
        StreamFormat::Brotli => {
            facts.window_bytes = head.first().map(|&byte| brotli_window(byte));
        }
        StreamFormat::Compress => {
            facts.window_bytes = head.get(2).map(|flags| 1_u64 << (flags & 0x1f));
        }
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
    if file.read_exact(&mut size).is_err() || size[0] == 0 {
        // A zero byte starts the index: the stream has no block.
        return Ok(None);
    }
    let mut header = vec![0; (usize::from(size[0]) + 1) * 4 - 1];
    if file.read_exact(&mut header).is_err() {
        return Ok(None);
    }
    Ok(parse_xz_block_header(&header))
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
    /// The largest dictionary a member declares.
    dictionary: u32,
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
    let mut largest = 0_u32;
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
        if read.is_err() {
            return Ok(None);
        }
        let member_size = u64::from_le_bytes(trailer[12..20].try_into().unwrap_or_default());
        if member_size < 26 || member_size > end {
            return Ok(None);
        }
        let start = end - member_size;
        let mut header = [0; 6];
        if file
            .seek(SeekFrom::Start(start))
            .and_then(|_| file.read_exact(&mut header))
            .is_err()
        {
            return Ok(None);
        }
        let Some(dictionary) = lzip_dictionary(&header) else {
            return Ok(None);
        };
        largest = largest.max(dictionary);
        let Some(total) = size.checked_add(u64::from_le_bytes(
            trailer[4..12].try_into().unwrap_or_default(),
        )) else {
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
        dictionary: largest,
    }))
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
    Ok(file
        .seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_exact(buffer))
        .is_ok())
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
/// valid. `each` gets every block's padded size, in order.
fn xz_index_totals(index: &[u8], each: &mut dyn FnMut(u64)) -> Option<(u64, u64, u64)> {
    let (body, crc) = index.split_at(index.len().checked_sub(4)?);
    if index.first() != Some(&0)
        || u32::from_le_bytes(crc.try_into().ok()?) != crc32fast::hash(body)
    {
        return None;
    }
    let (records, mut at) = xz_integer(&body[1..])?;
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
        each(padded);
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
    /// The most memory a block's LZMA2 dictionary takes
    /// ([`xz_block_memory`]), when the block headers were read.
    block_memory: Option<u64>,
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
    headers: bool,
) -> Result<Option<XzWalk>, StreamFailure> {
    if !length.is_multiple_of(4) {
        return Ok(None);
    }
    let mut end = length;
    let mut size = 0_u64;
    let mut records = 0_u64;
    let mut streams = 0_u64;
    let mut reads = 0_u64;
    let mut block_memory = 0_u64;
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
        let Some((uncompressed, blocks, count)) = xz_index_totals(&index, &mut |_| {}) else {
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
        if headers {
            let mut offset = start + 12;
            let mut padded = Vec::new();
            xz_index_totals(&index, &mut |size| padded.push(size));
            for size in padded {
                let Some(memory) = xz_block_header_memory(file, offset, &mut reads, budget)? else {
                    return Ok(None);
                };
                block_memory = block_memory.max(memory);
                offset += size;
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
        block_memory: headers.then_some(block_memory),
    }))
}

/// What the LZMA2 dictionary of the XZ block at `offset` takes
/// ([`xz_block_memory`]), from its header. `None` when the header cannot
/// be read whole or names no dictionary.
fn xz_block_header_memory(
    file: &mut (impl Read + Seek),
    offset: u64,
    reads: &mut u64,
    budget: &DecodeBudget<'_>,
) -> Result<Option<u64>, StreamFailure> {
    let mut size = [0];
    if !read_fact_bytes(file, offset, &mut size, reads, budget)? || size[0] == 0 {
        return Ok(None);
    }
    let mut header = vec![0; (usize::from(size[0]) + 1) * 4 - 1];
    if !read_fact_bytes(file, offset + 1, &mut header, reads, budget)? {
        return Ok(None);
    }
    Ok(parse_xz_block_header(&header)
        .and_then(|block| block.dictionary)
        .map(xz_block_memory))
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
/// each lzip member's dictionary, XZ block's dictionary
/// ([`xz_block_memory`]) or Zstandard frame ([`zstd_memory`]) declares,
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
) -> Result<Option<u64>, StreamFailure> {
    let io = |error: io::Error| StreamFailure::Io {
        detail: error.to_string(),
    };
    let mut file = MemoryProbe { file, bytes_read };
    let length = file.seek(SeekFrom::End(0)).map_err(io)?;
    let declared = match format {
        StreamFormat::Lzip => lzip_members(&mut file, length, budget, u64::MAX)?
            .map(|walk| u64::from(walk.dictionary)),
        StreamFormat::Xz => {
            xz_walk(&mut file, length, budget, u64::MAX, true)?.and_then(|walk| walk.block_memory)
        }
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
    let mut reader = FactReader {
        file,
        length,
        budget,
        reads: 0,
        buffer: Vec::new(),
        start: 0,
    };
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

impl<F: Read + Seek> FactReader<'_, F> {
    const READ: u64 = 4096;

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
