//! Where the bytes of a package's parts come from: a window of the file,
//! as it is or through the decoders around its content.
//!
//! The decoders are the ones a single-file stream and a compressed TAR use
//! ([`PipeInput`]), one thread for each layer, so a canceled open never
//! waits for a blocked read. Reads of the file are positional: the threads
//! share one handle and no cursor.

mod blocks;
pub(super) mod nsis_bzip2;
mod nsis_deflate;
pub(super) use blocks::Frame;
pub(in crate::archive) use blocks::lzfse_block;

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::super::backends::require_stream;
use super::super::source::{PartFile, ReadMeter, read_file_at};
use super::super::stream::{
    DecodeBudget, Decoded, StreamFailure, StreamFormat, decode_with, lzma_lc_lp, lzma_memory_for,
    lzma2_memory_for, lzma2_window,
};
use super::super::tar::input::{PipeInput, ReadBudget, TarInput};
use super::super::{ArchiveError, CancellationToken};
use super::digest::{Hasher, Recorded};
use super::external::{self, Spans};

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
    /// A five-byte LZMA header and a stream with an end marker.
    SetupLzma,
    /// The byte that names the dictionary, and an LZMA2 stream.
    SetupLzma2,
    /// The blocks of bzip2 without its headers and checksums.
    NsisBzip2,
    /// Deflate whose stored blocks have their length only once, as in NSIS 2.
    NsisDeflate,
    /// Apple compression, around an archive or a component package's payload.
    Apple(Frame),
}

impl Layer {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Stream(format) => format.label(),
            Self::Apple(frame) => frame.label(),
            Self::SetupLzma => "LZMA with no size field",
            Self::SetupLzma2 => "LZMA2 with its dictionary byte",
            Self::NsisBzip2 => "bzip2 with the framing of NSIS",
            Self::NsisDeflate => "Deflate with the stored blocks of NSIS 2",
        }
    }

    pub(super) const fn codec(self) -> &'static str {
        match self {
            Self::Stream(format) => format.codec(),
            Self::Apple(frame) => frame.codec(),
            Self::SetupLzma => "lzma",
            Self::SetupLzma2 => "lzma2",
            Self::NsisBzip2 => "bzip2",
            Self::NsisDeflate => "deflate",
        }
    }

    /// How many bytes at the start of an installer's stream say what memory
    /// its decoder takes. `None` for the other layers.
    pub(super) const fn setup_header(self) -> Option<u64> {
        match self {
            Self::SetupLzma => Some(5),
            Self::SetupLzma2 => Some(1),
            _ => None,
        }
    }

    /// The memory for a stream of `size` bytes with this
    /// [`header`](Self::setup_header).
    pub(super) fn setup_memory(self, header: &[u8], size: u64) -> Option<u64> {
        match (self, header) {
            (Self::SetupLzma, &[properties, a, b, c, d]) => Some(lzma_memory_for(
                u64::from(u32::from_le_bytes([a, b, c, d])),
                lzma_lc_lp(properties),
                size,
            )),
            (Self::SetupLzma2, &[property]) => {
                lzma2_window(property).map(|window| lzma2_memory_for(window, size))
            }
            _ => None,
        }
    }
}

/// All supported digests of the stored bytes and the decoded content.
/// A combined RPM checksum starts with the already parsed header bytes.
#[derive(Clone, Debug)]
pub(super) struct PartDigest {
    pub stored: Vec<Recorded>,
    pub unpacked: Vec<Recorded>,
    /// Decoder layers inside the range the unpacked checksum covers.
    pub inside: usize,
    pub combined: Option<Box<(md5::Md5, Recorded)>>,
}

impl PartDigest {
    pub(super) fn descriptions(&self) -> impl Iterator<Item = (&'static str, String)> {
        [
            ("payload", &self.stored),
            ("uncompressed payload", &self.unpacked),
        ]
        .into_iter()
        .filter(|(_, group)| !group.is_empty())
        .map(|(what, group)| {
            (
                what,
                super::digest::labels(
                    &group
                        .iter()
                        .map(|d| d.algorithm.label())
                        .collect::<Vec<_>>(),
                ),
            )
        })
        .chain(
            self.combined
                .iter()
                .map(|_| ("header and payload", "MD5".to_owned())),
        )
    }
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
    /// Measured while listing all chunks. A later one can be larger.
    blocks: Option<Arc<blocks::Observed>>,
    pub digest: Option<PartDigest>,
    /// Every decoded byte is covered by a check that a read to the end
    /// verifies: the layers' own, or the part's digest.
    pub covered: bool,
    /// Reaching a later item decodes earlier items in this block.
    pub solid: bool,
    /// The last file ends exactly at the end of one encoded stream.
    pub exact_end: bool,
    /// The stored bytes are encrypted: a reader of them needs a key.
    pub encrypted: bool,
    /// Where the members end in the decoded bytes.
    pub end: u64,
}

impl Part {
    pub(super) fn stored(window: Window) -> Self {
        Self {
            name: String::new(),
            window,
            layers: Vec::new(),
            blocks: None,
            digest: None,
            covered: false,
            exact_end: false,
            encrypted: false,
            solid: false,
            end: window.length,
        }
    }

    pub(super) fn encoded(window: Window, layers: Vec<Layer>) -> Self {
        Self {
            blocks: layers
                .iter()
                .any(|layer| matches!(layer, Layer::Apple(_)))
                .then(|| Arc::new(blocks::Observed::default())),
            layers,
            ..Self::stored(window)
        }
    }

    pub(super) fn block_memory(&self) -> Option<u64> {
        self.blocks
            .as_ref()
            .map(|info| info.memory())
            .filter(|&n| n > 0)
    }

    /// The decoded size, when the format records it.
    pub(super) fn known_end(&self) -> Option<u64> {
        self.exact_end.then_some(self.end)
    }

    /// Whether a read can start anywhere in the content.
    pub(super) fn seeks(&self) -> bool {
        self.is_stored() && !self.encrypted
    }

    pub(super) fn is_stored(&self) -> bool {
        self.layers.is_empty()
    }

    pub(super) fn label(&self, layer: Layer) -> &'static str {
        match (layer, &self.blocks) {
            (Layer::Apple(frame), Some(info)) => info.description(frame).0,
            _ => layer.label(),
        }
    }

    /// The innermost codec, for a listing's compression column.
    pub(super) fn codec(&self) -> &'static str {
        match (self.layers.last(), &self.blocks) {
            (Some(Layer::Apple(frame)), Some(info)) => info.description(*frame).1,
            (Some(layer), _) => layer.codec(),
            _ => "stored",
        }
    }
}

enum InputFile {
    Index(Arc<File>),
    Sidecar(Arc<PartFile>),
    /// A part that goes on in the next files. Its window only counts.
    Spans(Spans),
}

/// What turns the stored bytes, in their order, into those of the part.
pub(super) type Decrypt = Box<dyn FnMut(&mut [u8]) + Send>;

/// A window of the file read from its start, counting what it reads.
pub(super) struct WindowReader {
    file: InputFile,
    window: Window,
    at: u64,
    read: Arc<AtomicU64>,
    meter: Option<ReadMeter>,
    tap: Option<Tap>,
    decrypt: Option<Decrypt>,
}

impl WindowReader {
    pub(super) fn spans(spans: &Spans, window: Window) -> Self {
        Self::from_input(InputFile::Spans(Arc::clone(spans)), window, None)
    }
    /// Decrypt what is read. Such a reader only goes forward.
    pub(super) fn decrypting(mut self, decrypt: Option<Decrypt>) -> Self {
        self.decrypt = decrypt;
        self
    }
    /// Resolver reads already contribute to the source meter.
    pub(super) fn sidecar(file: &Arc<PartFile>, window: Window) -> Self {
        Self::from_input(InputFile::Sidecar(Arc::clone(file)), window, None)
    }
    pub(super) fn new(file: &Arc<File>, window: Window, meter: Option<&ReadMeter>) -> Self {
        Self::from_input(InputFile::Index(Arc::clone(file)), window, meter)
    }

    fn from_input(file: InputFile, window: Window, meter: Option<&ReadMeter>) -> Self {
        Self {
            file,
            window,
            at: 0,
            read: Arc::new(AtomicU64::new(0)),
            meter: meter.cloned(),
            tap: None,
            decrypt: None,
        }
    }

    fn fetch(&mut self, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let left = self.window.length.saturating_sub(self.at);
        let wanted = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        if wanted == 0 {
            return Ok(0);
        }
        let offset = self.window.start + self.at;
        let count = match &self.file {
            InputFile::Index(file) => {
                read_file_at(file, self.window.end(), offset, &mut buffer[..wanted])
            }
            InputFile::Sidecar(part) => part.read_at(offset, &mut buffer[..wanted]),
            InputFile::Spans(spans) => external::read_at(spans, self.at, &mut buffer[..wanted]),
        }?;
        if count == 0 {
            // The file is shorter than when it was opened.
            return Err(ArchiveError::SourceChanged);
        }
        if let Some(tap) = &self.tap {
            tap.take(self.at, &buffer[..count]);
        }
        if let Some(decrypt) = &mut self.decrypt {
            decrypt(&mut buffer[..count]);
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

/// One group of checks for one byte range. The decoder owns the writer
/// and the reader compares the checks once the decoder has finished.
#[derive(Clone)]
struct Tap(Arc<Mutex<Progress>>);

struct Progress {
    checks: Vec<(Hasher, Recorded)>,
    combined: Option<(md5::Md5, Recorded)>,
    at: u64,
}

impl Tap {
    fn new(records: &[Recorded], combined: Option<&(md5::Md5, Recorded)>) -> Option<Self> {
        if records.is_empty() && combined.is_none() {
            return None;
        }
        let checks = records
            .iter()
            .map(|r| (Hasher::new(r.algorithm), r.clone()))
            .collect();
        Some(Self(Arc::new(Mutex::new(Progress {
            checks,
            combined: combined.cloned(),
            at: 0,
        }))))
    }
    fn state(&self) -> std::sync::MutexGuard<'_, Progress> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn append(&self, bytes: &[u8]) {
        for (h, _) in &mut self.state().checks {
            h.update(bytes);
        }
    }
    fn take(&self, at: u64, bytes: &[u8]) {
        let mut state = self.state();
        // Window reads are positional. Count a range only once.
        if at == state.at {
            for (h, _) in &mut state.checks {
                h.update(bytes);
            }
            if let Some((md5, _)) = &mut state.combined {
                md5::Digest::update(md5, bytes);
            }
            state.at += bytes.len() as u64;
        }
    }

    fn results(&self, field: &'static str, out: &mut Vec<DigestResult>) {
        let state = self.state();
        if let Some((md5, recorded)) = &state.combined {
            out.push(DigestResult {
                field: "Header and payload digest",
                labels: "MD5".to_owned(),
                matches: Hasher::Md5(md5.clone()).matches(recorded),
            });
        }
        if state.checks.is_empty() {
            return;
        }
        let mut names = Vec::new();
        let mut failed = Vec::new();
        for (h, r) in &state.checks {
            names.push(r.algorithm.label());
            if !h.clone().matches(r) {
                failed.push(r.algorithm.label());
            }
        }
        let matches = failed.is_empty();
        let labels = super::digest::labels(if matches { &names } else { &failed });
        out.push(DigestResult {
            field,
            labels,
            matches,
        });
    }
}

/// Check the bytes the final decoder actually emits, including the bytes
/// of files the directory scan skips and any padding after the trailer.
struct Measuring<'a> {
    out: &'a mut dyn Write,
    tap: Tap,
}
impl Write for Measuring<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.out.write(bytes)?;
        self.tap.append(&bytes[..count]);
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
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
    stored: Option<Box<StoredCheck>>,
    unpacked: Option<Tap>,
}

/// The decoder may finish before the end of the recorded payload. Its
/// remaining bytes use the same read counter, limits and opening meter.
struct StoredCheck {
    tap: Tap,
    budget: ReadBudget,
    meter: Option<ReadMeter>,
}

/// What the end of a [`DecodedInput`] showed.
pub(super) struct Finished {
    /// The outermost decoder's result, or the first failure.
    pub decoded: Result<Decoded, StreamFailure>,
    /// One comparison per representation that records a digest.
    pub digests: Vec<DigestResult>,
}
pub(super) struct DigestResult {
    pub field: &'static str,
    pub labels: String,
    pub matches: bool,
}

impl DecodedInput {
    /// Stop at the first surplus byte. Only wait for the decoder's final
    /// status after EOF, when this cannot expand a discarded suffix.
    pub(super) fn check_end(&mut self, expected: u64) -> Result<(), ArchiveError> {
        if self.pipe.read(&mut [0])? != 0 {
            return Err(ArchiveError::InvalidArchive(
                "More data than the file table describes".into(),
            ));
        }
        let decoded = self.pipe.finish()??;
        if decoded.bytes != expected || decoded.input_bytes != self.window.length {
            return Err(ArchiveError::InvalidArchive(
                "Incorrect compressed chunk length".into(),
            ));
        }
        Ok(())
    }

    /// Read to the end of the content and of the window, and compare the
    /// digest.
    pub(super) fn finish(&mut self, file: &Arc<File>) -> Result<Finished, ArchiveError> {
        let decoded = self.pipe.finish()?;
        let mut digests = Vec::new();
        // A terminal failure must never turn into a second read of the input.
        if decoded.is_err() {
            return Ok(Finished { decoded, digests });
        }
        if let Some(check) = &self.stored {
            let at = check.tap.state().at;
            if at < self.window.length {
                let mut reader = WindowReader::new(file, self.window, check.meter.as_ref());
                reader.at = at;
                reader.read = Arc::clone(&self.read);
                reader.tap = Some(check.tap.clone());
                let mut tail = StoredInput {
                    reader,
                    budget: check.budget.clone(),
                };
                let mut buffer = vec![0; 64 * 1024];
                while tail.read(&mut buffer)? != 0 {}
            }
            check.tap.results("Payload digest", &mut digests);
        }
        if let Some(tap) = &self.unpacked {
            tap.results("Uncompressed payload digest", &mut digests);
        }
        Ok(Finished { decoded, digests })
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
    pub(super) fn sidecar(
        file: &Arc<PartFile>,
        part: &Part,
        budget: &ReadBudget,
        sequential: bool,
    ) -> Result<Self, ArchiveError> {
        Self::reading(
            WindowReader::sidecar(file, part.window),
            part,
            budget,
            sequential,
        )
    }

    /// The content of `part`, whose stored bytes `reader` gives.
    pub(super) fn reading(
        reader: WindowReader,
        part: &Part,
        budget: &ReadBudget,
        sequential: bool,
    ) -> Result<Self, ArchiveError> {
        open_window(reader, part, budget, None, sequential)
    }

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
    open_window(
        WindowReader::new(file, part.window, meter),
        part,
        budget,
        meter,
        sequential,
    )
}

/// The most bytes of a member that is decoded without a thread of its own.
const SHORT: u64 = 256 * 1024;

/// Open the data of one member, `size` bytes when decoded. More than one byte
/// after them is not read.
pub(super) fn open_member(
    file: &Arc<File>,
    part: &Part,
    budget: &ReadBudget,
    size: u64,
) -> Result<PartInput, ArchiveError> {
    match part.layers[..] {
        [Layer::Stream(format)] if size <= SHORT && part.window.length <= SHORT => {
            require_stream(format)?;
            let reader = WindowReader::new(file, part.window, None);
            let read = Arc::clone(&reader.read);
            Ok(PartInput::Decoded(DecodedInput {
                pipe: PipeInput::decode_short(reader, format, budget, size as usize + 1),
                window: part.window,
                read,
                stored: None,
                unpacked: None,
            }))
        }
        _ => open_part(file, part, budget, None, false),
    }
}

fn open_window(
    mut reader: WindowReader,
    part: &Part,
    budget: &ReadBudget,
    meter: Option<&ReadMeter>,
    sequential: bool,
) -> Result<PartInput, ArchiveError> {
    for layer in &part.layers {
        require_stream(match layer {
            Layer::Stream(format) => *format,
            // Apple framing can mix codecs. Gate each chunk once identified.
            // The decoders of NSIS data need no gate: they are ArcForge's own.
            Layer::Apple(_) | Layer::NsisBzip2 | Layer::NsisDeflate => continue,
            Layer::SetupLzma => StreamFormat::LzmaAlone,
            Layer::SetupLzma2 => StreamFormat::Lzma2Raw,
        })?;
    }
    if part.seeks() && !sequential {
        return Ok(PartInput::Stored(StoredInput {
            reader,
            budget: budget.clone(),
        }));
    }
    let stored = part
        .digest
        .as_ref()
        .and_then(|d| Tap::new(&d.stored, d.combined.as_deref()))
        .map(|tap| {
            Box::new(StoredCheck {
                tap,
                budget: budget.clone(),
                meter: meter.cloned(),
            })
        });
    let unpacked = part
        .digest
        .as_ref()
        .and_then(|d| Tap::new(&d.unpacked, None));
    reader.tap = stored.as_ref().map(|check| check.tap.clone());
    let read = Arc::clone(&reader.read);
    let mut layers = part.layers.iter().copied();
    let measured = |remaining: usize| {
        if part.digest.as_ref().is_some_and(|d| remaining == d.inside) {
            unpacked.clone()
        } else {
            None
        }
    };
    let mut pipe = spawn_layer(reader, layers.next(), budget, measured(layers.len()), part)?;
    while let Some(layer) = layers.next() {
        // Only the outermost decoder reads the file: the budget is its.
        let inner = ReadBudget {
            max_read: u64::MAX,
            ..budget.clone()
        };
        pipe = spawn_layer(
            PipeReader(pipe),
            Some(layer),
            &inner,
            measured(layers.len()),
            part,
        )?;
    }
    Ok(PartInput::Decoded(DecodedInput {
        pipe,
        window: part.window,
        read,
        stored,
        unpacked,
    }))
}

fn spawn_layer(
    reader: impl Read + Send + 'static,
    layer: Option<Layer>,
    budget: &ReadBudget,
    tap: Option<Tap>,
    part: &Part,
) -> Result<PipeInput, ArchiveError> {
    if let (Some(Layer::Stream(format)), None) = (layer, &tap) {
        return PipeInput::spawn_reader(reader, format, budget, None);
    }
    let apple = match layer {
        Some(Layer::Apple(frame)) => Some(blocks::Reader::new(
            frame,
            part.blocks
                .clone()
                .expect("each Apple layer records its chunks"),
        )),
        _ => None,
    };
    // The index of an installer bounds the window of its large dictionaries.
    let setup = layer.is_some_and(|layer| layer.setup_header().is_some());
    let budget = &ReadBudget {
        recorded_size: part.known_end().filter(|_| setup).or(budget.recorded_size),
        ..budget.clone()
    };
    PipeInput::spawn_decoder(reader, budget, None, move |input, out, limits| {
        let mut measured;
        let sink: &mut dyn Write = match tap {
            Some(tap) => {
                measured = Measuring { out, tap };
                &mut measured
            }
            None => out,
        };
        match layer {
            Some(Layer::Stream(format)) => {
                decode_with(format, input, sink, limits, None, None, &mut |_| {})
            }
            Some(Layer::Apple(_)) => apple
                .expect("Apple layer above")
                .chunks(input, sink, limits),
            Some(Layer::SetupLzma) => setup_lzma(input, sink, limits),
            Some(Layer::SetupLzma2) => setup_lzma2(input, sink, limits),
            Some(Layer::NsisBzip2) => nsis_bzip2::decode(input, sink, limits),
            Some(Layer::NsisDeflate) => nsis_deflate::decode(input, sink, limits),
            None => copy(input, sink, limits),
        }
    })
}

/// Insert the absent eight-byte size field only in the decoder input.
/// The counters, window and progress refer to the real installer bytes.
pub(super) fn setup_lzma(
    input: &mut dyn Read,
    sink: &mut dyn Write,
    budget: &DecodeBudget<'_>,
) -> Result<Decoded, StreamFailure> {
    let mut header = [0xff; 13];
    if budget.max_input < 5 {
        return Err(StreamFailure::Limit {
            limit: budget.input_limit.into(),
        });
    }
    if let Err(e) = input.read_exact(&mut header[..5]) {
        return Err(if e.kind() == io::ErrorKind::UnexpectedEof {
            StreamFailure::Truncated
        } else {
            read_failure(e)
        });
    }
    let mut joined = header.as_slice().chain(input);
    let mut result = decode_with(
        StreamFormat::LzmaAlone,
        &mut joined,
        sink,
        &DecodeBudget {
            max_input: budget.max_input.saturating_add(8),
            ..*budget
        },
        None,
        None,
        &mut |_| {},
    )?;
    result.input_bytes = result
        .input_bytes
        .checked_sub(8)
        .ok_or(StreamFailure::Truncated)?;
    Ok(result)
}

/// Read the dictionary of an LZMA2 stream from the byte in front of it.
fn setup_lzma2(
    input: &mut dyn Read,
    sink: &mut dyn Write,
    budget: &DecodeBudget<'_>,
) -> Result<Decoded, StreamFailure> {
    let mut property = [0];
    let Some(max_input) = budget.max_input.checked_sub(1) else {
        return Err(StreamFailure::Limit {
            limit: budget.input_limit.into(),
        });
    };
    if let Err(e) = input.read_exact(&mut property) {
        return Err(if e.kind() == io::ErrorKind::UnexpectedEof {
            StreamFailure::Truncated
        } else {
            read_failure(e)
        });
    }
    let window = lzma2_window(property[0]).ok_or_else(|| StreamFailure::Damaged {
        detail: "the LZMA2 dictionary byte is invalid".into(),
    })?;
    let mut result = decode_with(
        StreamFormat::Lzma2Raw,
        input,
        sink,
        &DecodeBudget {
            max_input,
            ..*budget
        },
        Some(u64::from(window)),
        None,
        &mut |_| {},
    )?;
    result.input_bytes += 1;
    Ok(result)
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
                trailing: None,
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
