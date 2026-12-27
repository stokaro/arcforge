//! Where TAR bytes come from: a raw `.tar` file read with seeks, or the
//! decoded bytes of a compressed TAR, produced by the stream decoder on its
//! own thread and read forward only.
//!
//! The compressed side reuses [`stream::decode_with`](crate::archive::stream::decode_with)
//! unchanged: the decoder writes into a channel, so the codec, its member
//! handling and its checks (gzip CRC-32 and ISIZE, XZ checks and index,
//! lzip trailers, Zstandard checksums) are the ones a single-file stream
//! uses. The reader sees the outer stream's own result once it has read the
//! last decoded byte.
//!
//! The reader never waits on the decoder without looking at cancellation
//! and the deadline: a decoder blocked in a slow or stalled read of the
//! file cannot hold the open, and a canceled open returns while that read
//! is still in the operating system. The decoder thread then ends at its
//! next check or write and closes its handle of the file.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::super::source::ReadMeter;
use super::super::stream::{
    DecodeBudget, Decoded, Point, Points, StreamFailure, StreamFormat, decode_part, decode_with,
};
use super::super::{ArchiveError, CancellationToken, DecoderMemory};

/// A forward reader of TAR bytes with the position it has reached.
pub(in crate::archive) trait TarInput {
    /// Read up to `buffer.len()` bytes; 0 at the end of the TAR bytes.
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, ArchiveError>;

    /// Move forward `count` bytes without returning them. Returns how many
    /// were passed, fewer only at the end.
    fn skip(&mut self, count: u64) -> Result<u64, ArchiveError>;

    /// Bytes passed so far.
    fn position(&self) -> u64;

    /// Bytes of the source file read so far, for progress: the compressed
    /// bytes of a compressed TAR.
    fn source_position(&self) -> u64;

    /// Fail when the work was canceled, for loops over bytes already read.
    fn check(&self) -> Result<(), ArchiveError>;

    /// The most bytes one [`Self::skip`] should pass, so that a caller
    /// passing a large member can report progress and see cancellation
    /// between steps. A skip that only seeks needs no steps.
    fn skip_step(&self) -> u64 {
        u64::MAX
    }

    /// Take the CRC-32 of the bytes passed from here on. Only a file that is
    /// a compressed TAR does, where every byte comes by anyway.
    fn start_sum(&mut self) -> bool {
        false
    }

    /// The CRC-32 since [`Self::start_sum`].
    fn sum(&mut self) -> Option<u32> {
        None
    }

    /// Fill `buffer`, or return how many bytes there were before the end.
    fn read_full(&mut self, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let mut filled = 0;
        while filled < buffer.len() {
            let count = self.read(&mut buffer[filled..])?;
            if count == 0 {
                break;
            }
            filled += count;
        }
        Ok(filled)
    }
}

/// The limits a read of the source runs under.
#[derive(Clone, Debug)]
pub(in crate::archive) struct ReadBudget {
    /// Bytes read from the file, compressed bytes for a compressed TAR.
    pub max_read: u64,
    pub read_limit: String,
    pub deadline: Option<Instant>,
    pub time_limit: String,
    pub cancel: CancellationToken,
    /// What a decoder of a compressed TAR may take.
    pub memory: DecoderMemory,
    /// The decoded TAR's size where the stream records it.
    pub recorded_size: Option<u64>,
}

impl ReadBudget {
    /// The same limits for a decoder.
    fn decoding(&self) -> DecodeBudget<'_> {
        DecodeBudget {
            max_output: u64::MAX,
            output_limit: "decoded archive bytes",
            max_input: self.max_read,
            input_limit: &self.read_limit,
            deadline: self.deadline,
            time_limit: &self.time_limit,
            cancel: &self.cancel,
            memory: self.memory,
            recorded_size: self.recorded_size,
        }
    }

    fn check(&self) -> Result<(), ArchiveError> {
        self.cancel.check()?;
        if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(ArchiveError::LimitExceeded(self.time_limit.clone()));
        }
        Ok(())
    }
}

/// A raw TAR file. Seeks pass data without reading it, so listing reads
/// only headers. Every read names its offset, so a seek costs no call.
pub(in crate::archive) struct FileInput {
    file: File,
    length: u64,
    position: u64,
    read: u64,
    budget: ReadBudget,
    /// Where an open adds each read as it is made, so a failed open is
    /// charged what it read.
    meter: Option<ReadMeter>,
    /// Bytes read ahead of the position, from `ahead_at` on. A seek drops
    /// them, so what a member's reads take comes from the file when the
    /// member comes up.
    ahead: Vec<u8>,
    ahead_at: u64,
    /// The caller reads every byte before this offset, in order, from the
    /// position on: a read may take up to [`READ_AHEAD`] bytes of them at
    /// once. Nothing after it is read ahead.
    reading_to: u64,
    /// Read ahead of a header after a small member: see
    /// [`FileInput::read_headers_ahead`].
    headers_ahead: bool,
    /// Bytes skipped since the last read.
    passed: u64,
}

/// The most bytes one read takes ahead of what the caller asked for,
/// within [`FileInput::read_through`].
const READ_AHEAD: usize = 256 * 1024;

/// The most bytes a listing reads ahead of a header, and the largest member
/// data after which it does.
const HEADER_AHEAD: u64 = 64 * 1024;

impl FileInput {
    pub(in crate::archive) fn new(
        file: File,
        length: u64,
        budget: ReadBudget,
    ) -> Result<Self, ArchiveError> {
        Ok(Self {
            file,
            length,
            position: 0,
            read: 0,
            budget,
            meter: None,
            ahead: Vec::new(),
            ahead_at: 0,
            reading_to: 0,
            headers_ahead: false,
            passed: 0,
        })
    }

    /// Read up to [`HEADER_AHEAD`] bytes at once where a header follows
    /// member data of at most that size, so that a listing reads the headers
    /// of small members in one read instead of one each, and only the
    /// header after a large member. Only work without a read limit, which
    /// is all work the user starts, reads ahead: an open with a limit, such
    /// as a preview's, reads the headers alone, so what it reads, and
    /// whether it stays within the limit, is what it was.
    pub(in crate::archive) fn read_headers_ahead(&mut self) {
        self.headers_ahead = true;
    }

    /// Say that the caller reads every byte from the position up to `end`
    /// in order next, so that a member's header and data come in one read
    /// instead of a read each. The next seek ends it.
    pub(in crate::archive) fn read_through(&mut self, end: u64) {
        self.reading_to = end.min(self.length);
    }

    /// Read into `buffer` from the file at `at`. Returns the bytes read,
    /// fewer only where the system reads fewer, and 0 at the file's end.
    fn read_file(file: &File, at: u64, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            match read_at(file, buffer, at) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                result => return result,
            }
        }
    }

    /// Note `count` bytes read from the file.
    fn charge(&mut self, count: usize) {
        self.read += count as u64;
        if let Some(meter) = &self.meter {
            meter.add(count as u64);
        }
    }

    /// Add each read to `meter` as well.
    pub(in crate::archive) fn metered(mut self, meter: &ReadMeter) -> Self {
        self.meter = Some(meter.clone());
        self
    }

    /// Bytes read from the file so far.
    pub(in crate::archive) fn bytes_read(&self) -> u64 {
        self.read
    }

    /// Where the next read starts.
    pub(in crate::archive) fn position_in_file(&self) -> u64 {
        self.position
    }

    /// Read `buffer.len()` bytes at `offset`, under the budget.
    pub(in crate::archive) fn read_exact_at(
        &mut self,
        offset: u64,
        buffer: &mut [u8],
    ) -> Result<(), ArchiveError> {
        self.seek_to(offset)?;
        if self.read_full(buffer)? != buffer.len() {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(())
    }

    /// Go to `offset`, before or after the current position.
    pub(in crate::archive) fn seek_to(&mut self, offset: u64) -> Result<(), ArchiveError> {
        if offset > self.length {
            return Err(ArchiveError::InvalidArchive(
                "the TAR file ends before an entry it lists".into(),
            ));
        }
        // What was read ahead is not used after a seek: a header checked
        // there is read from the file again.
        self.ahead.clear();
        self.reading_to = 0;
        self.position = offset;
        Ok(())
    }
}

/// Read at `offset` without moving a position another reader relies on.
#[cfg(unix)]
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, offset)
}

/// Read at `offset`. Windows moves the handle's position too, which no
/// reader of this handle relies on.
#[cfg(windows)]
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buffer, offset)
}

#[cfg(not(any(unix, windows)))]
fn read_at(mut file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    file.seek(SeekFrom::Start(offset))?;
    file.read(buffer)
}

impl TarInput for FileInput {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        self.budget.check()?;
        let left = self.length.saturating_sub(self.position);
        let wanted = (buffer.len() as u64).min(left) as usize;
        if wanted == 0 {
            return Ok(0);
        }
        let passed = std::mem::take(&mut self.passed);
        // What an earlier read took ahead.
        if let Some(offset) = self.position.checked_sub(self.ahead_at)
            && let Ok(offset) = usize::try_from(offset)
            && let Some(held) = self.ahead.get(offset..)
            && !held.is_empty()
        {
            let count = wanted.min(held.len());
            buffer[..count].copy_from_slice(&held[..count]);
            self.position += count as u64;
            return Ok(count);
        }
        if self.read.saturating_add(wanted as u64) > self.budget.max_read {
            return Err(ArchiveError::LimitExceeded(self.budget.read_limit.clone()));
        }
        // Take more than asked only of the bytes the caller said it reads,
        // or ahead of a header after a small member, and only what the read
        // budget still allows.
        let left_in_budget = self.budget.max_read.saturating_sub(self.read);
        let ahead = if self.reading_to > self.position {
            (self.reading_to - self.position).min(READ_AHEAD as u64)
        } else if self.headers_ahead && passed <= HEADER_AHEAD && left_in_budget > u64::MAX / 2 {
            left.min(HEADER_AHEAD)
        } else {
            0
        }
        .min(left_in_budget) as usize;
        let count = if ahead > wanted {
            self.ahead.resize(ahead, 0);
            let count = Self::read_file(&self.file, self.position, &mut self.ahead)?;
            self.ahead.truncate(count);
            self.ahead_at = self.position;
            self.charge(count);
            let given = count.min(wanted);
            buffer[..given].copy_from_slice(&self.ahead[..given]);
            given
        } else {
            let count = Self::read_file(&self.file, self.position, &mut buffer[..wanted])?;
            self.charge(count);
            count
        };
        if count == 0 {
            // The file is shorter than when it was opened.
            return Err(ArchiveError::SourceChanged);
        }
        self.position += count as u64;
        Ok(count)
    }

    fn skip(&mut self, count: u64) -> Result<u64, ArchiveError> {
        self.budget.check()?;
        let step = count.min(self.length.saturating_sub(self.position));
        self.position += step;
        self.passed = self.passed.saturating_add(step);
        Ok(step)
    }

    fn position(&self) -> u64 {
        self.position
    }

    fn source_position(&self) -> u64 {
        self.position
    }

    fn check(&self) -> Result<(), ArchiveError> {
        self.budget.check()
    }
}

/// Decoded bytes per message from the decoder thread.
const PIPE_CHUNK: usize = 64 * 1024;
/// Messages in flight: at most this many chunks wait in memory.
const PIPE_DEPTH: usize = 8;
/// How long the reader waits for the decoder before it looks at
/// cancellation and the deadline again.
const WAIT_STEP: Duration = Duration::from_millis(20);
/// Decoded bytes one skip passes: 16 chunks, a few milliseconds of decoding.
const SKIP_STEP: u64 = 1024 * 1024;

#[cfg(test)]
thread_local! {
    /// The decoder threads that this thread has started.
    pub(in crate::archive) static THREADS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

enum Message {
    Data(Chunk),
    /// The decode ended: its result, which covers the outer stream's check.
    End(Result<Decoded, StreamFailure>),
}

#[derive(Default)]
struct Chunk {
    bytes: Vec<u8>,
    /// Their CRC-32, if the reader can ask for one. The decoder takes it,
    /// because it has the bytes in its cache, and a listing does not read
    /// most of them.
    sum: Option<crc32fast::Hasher>,
}

/// The decoder's sink: collects decoded bytes into chunks and sends them.
/// A closed channel means the reader stopped, which ends the decode.
struct PipeWriter {
    buffer: Vec<u8>,
    sums: bool,
    sender: SyncSender<Message>,
}

impl PipeWriter {
    fn send(&mut self) -> io::Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let bytes = std::mem::replace(&mut self.buffer, Vec::with_capacity(PIPE_CHUNK));
        let sum = self.sums.then(|| {
            let mut sum = crc32fast::Hasher::new();
            sum.update(&bytes);
            sum
        });
        self.sender
            .send(Message::Data(Chunk { bytes, sum }))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "the archive reader stopped"))
    }
}

impl Write for PipeWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let room = PIPE_CHUNK - self.buffer.len();
        let taken = bytes.len().min(room);
        self.buffer.extend_from_slice(&bytes[..taken]);
        if self.buffer.len() == PIPE_CHUNK {
            self.send()?;
        }
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.send()
    }
}

/// Keeps up to `most` decoded bytes, and ends the decode after them.
struct ShortWriter {
    bytes: Vec<u8>,
    most: usize,
}

impl Write for ShortWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let taken = bytes.len().min(self.most - self.bytes.len());
        if taken == 0 && !bytes.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "the archive reader stopped",
            ));
        }
        self.bytes.extend_from_slice(&bytes[..taken]);
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Counts what the decoder read from the file.
struct Counted<R> {
    file: R,
    read: Arc<AtomicU64>,
    meter: Option<ReadMeter>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.file.read(buffer)?;
        self.read.fetch_add(count as u64, Ordering::Relaxed);
        if let Some(meter) = &self.meter {
            meter.add(count as u64);
        }
        Ok(count)
    }
}

/// The decoded bytes of a compressed TAR, read forward once.
pub(in crate::archive) struct PipeInput {
    receiver: Option<Receiver<Message>>,
    thread: Option<JoinHandle<()>>,
    chunk: Chunk,
    at: usize,
    position: u64,
    /// Where in the decoded bytes the decode started.
    started: u64,
    /// Whether the reader can ask for the CRC-32 of a range.
    sums: bool,
    /// The CRC-32 of the bytes passed since the reader asked for it.
    sum: Option<crc32fast::Hasher>,
    /// The decode's result, once the last decoded byte was read.
    ended: Option<Result<Decoded, StreamFailure>>,
    read: Arc<AtomicU64>,
    /// Cancellation and the deadline, which the reader checks itself while
    /// it waits for the decoder.
    budget: ReadBudget,
}

impl PipeInput {
    /// Start decoding an open file from its start.
    pub(in crate::archive) fn spawn(
        file: File,
        format: StreamFormat,
        budget: &ReadBudget,
        dictionary_window: Option<u64>,
    ) -> Result<Self, ArchiveError> {
        Self::spawn_metered(file, format, budget, dictionary_window, None)
    }

    /// As [`Self::spawn`], adding each compressed read to `meter` as well.
    pub(in crate::archive) fn spawn_metered(
        file: File,
        format: StreamFormat,
        budget: &ReadBudget,
        dictionary_window: Option<u64>,
        meter: Option<&ReadMeter>,
    ) -> Result<Self, ArchiveError> {
        Self::spawn_part(file, format, budget, dictionary_window, (None, None), meter)
    }

    /// Start decoding an open file at `from`, or at its start without one,
    /// and note in `points` where later decodes can start.
    pub(in crate::archive) fn spawn_part(
        mut file: File,
        format: StreamFormat,
        budget: &ReadBudget,
        dictionary_window: Option<u64>,
        (from, points): (Option<Point>, Option<Arc<Points>>),
        meter: Option<&ReadMeter>,
    ) -> Result<Self, ArchiveError> {
        let (start, output) = from.as_ref().map_or((0, 0), |at| (at.input, at.output));
        file.seek(SeekFrom::Start(start))?;
        #[cfg(test)]
        let file = super::tests::progress::observe_file_reads(file);
        let mut pipe = Self::spawn_with(file, budget, meter, true, move |input, sink, budget| {
            decode_part(
                format,
                input,
                sink,
                budget,
                dictionary_window,
                from.as_ref(),
                points.as_deref(),
            )
        })?;
        pipe.position = output;
        pipe.started = output;
        Ok(pipe)
    }

    /// Start decoding the compressed bytes `file` reads from where it is.
    pub(in crate::archive) fn spawn_reader(
        file: impl Read + Send + 'static,
        format: StreamFormat,
        budget: &ReadBudget,
        meter: Option<&ReadMeter>,
    ) -> Result<Self, ArchiveError> {
        Self::spawn_decoder(file, budget, meter, move |input, sink, budget| {
            decode_with(format, input, sink, budget, None, None, &mut |_| {})
        })
    }

    /// Decode a short stream on this thread, up to `most` bytes of it. A thread
    /// takes longer to start than such a stream takes to decode.
    pub(in crate::archive) fn decode_short(
        file: impl Read,
        format: StreamFormat,
        budget: &ReadBudget,
        most: usize,
    ) -> Self {
        let read = Arc::new(AtomicU64::new(0));
        let mut input = Counted {
            file,
            read: Arc::clone(&read),
            meter: None,
        };
        let mut sink = ShortWriter {
            bytes: Vec::new(),
            most,
        };
        let budget = budget.clone();
        let result = decode_with(
            format,
            &mut input,
            &mut sink,
            &budget.decoding(),
            None,
            None,
            &mut |_| {},
        );
        Self {
            receiver: None,
            thread: None,
            chunk: Chunk {
                bytes: sink.bytes,
                sum: None,
            },
            at: 0,
            position: 0,
            started: 0,
            sums: false,
            sum: None,
            ended: Some(result),
            read,
            budget,
        }
    }

    /// Start `decoder` on its own thread: it reads the bytes of `file`,
    /// writes what they decode to and keeps to the budget it is given.
    pub(in crate::archive) fn spawn_decoder(
        file: impl Read + Send + 'static,
        budget: &ReadBudget,
        meter: Option<&ReadMeter>,
        decoder: impl FnOnce(
            &mut dyn Read,
            &mut dyn Write,
            &DecodeBudget<'_>,
        ) -> Result<Decoded, StreamFailure>
        + Send
        + 'static,
    ) -> Result<Self, ArchiveError> {
        Self::spawn_with(file, budget, meter, false, decoder)
    }

    /// With `sums`, the decoder takes the CRC-32 of what it sends.
    fn spawn_with(
        file: impl Read + Send + 'static,
        budget: &ReadBudget,
        meter: Option<&ReadMeter>,
        sums: bool,
        decoder: impl FnOnce(
            &mut dyn Read,
            &mut dyn Write,
            &DecodeBudget<'_>,
        ) -> Result<Decoded, StreamFailure>
        + Send
        + 'static,
    ) -> Result<Self, ArchiveError> {
        let meter = meter.cloned();
        let (sender, receiver) = mpsc::sync_channel(PIPE_DEPTH);
        let read = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&read);
        // The thread stops when the caller cancels, or at its next write
        // once this input is dropped and the channel is closed.
        let limits = budget.clone();
        #[cfg(test)]
        THREADS.set(THREADS.get() + 1);
        let thread = thread::Builder::new()
            .name("archive-decode".into())
            .spawn(move || {
                let mut writer = PipeWriter {
                    buffer: Vec::with_capacity(PIPE_CHUNK),
                    sums,
                    sender: sender.clone(),
                };
                let mut input = Counted {
                    file,
                    read: counter,
                    meter,
                };
                let result = decoder(&mut input, &mut writer, &limits.decoding());
                // Bytes decoded before a failure still reach the reader, so
                // the members before the damage read and check normally.
                let _ = writer.send();
                // The reader may be gone already; then nobody needs it.
                let _ = sender.send(Message::End(result));
            })
            .map_err(|error| ArchiveError::Io(format!("could not start the decoder: {error}")))?;
        Ok(Self {
            receiver: Some(receiver),
            thread: Some(thread),
            chunk: Chunk::default(),
            at: 0,
            position: 0,
            started: 0,
            sums,
            sum: None,
            ended: None,
            read,
            budget: budget.clone(),
        })
    }

    /// Where in the decoded bytes the decode started: 0 for a whole decode.
    pub(in crate::archive) fn started(&self) -> u64 {
        self.started
    }

    /// Pass `count` bytes of the chunk.
    fn pass(&mut self, count: usize) {
        if let Some(sum) = &mut self.sum {
            match &self.chunk.sum {
                Some(whole) if count == self.chunk.bytes.len() => sum.combine(whole),
                _ => sum.update(&self.chunk.bytes[self.at..self.at + count]),
            }
        }
        self.at += count;
        self.position += count as u64;
    }

    /// Compressed bytes the decoder has read.
    pub(in crate::archive) fn bytes_read(&self) -> u64 {
        self.read.load(Ordering::Relaxed)
    }

    /// Read to the end and return the outer stream's result: whether every
    /// byte decoded and its check passed. The bytes not read yet are
    /// passed over.
    pub(in crate::archive) fn finish(
        &mut self,
    ) -> Result<Result<Decoded, StreamFailure>, ArchiveError> {
        loop {
            if self.at < self.chunk.bytes.len() {
                self.position += (self.chunk.bytes.len() - self.at) as u64;
                self.at = self.chunk.bytes.len();
            }
            if let Some(result) = &self.ended {
                return Ok(result.clone());
            }
            self.next_chunk()?;
        }
    }

    /// The error a read past the decoded bytes gets: none when the decode
    /// ended well, or when only data after the stream is wrong, which says
    /// nothing about the bytes decoded.
    fn ended_error(&self) -> Option<ArchiveError> {
        match &self.ended {
            Some(Err(StreamFailure::TrailingData { .. }) | Ok(_)) | None => None,
            Some(Err(failure)) => Some(failure.clone().into()),
        }
    }

    fn next_chunk(&mut self) -> Result<(), ArchiveError> {
        let Some(receiver) = &self.receiver else {
            return Ok(());
        };
        // The decoder checks cancellation itself, but not while a read of
        // the file blocks it: the wait does, so that a canceled open
        // returns now and leaves the decoder to end after that read.
        let message = loop {
            match receiver.recv_timeout(WAIT_STEP) {
                Ok(message) => break Ok(message),
                Err(RecvTimeoutError::Timeout) => self.budget.check()?,
                Err(RecvTimeoutError::Disconnected) => break Err(()),
            }
        };
        match message {
            Ok(Message::Data(chunk)) => {
                self.chunk = chunk;
                self.at = 0;
            }
            Ok(Message::End(result)) => {
                self.ended = Some(result);
                self.receiver = None;
                if let Some(thread) = self.thread.take() {
                    let _ = thread.join();
                }
            }
            Err(_) => {
                self.ended = Some(Err(StreamFailure::Io {
                    detail: "the decoder stopped".into(),
                }));
                self.receiver = None;
            }
        }
        Ok(())
    }
}

impl TarInput for PipeInput {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        while self.at == self.chunk.bytes.len() {
            if self.ended.is_some() {
                // The decoded bytes are complete only when the outer stream
                // is: a failure is the failure of whatever was being read.
                return match self.ended_error() {
                    None => Ok(0),
                    Some(error) => Err(error),
                };
            }
            self.next_chunk()?;
        }
        let count = buffer.len().min(self.chunk.bytes.len() - self.at);
        buffer[..count].copy_from_slice(&self.chunk.bytes[self.at..self.at + count]);
        self.pass(count);
        Ok(count)
    }

    fn skip(&mut self, count: u64) -> Result<u64, ArchiveError> {
        let mut left = count;
        while left > 0 {
            if self.at == self.chunk.bytes.len() {
                self.budget.check()?;
                if self.ended.is_some() {
                    return match self.ended_error() {
                        None => Ok(count - left),
                        Some(error) => Err(error),
                    };
                }
                self.next_chunk()?;
                continue;
            }
            let step = left.min((self.chunk.bytes.len() - self.at) as u64);
            self.pass(step as usize);
            left -= step;
        }
        Ok(count)
    }

    fn position(&self) -> u64 {
        self.position
    }

    fn source_position(&self) -> u64 {
        self.bytes_read()
    }

    fn check(&self) -> Result<(), ArchiveError> {
        self.budget.check()
    }

    fn skip_step(&self) -> u64 {
        SKIP_STEP
    }

    fn start_sum(&mut self) -> bool {
        self.sum = self.sums.then(crc32fast::Hasher::new);
        self.sums
    }

    fn sum(&mut self) -> Option<u32> {
        self.sum.take().map(crc32fast::Hasher::finalize)
    }
}

impl Drop for PipeInput {
    fn drop(&mut self) {
        // Closing the channel stops the decoder at its next write. Do not
        // wait for it: a blocked file read could delay that.
        self.receiver = None;
        drop(self.thread.take());
    }
}
