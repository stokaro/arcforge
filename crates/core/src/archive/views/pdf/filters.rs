//! The filters of PDF streams that pack any data (ISO 32000-1, 7.4). Each
//! gives its data as it is read, in constant memory. Data that ends before
//! its filter says so is an error, never a shorter file.

use std::io::{self, Read};
use std::time::{Duration, Instant};

use flate2::{Decompress, FlushDecompress, Status};

use super::crypt::{Cipher, Decrypted, FileKey, Method};
use super::syntax::{Dict, Value, is_space};
use crate::archive::provider::BudgetReader;
use crate::archive::{ArchiveError, CancellationToken};

/// What a filter reads at once.
const ROOM: usize = 32 * 1024;
/// What the tables of a filter take at most, with its buffers.
const FILTER_MEMORY: u64 = 128 * 1024;
/// No program needs more filters on one stream.
pub(super) const MOST_FILTERS: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Filter {
    Flate(Option<Predictor>),
    Lzw {
        /// Codes grow one entry early, as is usual.
        early: bool,
        predictor: Option<Predictor>,
    },
    Ascii85,
    AsciiHex,
    RunLength,
}

impl Filter {
    fn predictor(&self) -> Option<&Predictor> {
        match self {
            Self::Flate(predictor) | Self::Lzw { predictor, .. } => predictor.as_ref(),
            _ => None,
        }
    }

    pub fn memory(&self) -> u64 {
        let rows = self
            .predictor()
            .map_or(0, |predictor| 2 * predictor.row as u64);
        FILTER_MEMORY + rows
    }

    /// The name of the filter in the list of ArcForge.
    pub fn codec(&self) -> &'static str {
        match self {
            Self::Flate(_) => "deflate",
            Self::Lzw { .. } => "lzw",
            Self::Ascii85 => "ascii85",
            Self::AsciiHex => "ascii-hex",
            Self::RunLength => "run-length",
        }
    }
}

/// How the bytes of a row were changed so that they pack better.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Predictor {
    /// The first byte of each row says how it was changed, as in PNG.
    /// Otherwise each sample is a difference, as in TIFF.
    png: bool,
    colors: usize,
    bits: usize,
    /// The bytes of a row.
    row: usize,
}

impl Predictor {
    /// The predictor in the parameters of a filter, which are no references.
    fn read(parameters: Option<&Dict>) -> Result<Option<Self>, ArchiveError> {
        let Some(parameters) = parameters else {
            return Ok(None);
        };
        let number = |key, default| {
            let value = parameters.get(key).and_then(Value::integer);
            value.unwrap_or(default)
        };
        let png = match number("Predictor", 1) {
            2 => false,
            10..=15 => true,
            1 => return Ok(None),
            _ => return Err(damaged("a PDF stream has an unknown predictor")),
        };
        let sizes = || {
            let colors = usize::try_from(number("Colors", 1)).ok()?;
            let bits = usize::try_from(number("BitsPerComponent", 8)).ok()?;
            let columns = usize::try_from(number("Columns", 1)).ok()?;
            let row = colors.checked_mul(bits)?.checked_mul(columns)?;
            (colors > 0 && columns > 0 && matches!(bits, 1 | 2 | 4 | 8 | 16)).then_some(Self {
                png,
                colors,
                bits,
                row: row.div_ceil(8),
            })
        };
        sizes()
            .map(Some)
            .ok_or_else(|| damaged("the predictor of a PDF stream has rows of a wrong size"))
    }
}

fn damaged(reason: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(reason.into())
}

fn broken(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.into())
}

/// The filter that `name` stands for. `None` for one that only images have,
/// or that ArcForge does not know.
pub(super) fn filter(
    name: &[u8],
    parameters: Option<&Dict>,
) -> Result<Option<Filter>, ArchiveError> {
    Ok(Some(match name {
        b"FlateDecode" | b"Fl" => Filter::Flate(Predictor::read(parameters)?),
        b"LZWDecode" | b"LZW" => Filter::Lzw {
            early: parameters
                .and_then(|parameters| parameters.get("EarlyChange"))
                .and_then(Value::integer)
                != Some(0),
            predictor: Predictor::read(parameters)?,
        },
        b"ASCII85Decode" | b"A85" => Filter::Ascii85,
        b"ASCIIHexDecode" | b"AHx" => Filter::AsciiHex,
        b"RunLengthDecode" | b"RL" => Filter::RunLength,
        _ => return Ok(None),
    }))
}

/// Where the data of a stream is, and what gives its content.
#[derive(Clone, Debug)]
pub(super) struct Packed {
    pub at: u64,
    pub length: u64,
    /// The end mark is where the document says that the data ends.
    pub whole: bool,
    pub cipher: Option<Cipher>,
    pub filters: Vec<Filter>,
}

impl Packed {
    /// The memory that reading it takes.
    pub fn memory(&self) -> u64 {
        let buffers = 2 * ROOM as u64;
        self.filters
            .iter()
            .fold(buffers, |sum, filter| sum.saturating_add(filter.memory()))
    }

    pub fn is_encrypted(&self) -> bool {
        self.cipher
            .is_some_and(|cipher| cipher.method != Method::Identity)
    }

    /// Whether the content is the bytes of the file as they are.
    pub fn is_stored(&self) -> bool {
        self.filters.is_empty() && !self.is_encrypted()
    }

    /// Read the content. `key` is there when it is encrypted.
    pub fn open<'a>(
        &self,
        key: Option<&FileKey>,
        reader: &'a mut BudgetReader,
    ) -> Result<Box<dyn Read + 'a>, ArchiveError> {
        let watch = Watch::new(reader);
        let mut data: Box<dyn Read + 'a> = Box::new(Extent {
            reader,
            at: self.at,
            left: self.length,
        });
        if let Some(cipher) = self.cipher.filter(|_| self.is_encrypted()) {
            let key = key.ok_or(ArchiveError::PasswordRequired { entry_id: None })?;
            data = Box::new(Decrypted::new(cipher, key, data)?);
        }
        for filter in &self.filters {
            let input = Input::new(data, watch.clone());
            data = match filter {
                Filter::Flate(_) => Box::new(Inflate::new(input)),
                Filter::Lzw { early, .. } => Box::new(Lzw::new(input, *early, self.whole)),
                Filter::Ascii85 => Box::new(Ascii85 {
                    input,
                    held: [0; 4],
                    left: 0,
                    ended: false,
                    whole: self.whole,
                    failed: None,
                }),
                Filter::AsciiHex => Box::new(AsciiHex {
                    input,
                    ended: false,
                    whole: self.whole,
                    failed: None,
                }),
                Filter::RunLength => Box::new(RunLength {
                    input,
                    run: Run::None,
                    ended: false,
                    whole: self.whole,
                }),
            };
            if let Some(predictor) = filter.predictor() {
                data = Box::new(Rows::new(data, predictor.clone(), watch.clone())?);
            }
        }
        Ok(data)
    }
}

/// Whether the work goes on. Each filter looks for itself, because one can
/// read much and give nothing.
#[derive(Clone)]
struct Watch {
    cancel: CancellationToken,
    /// When it started and how long it may take.
    time: (Instant, Duration),
}

impl Watch {
    fn new(reader: &BudgetReader) -> Self {
        Self {
            cancel: reader.cancellation(),
            time: (Instant::now(), reader.remaining_time()),
        }
    }

    fn check(&self) -> io::Result<()> {
        self.cancel.check().map_err(io::Error::other)?;
        let (started, most) = self.time;
        if started.elapsed() >= most {
            return Err(io::Error::other(ArchiveError::LimitExceeded(
                "operation time budget".into(),
            )));
        }
        Ok(())
    }
}

/// A part of the file.
struct Extent<'a> {
    reader: &'a mut BudgetReader,
    at: u64,
    left: u64,
}

impl Read for Extent<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        use std::io::{Seek, SeekFrom};
        let count = output
            .len()
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        if count == 0 {
            return Ok(0);
        }
        self.reader.seek(SeekFrom::Start(self.at))?;
        let count = self.reader.read(&mut output[..count])?;
        if count == 0 {
            return Err(broken("the PDF ends inside a stream"));
        }
        self.at += count as u64;
        self.left -= count as u64;
        Ok(count)
    }
}

/// Bytes that a filter reads.
struct Input<'a> {
    data: Box<dyn Read + 'a>,
    buffer: Vec<u8>,
    start: usize,
    end: usize,
    ended: bool,
    watch: Watch,
}

impl<'a> Input<'a> {
    fn new(data: Box<dyn Read + 'a>, watch: Watch) -> Self {
        Self {
            data,
            buffer: vec![0; ROOM],
            start: 0,
            end: 0,
            ended: false,
            watch,
        }
    }

    /// The next bytes, none only at the end.
    fn bytes(&mut self) -> io::Result<&[u8]> {
        while self.start == self.end && !self.ended {
            self.watch.check()?;
            match self.data.read(&mut self.buffer) {
                Ok(count) => {
                    (self.start, self.end) = (0, count);
                    self.ended = count == 0;
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(&self.buffer[self.start..self.end])
    }

    fn next(&mut self) -> io::Result<Option<u8>> {
        let byte = self.bytes()?.first().copied();
        self.start += usize::from(byte.is_some());
        Ok(byte)
    }

    /// The next byte that is no white space.
    fn next_letter(&mut self) -> io::Result<Option<u8>> {
        loop {
            match self.next()? {
                Some(byte) if is_space(byte) => {}
                byte => return Ok(byte),
            }
        }
    }
}

/// The checksum at the end of zlib data.
struct Adler {
    a: u32,
    b: u32,
}

impl Adler {
    fn update(&mut self, bytes: &[u8]) {
        // The largest count after which the sums still fit.
        for bytes in bytes.chunks(5552) {
            for &byte in bytes {
                self.a += u32::from(byte);
                self.b += self.a;
            }
            self.a %= 65_521;
            self.b %= 65_521;
        }
    }
}

struct Inflate<'a> {
    input: Input<'a>,
    engine: Decompress,
    started: bool,
    ended: bool,
    /// `None` for data without the frame of zlib.
    adler: Option<Adler>,
}

impl<'a> Inflate<'a> {
    fn new(input: Input<'a>) -> Self {
        Self {
            input,
            engine: Decompress::new(false),
            started: false,
            ended: false,
            adler: None,
        }
    }

    /// Read the two bytes in front of the data. Some programs leave them
    /// out, and some put the end of the line before them into the data.
    fn start(&mut self) -> io::Result<()> {
        self.started = true;
        let bytes = self.input.bytes()?;
        let spaces = bytes
            .iter()
            .take_while(|&&byte| byte == b'\r' || byte == b'\n')
            .count();
        let bytes = &bytes[spaces..];
        if let [first, ..] = bytes
            && let second = bytes.get(1).copied()
            && first & 0x0f == 8
            && first >> 4 <= 7
            && second.is_none_or(|second| {
                (u16::from(*first) << 8 | u16::from(second)).is_multiple_of(31)
            })
        {
            self.input.start += spaces + 1;
            let Some(second) = self.input.next()? else {
                return Err(ends_early("Flate"));
            };
            if second & 0x20 != 0 {
                return Err(broken(
                    "a PDF stream needs a dictionary that it does not name",
                ));
            }
            self.adler = Some(Adler { a: 1, b: 0 });
        }
        Ok(())
    }

    /// Compare the checksum after the data. Many programs count the bytes
    /// of a stream wrong by a few, so a checksum that is cut off is no
    /// damage: the data before it says itself that it is whole. What is there
    /// of it has to match.
    fn finish(&mut self) -> io::Result<()> {
        self.ended = true;
        let Some(adler) = self.adler.take() else {
            return Ok(());
        };
        let mut stated = Vec::with_capacity(4);
        while stated.len() < 4
            && let Some(byte) = self.input.next()?
        {
            stated.push(byte);
        }
        if stated.len() < 4 {
            // The end of a line can be in the place of the rest.
            while matches!(stated.last(), Some(b'\r' | b'\n')) {
                stated.pop();
            }
        }
        if !(adler.b << 16 | adler.a).to_be_bytes().starts_with(&stated) {
            return Err(broken("a PDF stream does not match its Adler-32 checksum"));
        }
        Ok(())
    }
}

/// Give the `count` bytes that came before `error`, and the error with the
/// next read.
fn after(count: usize, error: io::Error, failed: &mut Option<io::Error>) -> io::Result<usize> {
    if count == 0 {
        return Err(error);
    }
    *failed = Some(error);
    Ok(count)
}

fn ends_early(filter: &str) -> io::Error {
    broken(format!("the {filter} data of a PDF stream ends too early"))
}

impl Read for Inflate<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        if !self.started {
            self.start()?;
        }
        while !self.ended {
            let before = (self.engine.total_in(), self.engine.total_out());
            let input = self.input.bytes()?;
            let at_end = input.is_empty();
            let status = self
                .engine
                .decompress(input, output, FlushDecompress::None)
                .map_err(|_| broken("the Flate data of a PDF stream is damaged"))?;
            self.input.start += (self.engine.total_in() - before.0) as usize;
            let count = (self.engine.total_out() - before.1) as usize;
            if let Some(adler) = &mut self.adler {
                adler.update(&output[..count]);
            }
            if status == Status::StreamEnd {
                self.finish()?;
            }
            if count > 0 {
                return Ok(count);
            }
            if at_end && !self.ended {
                return Err(ends_early("Flate"));
            }
        }
        Ok(0)
    }
}

/// The LZW of TIFF and PDF: codes of 9 to 12 bits, the first bit first.
struct Lzw<'a> {
    input: Input<'a>,
    early: usize,
    whole: bool,
    bits: u32,
    held: u32,
    /// For each code from 258 on, the code before it and its last byte.
    table: Vec<(u16, u8)>,
    previous: Option<(u16, u8)>,
    /// The bytes of the last code that are not yet given, the last first.
    ready: Vec<u8>,
    ended: bool,
    failed: Option<io::Error>,
}

const LZW_CLEAR: u16 = 256;
const LZW_END: u16 = 257;
const LZW_FIRST: usize = 258;
const LZW_CODES: usize = 4096;

impl<'a> Lzw<'a> {
    fn new(input: Input<'a>, early: bool, whole: bool) -> Self {
        Self {
            input,
            early: usize::from(early),
            whole,
            bits: 0,
            held: 0,
            table: Vec::with_capacity(LZW_CODES - LZW_FIRST),
            previous: None,
            ready: Vec::with_capacity(LZW_CODES),
            ended: false,
            failed: None,
        }
    }

    fn code(&mut self) -> io::Result<Option<u16>> {
        let next = LZW_FIRST + self.table.len() + self.early;
        let width = match next {
            0..512 => 9,
            512..1024 => 10,
            1024..2048 => 11,
            _ => 12,
        };
        while self.bits < width {
            let Some(byte) = self.input.next()? else {
                return Ok(None);
            };
            self.held = self.held << 8 | u32::from(byte);
            self.bits += 8;
        }
        self.bits -= width;
        Ok(Some((self.held >> self.bits & ((1 << width) - 1)) as u16))
    }

    /// Put the bytes of `code` into `ready` and give its first byte.
    fn expand(&mut self, mut code: u16) -> Option<u8> {
        while usize::from(code) >= LZW_FIRST {
            let (before, last) = *self.table.get(usize::from(code) - LZW_FIRST)?;
            self.ready.push(last);
            code = before;
        }
        let first = u8::try_from(code).ok()?;
        self.ready.push(first);
        Some(first)
    }

    fn step(&mut self) -> io::Result<()> {
        let code = match self.code()? {
            Some(LZW_END) => {
                self.ended = true;
                return Ok(());
            }
            // The end mark is missing, and the stream has the length that
            // the document gives it.
            None if self.whole => {
                self.ended = true;
                return Ok(());
            }
            None => return Err(ends_early("LZW")),
            Some(LZW_CLEAR) => {
                self.table.clear();
                self.previous = None;
                return Ok(());
            }
            Some(code) => code,
        };
        let wrong = || broken("the LZW data of a PDF stream is damaged");
        let first = match self.previous {
            // The code that this step makes: the previous one and its own
            // first byte again.
            Some((previous, first)) if usize::from(code) == LZW_FIRST + self.table.len() => {
                self.ready.push(first);
                self.expand(previous).ok_or_else(wrong)?
            }
            _ => self.expand(code).ok_or_else(wrong)?,
        };
        if let Some((previous, _)) = self.previous
            && LZW_FIRST + self.table.len() < LZW_CODES
        {
            self.table.push((previous, first));
        }
        self.previous = Some((code, first));
        Ok(())
    }
}

impl Read for Lzw<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if let Some(error) = self.failed.take() {
            return Err(error);
        }
        let mut count = 0;
        while count < output.len() {
            if self.ready.is_empty() {
                if self.ended {
                    break;
                }
                if let Err(error) = self.step() {
                    self.ready.clear();
                    return after(count, error, &mut self.failed);
                }
                continue;
            }
            while count < output.len()
                && let Some(byte) = self.ready.pop()
            {
                output[count] = byte;
                count += 1;
            }
        }
        Ok(count)
    }
}

struct Ascii85<'a> {
    input: Input<'a>,
    /// Bytes not yet given, the last first.
    held: [u8; 4],
    left: usize,
    ended: bool,
    whole: bool,
    failed: Option<io::Error>,
}

impl Ascii85<'_> {
    fn group(&mut self) -> io::Result<()> {
        let mut value = 0_u64;
        let mut digits = 0;
        while digits < 5 {
            match self.input.next_letter()? {
                Some(b'z') if digits == 0 => {
                    (self.held, self.left) = ([0; 4], 4);
                    return Ok(());
                }
                Some(byte @ b'!'..=b'u') => {
                    value = value * 85 + u64::from(byte - b'!');
                    digits += 1;
                }
                Some(b'~') => {
                    // The mark has two characters. The second one is lost
                    // when the data ends after the first.
                    match self.input.next_letter()? {
                        Some(b'>') | None => self.ended = true,
                        Some(_) => {
                            return Err(broken("the ASCII85 data of a PDF stream is damaged"));
                        }
                    }
                    break;
                }
                None if self.whole => {
                    self.ended = true;
                    break;
                }
                None => return Err(ends_early("ASCII85")),
                Some(_) => {
                    return Err(broken("the ASCII85 data of a PDF stream is damaged"));
                }
            }
        }
        if digits < 2 {
            return Ok(());
        }
        for _ in digits..5 {
            value = value * 85 + 84;
        }
        let Ok(value) = u32::try_from(value) else {
            return Err(broken("the ASCII85 data of a PDF stream is damaged"));
        };
        // A short group has one byte less than it has letters.
        self.left = digits - 1;
        self.held = (value >> (8 * (4 - self.left))).to_le_bytes();
        Ok(())
    }
}

impl Read for Ascii85<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if let Some(error) = self.failed.take() {
            return Err(error);
        }
        let mut count = 0;
        while count < output.len() {
            if self.left == 0 {
                if self.ended {
                    break;
                }
                if let Err(error) = self.group() {
                    return after(count, error, &mut self.failed);
                }
                continue;
            }
            self.left -= 1;
            output[count] = self.held[self.left];
            count += 1;
        }
        Ok(count)
    }
}

struct AsciiHex<'a> {
    input: Input<'a>,
    ended: bool,
    whole: bool,
    failed: Option<io::Error>,
}

impl AsciiHex<'_> {
    fn digit(&mut self) -> io::Result<Option<u8>> {
        match self.input.next_letter()? {
            Some(b'>') => Ok(None),
            None if self.whole => Ok(None),
            None => Err(ends_early("ASCIIHex")),
            Some(byte) => match char::from(byte).to_digit(16) {
                Some(digit) => Ok(Some(digit as u8)),
                None => Err(broken("the ASCIIHex data of a PDF stream is damaged")),
            },
        }
    }
}

impl Read for AsciiHex<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if let Some(error) = self.failed.take() {
            return Err(error);
        }
        let mut count = 0;
        while count < output.len() && !self.ended {
            let digits = self.digit().and_then(|high| match high {
                Some(high) => Ok(Some((high, self.digit()?))),
                None => Ok(None),
            });
            match digits {
                Ok(Some((high, low))) => {
                    output[count] = high << 4 | low.unwrap_or(0);
                    count += 1;
                    self.ended = low.is_none();
                }
                Ok(None) => self.ended = true,
                Err(error) => return after(count, error, &mut self.failed),
            }
        }
        Ok(count)
    }
}

enum Run {
    None,
    Copy(usize),
    Repeat(usize, u8),
}

struct RunLength<'a> {
    input: Input<'a>,
    run: Run,
    ended: bool,
    whole: bool,
}

impl Read for RunLength<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        while !self.ended && !output.is_empty() {
            match self.run {
                Run::None => {
                    self.run = match self.input.next()? {
                        Some(128) => {
                            self.ended = true;
                            Run::None
                        }
                        None if self.whole => {
                            self.ended = true;
                            Run::None
                        }
                        None => return Err(ends_early("RunLength")),
                        Some(count @ 0..128) => Run::Copy(usize::from(count) + 1),
                        Some(count) => match self.input.next()? {
                            Some(byte) => Run::Repeat(257 - usize::from(count), byte),
                            None => return Err(ends_early("RunLength")),
                        },
                    };
                }
                Run::Copy(left) => {
                    let bytes = self.input.bytes()?;
                    let count = left.min(output.len()).min(bytes.len());
                    if count == 0 {
                        return Err(ends_early("RunLength"));
                    }
                    output[..count].copy_from_slice(&bytes[..count]);
                    self.input.start += count;
                    self.run = match left - count {
                        0 => Run::None,
                        left => Run::Copy(left),
                    };
                    return Ok(count);
                }
                Run::Repeat(left, byte) => {
                    let count = left.min(output.len());
                    output[..count].fill(byte);
                    self.run = match left - count {
                        0 => Run::None,
                        left => Run::Repeat(left, byte),
                    };
                    return Ok(count);
                }
            }
        }
        Ok(0)
    }
}

/// Rows with the change of their predictor undone.
struct Rows<'a> {
    data: Box<dyn Read + 'a>,
    predictor: Predictor,
    watch: Watch,
    row: Vec<u8>,
    before: Vec<u8>,
    start: usize,
    end: usize,
    is_first: bool,
}

impl<'a> Rows<'a> {
    fn new(
        data: Box<dyn Read + 'a>,
        predictor: Predictor,
        watch: Watch,
    ) -> Result<Self, ArchiveError> {
        let row = |size: usize| {
            let mut row = Vec::new();
            row.try_reserve_exact(size).map_err(|_| {
                ArchiveError::LimitExceeded("memory for a row of a PDF image".into())
            })?;
            row.resize(size, 0);
            Ok::<_, ArchiveError>(row)
        };
        let before = if predictor.png {
            row(predictor.row)?
        } else {
            Vec::new()
        };
        Ok(Self {
            data,
            watch,
            row: row(predictor.row)?,
            before,
            predictor,
            start: 0,
            end: 0,
            is_first: true,
        })
    }

    /// Fill `output` and give how much there was.
    fn fill(data: &mut dyn Read, output: &mut [u8], watch: &Watch) -> io::Result<usize> {
        let mut filled = 0;
        while filled < output.len() {
            match data.read(&mut output[filled..]) {
                Ok(0) => break,
                Ok(count) => filled += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
            watch.check()?;
        }
        Ok(filled)
    }

    fn next_row(&mut self) -> io::Result<()> {
        let mut kind = [0];
        if self.predictor.png {
            std::mem::swap(&mut self.row, &mut self.before);
            if Self::fill(&mut *self.data, &mut kind, &self.watch)? == 0 {
                (self.start, self.end) = (0, 0);
                return Ok(());
            }
        }
        let count = Self::fill(&mut *self.data, &mut self.row, &self.watch)?;
        (self.start, self.end) = (0, count);
        let is_there = self.predictor.png || count > 0;
        if std::mem::take(&mut self.is_first) && is_there && count < self.row.len() {
            return Err(broken("a PDF stream has less data than one of its rows"));
        }
        // The rest of a row that is cut off is as if it was empty.
        self.row[count..].fill(0);
        if self.predictor.png {
            self.undo_png(kind[0])?;
        } else {
            self.undo_tiff();
        }
        Ok(())
    }

    fn undo_png(&mut self, kind: u8) -> io::Result<()> {
        let step = (self.predictor.colors * self.predictor.bits).div_ceil(8);
        let (row, before) = (&mut self.row[..], &self.before[..]);
        match kind {
            0 => {}
            1 => {
                for at in step..row.len() {
                    row[at] = row[at].wrapping_add(row[at - step]);
                }
            }
            2 => {
                for (byte, above) in row.iter_mut().zip(before) {
                    *byte = byte.wrapping_add(*above);
                }
            }
            3 => {
                for at in 0..row.len() {
                    let left = if at < step { 0 } else { row[at - step] };
                    let mean = (u16::from(left) + u16::from(before[at])) / 2;
                    row[at] = row[at].wrapping_add(mean as u8);
                }
            }
            4 => {
                for at in 0..row.len() {
                    let (left, corner) = if at < step {
                        (0, 0)
                    } else {
                        (row[at - step], before[at - step])
                    };
                    row[at] = row[at].wrapping_add(paeth(left, before[at], corner));
                }
            }
            _ => return Err(broken("a row of a PDF stream has an unknown predictor")),
        }
        Ok(())
    }

    fn undo_tiff(&mut self) {
        let Predictor { colors, bits, .. } = self.predictor;
        let row = &mut self.row[..];
        match bits {
            8 => {
                for at in colors..row.len() {
                    row[at] = row[at].wrapping_add(row[at - colors]);
                }
            }
            16 => {
                let step = 2 * colors;
                for at in (step..row.len().saturating_sub(1)).step_by(2) {
                    let left = u16::from_be_bytes([row[at - step], row[at - step + 1]]);
                    let sum = u16::from_be_bytes([row[at], row[at + 1]]).wrapping_add(left);
                    row[at..at + 2].copy_from_slice(&sum.to_be_bytes());
                }
            }
            _ => {
                // Samples that share a byte.
                let mask = (1_u8 << bits) - 1;
                let per_byte = 8 / bits;
                let place = |at: usize| (at / per_byte, 8 - bits * (at % per_byte + 1));
                for at in colors..row.len() * per_byte {
                    let (byte, shift) = place(at - colors);
                    let left = row[byte] >> shift & mask;
                    let (byte, shift) = place(at);
                    let sum = (row[byte] >> shift & mask).wrapping_add(left) & mask;
                    row[byte] = row[byte] & !(mask << shift) | sum << shift;
                }
            }
        }
    }
}

fn paeth(left: u8, above: u8, corner: u8) -> u8 {
    let (a, b, c) = (i16::from(left), i16::from(above), i16::from(corner));
    let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
    if pa <= pb && pa <= pc {
        left
    } else if pb <= pc {
        above
    } else {
        corner
    }
}

impl Read for Rows<'_> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0);
        }
        if self.start == self.end {
            self.next_row()?;
        }
        let count = output.len().min(self.end - self.start);
        output[..count].copy_from_slice(&self.row[self.start..][..count]);
        self.start += count;
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::super::syntax::{Budget, Cursor};
    use super::*;
    use crate::archive::ArchiveLimits;
    use crate::archive::members::test_support::Folder;
    use crate::archive::source::SourceWindow;

    fn parameters(text: &str) -> Dict {
        let mut budget = Budget::new(&ArchiveLimits::default(), &CancellationToken::new());
        let value = Cursor::whole(text.as_bytes()).value(&mut budget).unwrap();
        value.dict().unwrap().clone()
    }

    fn read(filters: &[(&str, &str)], data: &[u8], whole: bool) -> Result<Vec<u8>, ArchiveError> {
        let filters = filters
            .iter()
            .map(|(name, text)| {
                filter(name.as_bytes(), Some(&parameters(text)))
                    .unwrap()
                    .unwrap()
            })
            .collect();
        let packed = Packed {
            at: 0,
            length: data.len() as u64,
            whole,
            cipher: None,
            filters,
        };
        let folder = Folder::new();
        let path = folder.write("stream", data);
        let mut reader = BudgetReader::windowed(
            std::fs::File::open(path).unwrap(),
            SourceWindow::whole(data.len() as u64),
            None,
            &ArchiveLimits::user_started(),
            &CancellationToken::new(),
        );
        let mut content = Vec::new();
        packed
            .open(None, &mut reader)?
            .read_to_end(&mut content)
            .map_err(ArchiveError::from)?;
        Ok(content)
    }

    fn zlib(bytes: &[u8]) -> Vec<u8> {
        let mut writer = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
        writer.write_all(bytes).unwrap();
        writer.finish().unwrap()
    }

    fn sample(length: usize) -> Vec<u8> {
        (0..length as u32)
            .flat_map(|index| (index.wrapping_mul(2_654_435_761) >> 20).to_le_bytes())
            .take(length)
            .collect()
    }

    #[test]
    fn flate_data_is_whole_only_with_its_last_block() {
        let plain = sample(100_000);
        let packed = zlib(&plain);
        let flate = &[("FlateDecode", "<<>>")][..];
        assert_eq!(read(flate, &packed, true).unwrap(), plain);
        // Without the frame of zlib, and after the end of a line.
        assert_eq!(read(flate, &packed[2..], true).unwrap(), plain);
        assert_eq!(
            read(flate, &[b"\r\n", &packed[..]].concat(), true).unwrap(),
            plain
        );
        // The checksum can be cut, the data before it cannot.
        for cut in 1..=4 {
            let packed = &packed[..packed.len() - cut];
            assert_eq!(read(flate, packed, false).unwrap(), plain);
        }
        for length in [0, 1, 2, 100, packed.len() - 6] {
            let error = read(flate, &packed[..length], true).unwrap_err();
            assert!(
                matches!(&error, ArchiveError::InvalidArchive(reason) if reason.contains("too early")),
                "{length}: {error:?}"
            );
        }
        let mut wrong = packed.clone();
        *wrong.last_mut().unwrap() ^= 1;
        let error = read(flate, &wrong, true).unwrap_err();
        assert!(error.to_string().contains("Adler-32"), "{error}");
    }

    /// The example of the standard, and a table that fills up.
    #[test]
    fn lzw_data_is_read_with_both_changes_of_the_code_length() {
        let lzw = &[("LZWDecode", "<<>>")][..];
        let example = [0x80, 0x0b, 0x60, 0x50, 0x22, 0x0c, 0x0c, 0x85, 0x01];
        assert_eq!(
            read(lzw, &example, false).unwrap(),
            [45, 45, 45, 45, 45, 65, 45, 45, 45, 66]
        );
        assert!(read(lzw, &example[..7], false).is_err());
        let plain = sample(40_000);
        for (early, text) in [(1, "<<>>"), (0, "<</EarlyChange 0>>")] {
            let packed = lzw_pack(&plain, early);
            let filters = &[("LZWDecode", text)][..];
            assert!(read(filters, &packed, true).unwrap() == plain, "{text}");
        }
    }

    /// A plain LZW writer: it clears the table when it is full.
    fn lzw_pack(plain: &[u8], early: usize) -> Vec<u8> {
        use std::collections::HashMap;
        let mut out = Vec::new();
        let (mut held, mut bits) = (0_u64, 0);
        let mut table: HashMap<(u16, u8), u16> = HashMap::new();
        let mut width = 9;
        let mut put = |code: u16, width: u32| {
            held = held << width | u64::from(code);
            bits += width;
            while bits >= 8 {
                bits -= 8;
                out.push((held >> bits) as u8);
            }
        };
        put(LZW_CLEAR, width);
        let mut current: Option<u16> = None;
        for &byte in plain {
            let Some(before) = current else {
                current = Some(byte.into());
                continue;
            };
            if let Some(&code) = table.get(&(before, byte)) {
                current = Some(code);
                continue;
            }
            put(before, width);
            let next = LZW_FIRST + table.len();
            table.insert((before, byte), next as u16);
            // The reader is one entry behind the writer.
            let known = next + early;
            width = match known {
                0..512 => 9,
                512..1024 => 10,
                1024..2048 => 11,
                _ => 12,
            };
            if next == LZW_CODES - 3 {
                put(LZW_CLEAR, width);
                table.clear();
                width = 9;
            }
            current = Some(byte.into());
        }
        put(current.unwrap(), width);
        let known = LZW_FIRST + table.len() + early;
        width = match known {
            0..512 => 9,
            512..1024 => 10,
            1024..2048 => 11,
            _ => 12,
        };
        put(LZW_END, width);
        put(0, 7);
        out
    }

    #[test]
    fn text_filters_end_at_their_mark() {
        let a85 = &[("ASCII85Decode", "<<>>")][..];
        assert_eq!(
            read(a85, b"87cURD]i,\"Ebo80~>", true).unwrap(),
            b"Hello World!"
        );
        assert_eq!(
            read(a85, b"87c URD\n]i,\"Ebo7~>", false).unwrap(),
            b"Hello World"
        );
        assert_eq!(read(a85, b"z!!~>", false).unwrap(), b"\0\0\0\0\0");
        assert_eq!(
            read(a85, b"87cURD]i,\"Ebo80", true).unwrap(),
            b"Hello World!"
        );
        assert!(read(a85, b"87cURD]i,\"Ebo80", false).is_err());
        // Only both characters are the mark.
        assert!(read(a85, b"87cURD]i~\"Ebo80~>", true).is_err());
        for end in ["~", "~\n>", "~>\n"] {
            let data = format!("87cURD]i,\"Ebo80{end}");
            assert_eq!(read(a85, data.as_bytes(), true).unwrap(), b"Hello World!");
        }
        assert!(read(a85, b"87cURv", true).is_err());
        assert!(read(a85, b"uuuuu~>", true).is_err());

        let hex = &[("ASCIIHexDecode", "<<>>")][..];
        assert_eq!(read(hex, b"48 65\n6C6c6F7>", false).unwrap(), b"Hellop");
        assert_eq!(read(hex, b"4865", true).unwrap(), b"He");
        assert!(read(hex, b"4865", false).is_err());
        assert!(read(hex, b"48x5>", true).is_err());

        let runs = &[("RunLengthDecode", "<<>>")][..];
        assert_eq!(
            read(runs, b"\x02abc\xfed\x80junk", false).unwrap(),
            b"abcddd"
        );
        assert_eq!(read(runs, b"\x02abc\xfed", true).unwrap(), b"abcddd");
        assert!(read(runs, b"\x02abc\xfed", false).is_err());
        assert!(read(runs, b"\x05abc", true).is_err());
    }

    #[test]
    fn predictors_give_the_rows_back() {
        // Two rows of three bytes for each kind that PNG has.
        for (kind, rows) in [
            (0, [[1, 2, 3], [4, 5, 6]]),
            (1, [[1, 1, 1], [4, 1, 1]]),
            (2, [[1, 2, 3], [3, 3, 3]]),
            (3, [[1, 2, 2], [4, 2, 2]]),
            (4, [[1, 1, 1], [3, 1, 1]]),
        ] {
            let mut data = Vec::new();
            for row in rows {
                data.push(kind);
                data.extend(row);
            }
            let filters = &[("FlateDecode", "<</Predictor 15 /Columns 3>>")][..];
            let expected: Vec<u8> = vec![1, 2, 3, 4, 5, 6];
            assert_eq!(
                read(filters, &zlib(&data), true).unwrap(),
                expected,
                "{kind}"
            );
        }
        let tiff = |text, data: &[u8]| read(&[("Fl", text)], &zlib(data), true).unwrap();
        assert_eq!(
            tiff("<</Predictor 2 /Colors 3 /Columns 2>>", &[1, 2, 3, 1, 1, 1]),
            [1, 2, 3, 2, 3, 4]
        );
        assert_eq!(
            tiff(
                "<</Predictor 2 /BitsPerComponent 16 /Columns 2>>",
                &[0, 255, 0, 1]
            ),
            [0, 255, 1, 0]
        );
        assert_eq!(
            tiff(
                "<</Predictor 2 /BitsPerComponent 4 /Columns 4>>",
                &[0x12, 0xf1]
            ),
            [0x13, 0x23]
        );
        // The last row is shorter.
        assert_eq!(
            read(
                &[("Fl", "<</Predictor 12 /Columns 4>>")],
                &zlib(&[2, 1, 1, 1, 1, 2, 1, 1]),
                true
            )
            .unwrap(),
            [1, 1, 1, 1, 2, 2]
        );
        for text in [
            "<</Predictor 3>>",
            "<</Predictor 2 /BitsPerComponent 3>>",
            "<</Predictor 15 /Colors 0>>",
            "<</Predictor 15 /Columns 9223372036854775807 /Colors 9>>",
        ] {
            assert!(filter(b"FlateDecode", Some(&parameters(text))).is_err());
        }
    }

    #[test]
    fn filters_follow_one_another() {
        let plain = sample(5000);
        let hex: String = zlib(&zlib(&plain))
            .iter()
            .map(|byte| format!("{byte:02X}\n"))
            .collect();
        let filters = &[("AHx", "<<>>"), ("Fl", "<<>>"), ("Fl", "<<>>")][..];
        let found = read(filters, format!("{hex}>").as_bytes(), true).unwrap();
        assert!(found == plain);
    }
}
