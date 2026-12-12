//! Where the bytes of a package's parts come from: a window of the file,
//! as it is or through the decoders around its content.
//!
//! The decoders are the ones a single-file stream and a compressed TAR use
//! ([`PipeInput`]), one thread for each layer, so a canceled open never
//! waits for a blocked read. Reads of the file are positional: the threads
//! share one handle and no cursor.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::super::backends::require_stream;
use super::super::source::{ReadMeter, read_file_at};
use super::super::stream::{DecodeBudget, Decoded, StreamFailure, StreamFormat, decode};
use super::super::tar::input::{PipeInput, ReadBudget, TarInput};
use super::super::{ArchiveError, CancellationToken};
use super::digest::{Hasher, Recorded};

/// A run of bytes of the file. [`Window::new`] checks that it lies inside.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Window {
    pub start: u64,
    pub length: u64,
}

impl Window {
    /// The window, or `None` when it does not lie inside `0..limit`.
    pub(super) fn new(start: u64, length: u64, limit: u64) -> Option<Self> {
        (start.checked_add(length)? <= limit).then_some(Self { start, length })
    }

    pub(super) fn end(self) -> u64 {
        self.start + self.length
    }
}

/// A decoder around a part's content.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Layer {
    Stream(StreamFormat),
    /// Apple's chunked XZ, around the payload of newer macOS packages.
    Pbzx,
}

impl Layer {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Stream(format) => format.label(),
            Self::Pbzx => "pbzx (XZ in chunks)",
        }
    }

    pub(super) const fn codec(self) -> &'static str {
        match self {
            Self::Stream(format) => format.codec(),
            Self::Pbzx => "lzma2",
        }
    }
}

/// A digest over a part's bytes as the file stores them, after `lead`:
/// what RPM's package MD5 covers starts before the payload.
#[derive(Clone, Debug)]
pub(super) struct PartDigest {
    pub recorded: Recorded,
    pub lead: Window,
}

/// A run of the file that holds members, decoded through its layers.
#[derive(Clone, Debug)]
pub(super) struct Part {
    /// The name of the package's own member that this is, or nothing when
    /// the members are in the file itself.
    pub name: String,
    pub window: Window,
    /// Outermost first; none for content stored as it is.
    pub layers: Vec<Layer>,
    pub digest: Option<PartDigest>,
    /// Every decoded byte is covered by a check that a read to the end
    /// verifies: the layers' own, or the part's digest.
    pub covered: bool,
    /// Where the members end in the decoded bytes.
    pub end: u64,
}

impl Part {
    pub(super) fn stored(window: Window) -> Self {
        Self {
            name: String::new(),
            window,
            layers: Vec::new(),
            digest: None,
            covered: false,
            end: window.length,
        }
    }

    pub(super) fn encoded(window: Window, layers: Vec<Layer>) -> Self {
        Self {
            layers,
            ..Self::stored(window)
        }
    }

    pub(super) fn is_stored(&self) -> bool {
        self.layers.is_empty()
    }

    /// The outermost codec, for a listing's compression column.
    pub(super) fn codec(&self) -> &'static str {
        self.layers.last().map_or("stored", |layer| layer.codec())
    }
}

/// A window of the file read from its start, counting what it reads.
pub(super) struct WindowReader {
    file: Arc<File>,
    window: Window,
    at: u64,
    read: Arc<AtomicU64>,
    meter: Option<ReadMeter>,
    tap: Option<Tap>,
}

impl WindowReader {
    pub(super) fn new(file: &Arc<File>, window: Window, meter: Option<&ReadMeter>) -> Self {
        Self {
            file: Arc::clone(file),
            window,
            at: 0,
            read: Arc::new(AtomicU64::new(0)),
            meter: meter.cloned(),
            tap: None,
        }
    }

    fn fetch(&mut self, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let left = self.window.length.saturating_sub(self.at);
        let wanted = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        if wanted == 0 {
            return Ok(0);
        }
        let count = read_file_at(
            &self.file,
            self.window.end(),
            self.window.start + self.at,
            &mut buffer[..wanted],
        )?;
        if count == 0 {
            // The file is shorter than when it was opened.
            return Err(ArchiveError::SourceChanged);
        }
        if let Some(tap) = &self.tap {
            tap.take(self.at, &buffer[..count]);
        }
        self.at += count as u64;
        self.read.fetch_add(count as u64, Ordering::Relaxed);
        if let Some(meter) = &self.meter {
            meter.add(count as u64);
        }
        Ok(count)
    }
}

impl Read for WindowReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.fetch(buffer).map_err(io::Error::other)
    }
}

impl Seek for WindowReader {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        let at = match target {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(delta) => self.window.length.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.at.checked_add_signed(delta),
        };
        self.at = at.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

/// The digest of a window's bytes, taken as a decoder reads them.
#[derive(Clone)]
struct Tap(Arc<Mutex<(Hasher, u64)>>);

impl Tap {
    fn take(&self, at: u64, bytes: &[u8]) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        // A decoder reads forward, so the bytes come in order.
        if state.1 == at {
            state.0.update(bytes);
            state.1 += bytes.len() as u64;
        }
    }
}

/// The content of a window stored as it is: a skip is a seek.
pub(super) struct StoredInput {
    reader: WindowReader,
    budget: ReadBudget,
}

impl StoredInput {
    fn seek_to(&mut self, offset: u64) -> Result<(), ArchiveError> {
        if offset > self.reader.window.length {
            return Err(ArchiveError::InvalidArchive(
                "the file ends before an entry it lists".into(),
            ));
        }
        self.reader.at = offset;
        Ok(())
    }
}

fn check_budget(budget: &ReadBudget) -> Result<(), ArchiveError> {
    budget.cancel.check()?;
    if budget
        .deadline
        .is_some_and(|deadline| std::time::Instant::now() >= deadline)
    {
        return Err(ArchiveError::LimitExceeded(budget.time_limit.clone()));
    }
    Ok(())
}

impl TarInput for StoredInput {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        check_budget(&self.budget)?;
        let read = self.reader.read.load(Ordering::Relaxed);
        let left = self.reader.window.length.saturating_sub(self.reader.at);
        if read.saturating_add(left.min(buffer.len() as u64)) > self.budget.max_read {
            return Err(ArchiveError::LimitExceeded(self.budget.read_limit.clone()));
        }
        self.reader.fetch(buffer)
    }

    fn skip(&mut self, count: u64) -> Result<u64, ArchiveError> {
        check_budget(&self.budget)?;
        let step = count.min(self.reader.window.length.saturating_sub(self.reader.at));
        self.reader.at += step;
        Ok(step)
    }

    fn position(&self) -> u64 {
        self.reader.at
    }

    fn source_position(&self) -> u64 {
        self.reader.window.start + self.reader.at
    }

    fn check(&self) -> Result<(), ArchiveError> {
        check_budget(&self.budget)
    }
}

/// The content of a window behind its decoders, read forward once.
pub(super) struct DecodedInput {
    pipe: PipeInput,
    window: Window,
    read: Arc<AtomicU64>,
    tap: Option<(Tap, Recorded)>,
}

/// What the end of a [`DecodedInput`] showed.
pub(super) struct Finished {
    /// The outermost decoder's result, or the first failure.
    pub decoded: Result<Decoded, StreamFailure>,
    /// Whether the part's digest matched, when it has one.
    pub digest: Option<bool>,
}

impl DecodedInput {
    /// Read to the end of the content and of the window, and compare the
    /// digest.
    pub(super) fn finish(&mut self, file: &Arc<File>) -> Result<Finished, ArchiveError> {
        let decoded = self.pipe.finish()?;
        let digest = match &self.tap {
            None => None,
            Some((tap, recorded)) => {
                // What the decoder left: data after the stream.
                let mut buffer = vec![0; 64 * 1024];
                loop {
                    self.pipe.check()?;
                    let at = tap.0.lock().unwrap_or_else(PoisonError::into_inner).1;
                    let left = self.window.length.saturating_sub(at);
                    if left == 0 {
                        break;
                    }
                    let step = left.min(buffer.len() as u64) as usize;
                    let count = read_file_at(
                        file,
                        self.window.end(),
                        self.window.start + at,
                        &mut buffer[..step],
                    )?;
                    if count == 0 {
                        return Err(ArchiveError::SourceChanged);
                    }
                    self.read.fetch_add(count as u64, Ordering::Relaxed);
                    tap.take(at, &buffer[..count]);
                }
                let hasher = tap
                    .0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
                    .clone();
                Some(hasher.matches(recorded))
            }
        };
        Ok(Finished { decoded, digest })
    }
}

impl TarInput for DecodedInput {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        self.pipe.read(buffer)
    }

    fn skip(&mut self, count: u64) -> Result<u64, ArchiveError> {
        self.pipe.skip(count)
    }

    fn position(&self) -> u64 {
        self.pipe.position()
    }

    fn source_position(&self) -> u64 {
        self.window.start + self.read.load(Ordering::Relaxed)
    }

    fn check(&self) -> Result<(), ArchiveError> {
        self.pipe.check()
    }

    fn skip_step(&self) -> u64 {
        self.pipe.skip_step()
    }
}

/// The bytes a decoder gives, for the decoder of the next layer.
struct PipeReader(PipeInput);

impl Read for PipeReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer).map_err(io::Error::other)
    }
}

/// A part open for reading from its start.
pub(super) enum PartInput {
    Stored(StoredInput),
    Decoded(DecodedInput),
}

impl PartInput {
    pub(super) fn input(&mut self) -> &mut dyn TarInput {
        match self {
            Self::Stored(input) => input,
            Self::Decoded(input) => input,
        }
    }

    /// Bytes of the file read so far.
    pub(super) fn bytes_read(&self) -> u64 {
        match self {
            Self::Stored(input) => input.reader.read.load(Ordering::Relaxed),
            Self::Decoded(input) => input.read.load(Ordering::Relaxed),
        }
    }

    /// Go to `offset` of the content. Stored content seeks; decoded content
    /// can only go forward, reporting to `passed` after each step.
    pub(super) fn forward_to(
        &mut self,
        offset: u64,
        passed: &mut dyn FnMut(u64),
    ) -> Result<(), ArchiveError> {
        match self {
            Self::Stored(input) => input.seek_to(offset),
            Self::Decoded(input) => {
                let from = input.position();
                let mut left = offset
                    .checked_sub(from)
                    .ok_or_else(|| ArchiveError::Io("a decoder cannot go back".into()))?;
                let gap = left;
                while left > 0 {
                    let step = left.min(input.skip_step());
                    if input.skip(step)? != step {
                        return Err(ArchiveError::InvalidArchive(
                            "the decoded data ends before an entry it lists".into(),
                        ));
                    }
                    left -= step;
                    passed(gap - left);
                }
                Ok(())
            }
        }
    }
}

/// Open `part` of `file`. `sequential` reads stored content through a
/// thread too, so that the part's digest covers every byte; it is for a
/// pass over the whole part.
pub(super) fn open_part(
    file: &Arc<File>,
    part: &Part,
    budget: &ReadBudget,
    meter: Option<&ReadMeter>,
    sequential: bool,
) -> Result<PartInput, ArchiveError> {
    for layer in &part.layers {
        require_stream(match layer {
            Layer::Stream(format) => *format,
            Layer::Pbzx => StreamFormat::Xz,
        })?;
    }
    let mut reader = WindowReader::new(file, part.window, meter);
    if part.is_stored() && !sequential {
        return Ok(PartInput::Stored(StoredInput {
            reader,
            budget: budget.clone(),
        }));
    }
    let tap = match &part.digest {
        None => None,
        Some(digest) => {
            let mut hasher = Hasher::new(digest.recorded.algorithm);
            let mut lead = WindowReader::new(file, digest.lead, meter);
            let mut buffer = vec![0; 64 * 1024];
            loop {
                check_budget(budget)?;
                let count = lead.fetch(&mut buffer)?;
                if count == 0 {
                    break;
                }
                hasher.update(&buffer[..count]);
            }
            Some((
                Tap(Arc::new(Mutex::new((hasher, 0)))),
                digest.recorded.clone(),
            ))
        }
    };
    reader.tap = tap.as_ref().map(|(tap, _)| tap.clone());
    let read = Arc::clone(&reader.read);
    let mut layers = part.layers.iter().copied();
    let mut pipe = match layers.next() {
        None => PipeInput::spawn_decoder(reader, budget, None, copy)?,
        Some(layer) => spawn_layer(reader, layer, budget)?,
    };
    for layer in layers {
        // Only the outermost decoder reads the file: the budget is its.
        let inner = ReadBudget {
            max_read: u64::MAX,
            ..budget.clone()
        };
        pipe = spawn_layer(PipeReader(pipe), layer, &inner)?;
    }
    Ok(PartInput::Decoded(DecodedInput {
        pipe,
        window: part.window,
        read,
        tap,
    }))
}

fn spawn_layer(
    reader: impl Read + Send + 'static,
    layer: Layer,
    budget: &ReadBudget,
) -> Result<PipeInput, ArchiveError> {
    match layer {
        Layer::Stream(format) => PipeInput::spawn_reader(reader, format, budget, None),
        Layer::Pbzx => PipeInput::spawn_decoder(reader, budget, None, pbzx),
    }
}

/// The decoder of stored content: the bytes themselves.
fn copy(
    input: &mut dyn Read,
    sink: &mut dyn Write,
    budget: &DecodeBudget<'_>,
) -> Result<Decoded, StreamFailure> {
    let mut buffer = vec![0; 64 * 1024];
    let mut bytes = 0;
    loop {
        stop(budget.cancel)?;
        let count = input.read(&mut buffer).map_err(read_failure)?;
        if count == 0 {
            return Ok(Decoded {
                bytes,
                input_bytes: bytes,
                members: 1,
                checked: false,
                skipped: 0,
            });
        }
        bytes += count as u64;
        if bytes > budget.max_input {
            return Err(StreamFailure::Limit {
                limit: budget.input_limit.to_owned(),
            });
        }
        sink.write_all(&buffer[..count]).map_err(read_failure)?;
    }
}

fn stop(cancel: &CancellationToken) -> Result<(), StreamFailure> {
    cancel.check().map_err(|_| StreamFailure::Cancelled)
}

/// An error a source of this module put in an `io::Error`, or the file's.
fn read_failure(error: io::Error) -> StreamFailure {
    match error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<ArchiveError>())
    {
        Some(ArchiveError::SourceChanged) => StreamFailure::SourceChanged,
        Some(ArchiveError::Cancelled) => StreamFailure::Cancelled,
        Some(ArchiveError::LimitExceeded(limit)) => StreamFailure::Limit {
            limit: limit.clone(),
        },
        Some(ArchiveError::InvalidArchive(reason)) => StreamFailure::Damaged {
            detail: reason.clone(),
        },
        _ => StreamFailure::Io {
            detail: error.to_string(),
        },
    }
}

/// The largest chunk a pbzx stream may declare. Apple's tools write 16 MiB;
/// a chunk is streamed, so this only refuses a header that is no header.
const PBZX_CHUNK: u64 = 1 << 32;

/// Decode pbzx: `pbzx`, the chunk size, then for each chunk its decoded and
/// stored sizes and its data, an XZ stream, or the bytes themselves where
/// XZ did not make them smaller. The sizes are big-endian.
fn pbzx(
    input: &mut dyn Read,
    sink: &mut dyn Write,
    budget: &DecodeBudget<'_>,
) -> Result<Decoded, StreamFailure> {
    let mut head = [0; 12];
    if fill(input, &mut head)? != head.len() || !head.starts_with(b"pbzx") {
        return Err(StreamFailure::Truncated);
    }
    let mut total = Decoded {
        bytes: 0,
        input_bytes: 12,
        members: 0,
        checked: true,
        skipped: 0,
    };
    loop {
        stop(budget.cancel)?;
        let mut sizes = [0; 16];
        match fill(input, &mut sizes)? {
            0 => return Ok(total),
            16 => {}
            _ => return Err(StreamFailure::Truncated),
        }
        let size = u64::from_be_bytes(sizes[..8].try_into().expect("eight bytes"));
        let stored = u64::from_be_bytes(sizes[8..].try_into().expect("eight bytes"));
        if size > PBZX_CHUNK || stored > size {
            return Err(StreamFailure::Damaged {
                detail: format!("a pbzx chunk declares {stored} bytes for {size}"),
            });
        }
        total.input_bytes += 16 + stored;
        if total.input_bytes > budget.max_input {
            return Err(StreamFailure::Limit {
                limit: budget.input_limit.to_owned(),
            });
        }
        let mut chunk = Read::take(&mut *input, stored);
        let written = if stored == size {
            total.checked &= size == 0;
            let copied = copy(&mut chunk, sink, budget)?;
            if copied.bytes != stored {
                return Err(StreamFailure::Truncated);
            }
            copied.bytes
        } else {
            let decoded = decode(
                StreamFormat::Xz,
                &mut chunk,
                sink,
                &DecodeBudget {
                    max_input: u64::MAX,
                    recorded_size: None,
                    ..*budget
                },
                &mut |_| {},
            )?;
            total.checked &= decoded.checked;
            decoded.bytes
        };
        if written != size {
            return Err(StreamFailure::Damaged {
                detail: format!("a pbzx chunk of {size} bytes decodes to {written}"),
            });
        }
        total.bytes += written;
        total.members += 1;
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
