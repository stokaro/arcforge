//! bzip2 on several threads. The blocks of a stream do not depend on each
//! other, and each starts with the same 48 bits. A block can start at any
//! bit, and its data can hold these 48 bits by accident. So a found mark is
//! only a guess until the block before it ends there. Where that block goes
//! on, more data joins it. The ordinary decoder names the damage.

use std::collections::VecDeque;
use std::io::{self, BufRead as _, Read};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::thread::{self, Scope};
use std::time::Duration;

use bzip2::{Decompress, Status};

use super::super::{CHUNK, CopyError, Input, Output, Place, StreamFailure, copy_member};

const BLOCK: u64 = 0x3141_5926_5359;
const END: u64 = 0x1772_4538_5090;
const MARK: usize = 48;
/// A mark and the CRC after it.
const HEAD: usize = MARK + 32;

/// 900,000 symbols of at most 20 bits, with the tables before them.
const LONGEST_BLOCK: usize = 2300 * 1024 * 8;
/// Repeated bytes make a block of up to 46 MB. A thread stops at this size,
/// and the block decodes from its start for the output.
const LARGEST_RESULT: usize = 4 << 20;

/// For all decoders together.
const MAX_THREADS: usize = 16;
/// The decoder's 3.7 MB and two blocks that wait.
const THREAD_MEMORY: u64 = 14 << 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mark {
    Block,
    End,
}

impl Mark {
    fn bits(self) -> u64 {
        match self {
            Self::Block => BLOCK,
            Self::End => END,
        }
    }
}

/// The `count` bits at `bit`, at most 48, or None if they are not all there.
fn bits(bytes: &[u8], bit: usize, count: usize) -> Option<u64> {
    let mut window = [0; 8];
    let part = &bytes[(bit / 8).min(bytes.len())..bytes.len().min(bit / 8 + 8)];
    window[..part.len()].copy_from_slice(part);
    let window = u64::from_be_bytes(window) << (bit % 8);
    let window = window.checked_shr(64 - count as u32).unwrap_or(0);
    (bit + count <= bytes.len() * 8).then_some(window)
}

/// Whether two bytes can lie inside a mark.
static INSIDE: LazyLock<Vec<bool>> = LazyLock::new(|| {
    let mut inside = vec![false; 1 << 16];
    for mark in [BLOCK, END] {
        for after in 0..32 {
            inside[(mark >> after & 0xffff) as usize] = true;
        }
    }
    inside
});

/// The first mark at or after the bit `from`.
fn find(bytes: &[u8], from: usize) -> Option<(usize, Mark)> {
    let marks = |mut range: Range<usize>| {
        range.find_map(|bit| match bits(bytes, bit, MARK)? {
            BLOCK => Some((bit, Mark::Block)),
            END => Some((bit, Mark::End)),
            _ => None,
        })
    };
    let before = |at: usize| from.max((at - 4) * 8);
    let inside = &*INSIDE;
    // A mark covers at least five whole bytes after the one it starts in, so
    // a look at every fourth pair of bytes finds it.
    let mut at = from / 8 + 4;
    while let Some(pair) = bytes.get(at..at + 2) {
        if inside[usize::from(u16::from_be_bytes([pair[0], pair[1]]))]
            && let Some(found) = marks(before(at)..at * 8)
        {
            return Some(found);
        }
        at += 4;
    }
    marks(before(at)..bytes.len() * 8)
}

/// Bits from the first of a byte on. The rest of the last byte is zero.
#[derive(Clone, Default)]
struct Bits {
    bytes: Vec<u8>,
    count: usize,
}

impl Bits {
    fn push(&mut self, value: u64, count: usize) {
        for bit in (0..count).rev() {
            if self.count.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let last = self.bytes.last_mut().expect("just added");
            *last |= ((value >> bit & 1) as u8) << (7 - self.count % 8);
            self.count += 1;
        }
    }

    fn append(&mut self, from: &[u8], range: Range<usize>) {
        if range.is_empty() {
            return;
        }
        let mut at = range.start;
        // Up to a whole byte of the source, then up to one of the output.
        while at < range.end && !self.count.is_multiple_of(8) {
            self.push(bits(from, at, 1).unwrap_or(0), 1);
            at += 1;
        }
        let whole = (range.end - at) / 8;
        let source = &from[at / 8..];
        match at % 8 {
            0 => self.bytes.extend_from_slice(&source[..whole]),
            shift => self.bytes.extend(
                (source[..=whole].windows(2)).map(|pair| pair[0] << shift | pair[1] >> (8 - shift)),
            ),
        }
        self.count += whole * 8;
        at += whole * 8;
        self.push(bits(from, at, range.end - at).unwrap_or(0), range.end - at);
    }

    fn truncate(&mut self, count: usize) {
        self.bytes.truncate(count.div_ceil(8));
        if !count.is_multiple_of(8) {
            let last = self.bytes.last_mut().expect("it holds these bits");
            *last &= 0xff << (8 - count % 8);
        }
        self.count = count;
    }

    /// The CRC that the block records.
    fn crc(&self) -> u32 {
        bits(&self.bytes, MARK, 32).unwrap_or(0) as u32
    }
}

/// A stream up to the end of its first block.
fn start(level: u8, block: &Bits) -> Bits {
    let mut stream = Bits {
        bytes: Vec::with_capacity(block.bytes.len() + 16),
        count: 32,
    };
    stream.bytes.extend_from_slice(&[b'B', b'Z', b'h', level]);
    stream.append(&block.bytes, 0..block.count);
    stream
}

/// A stream of a block and the mark behind it.
fn until(level: u8, block: &Bits, end: Mark) -> Bits {
    let mut stream = start(level, block);
    stream.push(end.bits(), MARK);
    stream
}

enum Step {
    /// The block ends at the mark.
    Ends,
    /// The mark belongs to the data of the block.
    GoesOn,
    Damaged,
}

/// A decoder on its way through one block. It reads the whole block before
/// its first byte of output, so that byte shows where the block ends.
struct Probe {
    decoder: Decompress,
    read: usize,
    first: [u8; 1],
}

impl Probe {
    fn new() -> Self {
        #[cfg(test)]
        tests::PROBES.with(|count| count.set(count.get() + 1));
        Self {
            decoder: Decompress::new(false),
            read: 0,
            first: [0],
        }
    }

    /// Read on to a mark that starts at the bit `mark` of the stream.
    fn read(&mut self, stream: &[u8], mark: usize) -> Step {
        let end = mark.div_ceil(8);
        // The last byte comes alone: a block that ends without it ends before
        // the mark. The decoder itself reads some bytes ahead.
        for part in [end - 1, end] {
            while self.read < part {
                let input = &stream[self.read..part];
                let result = self.decoder.decompress(input, &mut self.first);
                let read = self.decoder.total_in() as usize;
                if result != Ok(Status::Ok) || read == self.read {
                    return Step::Damaged;
                }
                self.read = read;
                if self.decoder.total_out() > 0 {
                    return if read == end {
                        Step::Ends
                    } else {
                        Step::Damaged
                    };
                }
            }
        }
        Step::GoesOn
    }
}

enum Done {
    Data(Vec<u8>),
    /// The block has more than [`LARGEST_RESULT`] bytes. It does end at the
    /// mark, but its CRC is not checked yet.
    Large,
    GoesOn,
    Damaged,
}

/// Decode a stream of one block and the mark behind it.
fn decode(stream: &Bits) -> Done {
    let mut probe = Probe::new();
    match probe.read(&stream.bytes, stream.count - MARK) {
        Step::Ends => {}
        Step::GoesOn => return Done::GoesOn,
        Step::Damaged => return Done::Damaged,
    }
    let mut decoder = probe.decoder;
    let mut data = Vec::with_capacity(1 << 20);
    data.extend(probe.first);
    loop {
        if data.len() == data.capacity() {
            if data.len() >= LARGEST_RESULT {
                return Done::Large;
            }
            data.reserve(data.len());
        }
        let before = (decoder.total_in(), decoder.total_out());
        let rest = &stream.bytes[before.0 as usize..];
        match decoder.decompress_vec(rest, &mut data) {
            Ok(Status::Ok) if (decoder.total_in(), decoder.total_out()) != before => {}
            // It got past the CRC and read the mark.
            Ok(Status::Ok) if rest.is_empty() => return Done::Data(data),
            _ => return Done::Damaged,
        }
    }
}

struct Job {
    stream: Bits,
    done: SyncSender<Done>,
}

static THREADS: AtomicUsize = AtomicUsize::new(0);

/// The place of a thread among [`MAX_THREADS`].
struct Seat;

impl Seat {
    /// Every decoder may have one.
    fn take(first: bool) -> Option<Self> {
        let others = THREADS.fetch_add(1, Ordering::Relaxed);
        let seat = Self;
        (first || others < MAX_THREADS).then_some(seat)
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        THREADS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Threads that start one by one with the first blocks of a stream.
struct Pool<'scope, 'env> {
    scope: &'scope Scope<'scope, 'env>,
    limit: usize,
    running: usize,
    jobs: Sender<Job>,
    queue: Arc<Mutex<Receiver<Job>>>,
    stopped: Arc<AtomicBool>,
}

impl<'scope, 'env> Pool<'scope, 'env> {
    fn new(scope: &'scope Scope<'scope, 'env>, limit: usize) -> Self {
        let (jobs, queue) = mpsc::channel();
        Self {
            scope,
            limit,
            running: 0,
            jobs,
            queue: Arc::new(Mutex::new(queue)),
            stopped: Arc::default(),
        }
    }

    fn start(&mut self, stream: Bits) -> Receiver<Done> {
        if self.running < self.limit
            && let Some(seat) = Seat::take(self.running == 0)
        {
            let (queue, stopped) = (Arc::clone(&self.queue), Arc::clone(&self.stopped));
            let thread = thread::Builder::new().name("bzip2-block".into());
            let started = thread.spawn_scoped(self.scope, move || {
                let _seat = seat;
                loop {
                    let job = queue.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    match job {
                        Ok(job) if !stopped.load(Ordering::Relaxed) => {
                            let _ = job.done.send(decode(&job.stream));
                        }
                        _ => return,
                    }
                }
            });
            self.running += usize::from(started.is_ok());
        }
        let (done, result) = mpsc::sync_channel(1);
        if self.running == 0 {
            let _ = done.send(decode(&stream));
        } else {
            let _ = self.jobs.send(Job { stream, done });
        }
        result
    }
}

impl Drop for Pool<'_, '_> {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

/// How many threads may help with a stream.
fn threads(output: &Output<'_>) -> usize {
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let memory = output.budget.memory;
    let fits = |count: &usize| memory.limit_for(*count as u64 * THREAD_MEMORY).is_none();
    let count = (2..=cores.min(MAX_THREADS)).rev().find(fits);
    count.unwrap_or(0)
}

/// The compressed bytes of a stream that no block has taken yet.
struct Source<'s, 'a> {
    input: &'s mut Input<'a>,
    bytes: Vec<u8>,
    /// The first bit of the next block.
    start: usize,
    /// No mark starts between `start` and here.
    seen: usize,
    ended: bool,
}

impl Source<'_, '_> {
    fn more(&mut self) -> Result<(), StreamFailure> {
        let bytes = self.input.available()?;
        self.ended = bytes.is_empty();
        self.bytes.extend_from_slice(bytes);
        let count = bytes.len();
        self.input.consume(count);
        Ok(())
    }

    /// The bits at the start of the next block.
    fn head(&mut self, skip: usize, count: usize) -> Result<Option<u64>, StreamFailure> {
        loop {
            let head = bits(&self.bytes, self.start + skip, count);
            if head.is_some() || self.ended {
                return Ok(head);
            }
            self.more()?;
        }
    }

    fn take(&mut self, end: usize) -> Bits {
        let mut block = Bits::default();
        block.append(&self.bytes, self.start..end);
        self.bytes.drain(..end / 8);
        self.start = end % 8;
        self.seen = self.start + 1;
        block
    }

    /// Take the bits up to the next mark. None if there is no mark any more
    /// or it is too far away.
    fn block(&mut self) -> Result<Option<(Bits, Mark)>, StreamFailure> {
        loop {
            if let Some((at, mark)) = find(&self.bytes, self.seen) {
                return Ok(Some((self.take(at), mark)));
            }
            let searched = (self.bytes.len() * 8).saturating_sub(MARK - 1);
            self.seen = self.seen.max(searched);
            if self.ended || self.seen - self.start > LONGEST_BLOCK {
                return Ok(None);
            }
            self.more()?;
        }
    }
}

/// The rest of a stream from a block on, for the ordinary decoder.
struct Rest<'r, 's, 'a> {
    bits: Bits,
    source: &'r mut Source<'s, 'a>,
    failure: Option<StreamFailure>,
}

impl Read for Rest<'_, '_, '_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.bits.count < 8 && !self.source.ended {
            if let Err(failure) = self.source.more() {
                self.failure = Some(failure);
                return Err(io::Error::other("stream input stopped"));
            }
            let end = self.source.bytes.len() * 8;
            let more = self.source.take(end);
            self.bits.append(&more.bytes, 0..more.count);
        }
        // A part of a byte can be left at the end of the input. The rest of
        // it is missing, and no value for it would be right.
        let count = (self.bits.count / 8).min(buffer.len());
        buffer[..count].copy_from_slice(&self.bits.bytes[..count]);
        self.bits.bytes.drain(..count);
        self.bits.count -= count * 8;
        Ok(count)
    }
}

fn damaged() -> StreamFailure {
    // libbzip2 reports a CRC mismatch and invalid data with the same code.
    StreamFailure::damaged("the bzip2 data or one of its CRCs is invalid")
}

/// Decode from a damaged block on. The result is the reason.
fn fail(
    level: u8,
    block: &Bits,
    queue: &VecDeque<Pending>,
    source: &mut Source<'_, '_>,
    output: &mut Output<'_>,
) -> StreamFailure {
    let mut bits = start(level, block);
    for next in queue {
        bits.append(&next.block.bytes, 0..next.block.count);
    }
    let end = source.bytes.len() * 8;
    let more = source.take(end.max(source.start));
    bits.append(&more.bytes, 0..more.count);
    let mut rest = Rest {
        bits,
        source,
        failure: None,
    };
    let mut decoder = bzip2::read::BzDecoder::new(&mut rest);
    let copied = copy_member(&mut decoder, output, &mut |_| {});
    drop(decoder);
    match (rest.failure, copied) {
        (Some(failure), _) | (None, Err(CopyError::Stop(failure))) => failure,
        (None, Err(CopyError::Read(error))) if error.kind() == io::ErrorKind::UnexpectedEof => {
            StreamFailure::Truncated
        }
        _ => damaged(),
    }
}

struct Pending {
    block: Bits,
    end: Mark,
    done: Receiver<Done>,
}

fn wait(done: &Receiver<Done>, output: &Output<'_>) -> Result<Done, StreamFailure> {
    loop {
        match done.recv_timeout(Duration::from_millis(20)) {
            Ok(result) => return Ok(result),
            Err(RecvTimeoutError::Timeout) => output.check()?,
            // Without an answer the block decodes in this thread.
            Err(RecvTimeoutError::Disconnected) => return Ok(Done::GoesOn),
        }
    }
}

/// Decode one stream. The input is behind its signature, at `level`.
pub(super) fn stream(input: &mut Input<'_>, output: &mut Output<'_>) -> Result<(), StreamFailure> {
    let mut level = [0];
    input.read_exact_or_truncated(&mut level)?;
    rest(input, output, (level[0], 0, 0))
}

/// Decode a stream from a block on, which starts `bit` bits into the next
/// byte. `crc` is the CRC of the blocks before it.
pub(super) fn rest(
    input: &mut Input<'_>,
    output: &mut Output<'_>,
    (level, bit, crc): (u8, usize, u32),
) -> Result<(), StreamFailure> {
    let mut source = Source {
        input,
        bytes: Vec::new(),
        start: bit,
        seen: bit + 1,
        ended: false,
    };
    thread::scope(|scope| {
        let pool = Pool::new(scope, threads(output));
        blocks(level, crc, &mut source, pool, output)
    })
}

fn blocks(
    level: u8,
    mut crc: u32,
    source: &mut Source<'_, '_>,
    mut pool: Pool<'_, '_>,
    output: &mut Output<'_>,
) -> Result<(), StreamFailure> {
    let mut at = source.input.position * 8 + source.start as u64;
    let mut end = match source.head(0, MARK)? {
        Some(BLOCK) => Mark::Block,
        Some(END) => Mark::End,
        _ => {
            let nothing = (Bits::default(), VecDeque::new());
            return Err(fail(level, &nothing.0, &nothing.1, source, output));
        }
    };
    let mut queue: VecDeque<Pending> = VecDeque::new();
    // Why no more blocks come. The ones before it still count.
    let mut stopped: Option<Option<StreamFailure>> = None;
    // Somebody may want the start of the stream only.
    let mut ahead = 2;
    loop {
        while stopped.is_none()
            && queue.len() < ahead
            && queue.back().map_or(end, |last| last.end) == Mark::Block
        {
            match source.block() {
                Ok(Some((block, end))) => {
                    let done = pool.start(until(level, &block, end));
                    queue.push_back(Pending { block, end, done });
                }
                Ok(None) => stopped = Some(None),
                Err(failure) => stopped = Some(Some(failure)),
            }
        }
        let Some(next) = queue.pop_front() else {
            if end == Mark::End {
                let stored = source.head(MARK, 32)?.ok_or(StreamFailure::Truncated)?;
                let behind = (source.start + HEAD).div_ceil(8);
                source.input.unread(&source.bytes[behind..]);
                return if stored == u64::from(crc) {
                    Ok(())
                } else {
                    Err(damaged())
                };
            }
            return Err(match stopped.flatten() {
                Some(failure) => failure,
                None => fail(level, &Bits::default(), &queue, source, output),
            });
        };
        let mut block = next.block;
        end = next.end;
        let mut done = wait(&next.done, output)?;
        if matches!(done, Done::GoesOn)
            && join(level, (&mut block, &mut end), &mut queue, source, output)?
        {
            done = decode(&until(level, &block, end));
        }
        if matches!(done, Done::GoesOn | Done::Damaged) {
            return Err(fail(level, &block, &queue, source, output));
        }
        // The one before it is sound, so this block does start here.
        output.point(at / 8, || Place::Bzip2 {
            bit: (at % 8) as u8,
            level,
            crc,
        });
        at += block.count as u64;
        match done {
            Done::Data(data) => {
                for chunk in data.chunks(CHUNK) {
                    output.write(chunk)?;
                }
            }
            _ => large(level, &block, output)?,
        }
        crc = crc.rotate_left(1) ^ block.crc();
        ahead = (ahead + 2).min(2 * pool.running.max(1));
    }
}

/// Join the pieces of a block whose data holds marks, up to its end. One
/// decoder goes through all of them, so their number does not matter.
fn join(
    level: u8,
    (block, end): (&mut Bits, &mut Mark),
    queue: &mut VecDeque<Pending>,
    source: &mut Source<'_, '_>,
    output: &Output<'_>,
) -> Result<bool, StreamFailure> {
    let mut probe = Probe::new();
    let mut stream = start(level, block);
    loop {
        output.check()?;
        let mark = stream.count;
        stream.push(end.bits(), MARK);
        match probe.read(&stream.bytes, mark) {
            Step::Ends => return Ok(true),
            Step::Damaged => return Ok(false),
            Step::GoesOn => {}
        }
        stream.truncate(mark);
        let (more, next) = match queue.pop_front() {
            Some(next) => (next.block, next.end),
            None if block.count > LONGEST_BLOCK => return Ok(false),
            None => match source.block()? {
                Some(next) => next,
                None => return Ok(false),
            },
        };
        block.append(&more.bytes, 0..more.count);
        stream.append(&more.bytes, 0..more.count);
        *end = next;
    }
}

/// Decode a block again, for the output.
fn large(level: u8, block: &Bits, output: &mut Output<'_>) -> Result<(), StreamFailure> {
    // The CRC of a stream with one block is that of the block.
    let mut stream = until(level, block, Mark::End);
    stream.push(u64::from(block.crc()), 32);
    let mut decoder = bzip2::read::BzDecoder::new(&*stream.bytes);
    match copy_member(&mut decoder, output, &mut |_| {}) {
        Ok(_) => Ok(()),
        Err(CopyError::Stop(failure)) => Err(failure),
        Err(CopyError::Read(_)) => Err(damaged()),
    }
}

#[cfg(test)]
mod tests;
