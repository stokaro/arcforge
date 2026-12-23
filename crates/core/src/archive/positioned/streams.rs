//! Hand a large file to a program while it is decoded. A program that reads
//! in order needs no private copy, and it gets the first bytes at once. One
//! that jumps needs a copy from [`FolderReaders`](super::FolderReaders).

use std::collections::VecDeque;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::archive::{ArchiveError, CancellationToken};

/// How much of a file a stream keeps in memory.
#[derive(Clone, Copy, Debug)]
pub struct StreamWindow {
    /// What stays behind the last read, for reads that arrive out of order.
    pub behind: usize,
    /// The decoder works this far ahead of the program and then waits.
    pub ahead: usize,
}

/// A stream without reads for this long gives way to another one.
const IDLE: Duration = Duration::from_secs(1);

/// Nobody wakes a waiting read that is canceled. Look at it this often.
const CANCEL_POLL: Duration = Duration::from_millis(25);

struct Window<E> {
    /// The offset of the first byte in `data`.
    start: u64,
    data: VecDeque<u8>,
    /// Bytes that the decoder repeats after a new start.
    skip: u64,
    /// The checked end of the file, or why it never came.
    end: Option<Result<(), E>>,
    closed: bool,
    read: Instant,
}

/// The decoded bytes between a decoder thread and the reads of one file.
struct Pipe<E> {
    window: Mutex<Window<E>>,
    changed: Condvar,
    cancel: CancellationToken,
    size: StreamWindow,
    error: fn(ArchiveError) -> E,
}

fn ended_early() -> ArchiveError {
    ArchiveError::InvalidArchive("A file ended before its recorded size.".into())
}

impl<E: Clone> Pipe<E> {
    fn new(size: StreamWindow, start: u64, error: fn(ArchiveError) -> E) -> Self {
        Self {
            size,
            window: Mutex::new(Window {
                start,
                data: VecDeque::new(),
                skip: 0,
                end: None,
                closed: false,
                read: Instant::now(),
            }),
            changed: Condvar::new(),
            cancel: CancellationToken::new(),
            error,
        }
    }

    fn window(&self) -> MutexGuard<'_, Window<E>> {
        self.window.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Read `len` bytes of a file of `size` bytes, or None if they are not
    /// near the last read. The end of the file waits for its checksum.
    fn read(
        &self,
        at: u64,
        len: usize,
        size: u64,
        cancel: &CancellationToken,
    ) -> Result<Option<Vec<u8>>, E> {
        let end = at + len as u64;
        let mut window = self.window();
        loop {
            if cancel.is_cancelled() {
                return Err((self.error)(ArchiveError::Cancelled));
            }
            window.read = Instant::now();
            let reach = window.start + (self.size.behind + self.size.ahead) as u64;
            if window.closed || at < window.start || end > reach {
                return Ok(None);
            }
            let ready = end <= window.start + window.data.len() as u64;
            match &window.end {
                Some(Ok(())) if !ready => return Err((self.error)(ended_early())),
                Some(Err(error)) if !ready || end == size => return Err(error.clone()),
                None if !ready || end == size => {}
                _ => break,
            }
            window = self
                .changed
                .wait_timeout(window, CANCEL_POLL)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        let from = (at - window.start) as usize;
        let mut bytes = Vec::with_capacity(len);
        bytes.extend(window.data.range(from..from + len));
        let old = (from + len).saturating_sub(self.size.behind);
        window.data.drain(..old);
        window.start += old as u64;
        self.changed.notify_all();
        Ok(Some(bytes))
    }

    /// The decoder starts the file again. What it sent already is right.
    fn restart(&self) {
        let mut window = self.window();
        window.skip = window.start + window.data.len() as u64;
    }

    fn finish(&self, end: Result<(), E>) {
        self.window().end = Some(end);
        self.changed.notify_all();
    }

    fn close(&self) {
        self.window().closed = true;
        self.cancel.cancel();
        self.changed.notify_all();
    }

    /// How long nobody has read, or None if the decoder is not in use.
    fn idle(&self) -> Option<Duration> {
        let window = self.window();
        (!window.closed && window.end.is_none()).then(|| window.read.elapsed())
    }
}

/// Where a decoder writes.
struct Input<'a, E>(&'a Pipe<E>);

impl<E: Clone> Write for Input<'_, E> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut window = self.0.window();
        let known = usize::try_from(window.skip)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        if known > 0 {
            window.skip -= known as u64;
            return Ok(known);
        }
        let most = self.0.size.behind + self.0.size.ahead;
        window = self
            .0
            .changed
            .wait_while(window, |w| !w.closed && w.data.len() >= most)
            .unwrap_or_else(|e| e.into_inner());
        if window.closed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let count = bytes.len().min(most - window.data.len());
        window.data.extend(&bytes[..count]);
        self.0.changed.notify_all();
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What a decoder gets for one file.
pub struct StreamOutput<E>(Arc<Pipe<E>>);

impl<E: Clone> StreamOutput<E> {
    /// Canceled when nobody reads the file any more.
    pub fn cancel(&self) -> &CancellationToken {
        &self.0.cancel
    }

    /// Takes the file from its first byte. Ask again to repeat the same file
    /// from the start. The program does not notice.
    pub fn from_start(&self) -> impl Write + '_ {
        self.0.restart();
        Input(&self.0)
    }
}

/// One file on its way from a decoder. Dropping it ends the decoder.
pub struct FolderStream<E: Clone>(Arc<Pipe<E>>);

impl<E: Clone> FolderStream<E> {
    /// Read `len` bytes of a file of `size` bytes, or None if they are not
    /// near the last read. Such a read needs a copy of the file. The end of
    /// the file waits for its checksum.
    pub fn read(
        &self,
        at: u64,
        len: usize,
        size: u64,
        cancel: &CancellationToken,
    ) -> Result<Option<Vec<u8>>, E> {
        self.0.read(at, len, size, cancel)
    }
}

impl<E: Clone> Drop for FolderStream<E> {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// A pipe and the thread that fills it.
type Running<E> = (Arc<Pipe<E>>, JoinHandle<()>);

/// The files of one archive folder that are decoded for a program at the
/// moment. `E` is the error that the program gets.
pub struct FolderStreams<E: Clone + Send + 'static> {
    running: Mutex<Vec<Running<E>>>,
    count: usize,
    window: StreamWindow,
    error: fn(ArchiveError) -> E,
}

impl<E: Clone + Send + 'static> FolderStreams<E> {
    /// Each stream keeps a decoder, so `count` should leave one for the
    /// other files.
    pub fn new(count: usize, window: StreamWindow, error: fn(ArchiveError) -> E) -> Self {
        Self {
            running: Mutex::default(),
            count,
            window,
            error,
        }
    }

    /// Start a decoder thread for one file. None if there are too many
    /// streams already.
    pub fn start(
        &self,
        decode: impl FnOnce(&StreamOutput<E>) -> Result<(), E> + Send + 'static,
    ) -> Option<FolderStream<E>> {
        self.start_at(0, decode)
    }

    /// As [`start`](Self::start), for a program that has read up to about
    /// `offset`. The decoder still begins with the first byte.
    pub fn start_at(
        &self,
        offset: u64,
        decode: impl FnOnce(&StreamOutput<E>) -> Result<(), E> + Send + 'static,
    ) -> Option<FolderStream<E>> {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        running.retain(|(_, thread)| !thread.is_finished());
        let active: Vec<_> = running
            .iter()
            .filter_map(|(pipe, _)| Some((pipe.idle()?, pipe)))
            .collect();
        if active.len() >= self.count {
            let (idle, pipe) = active.iter().max_by_key(|(idle, _)| *idle)?;
            if *idle < IDLE {
                return None;
            }
            pipe.close();
        }
        let pipe = Arc::new(Pipe::new(self.window, offset, self.error));
        let output = StreamOutput(Arc::clone(&pipe));
        let thread = thread::Builder::new()
            .name("folder-stream".into())
            .spawn(move || {
                // A defect in one format must not leave the program waiting.
                let end = catch_unwind(AssertUnwindSafe(|| decode(&output)));
                let defect = |_| Err((output.0.error)(ended_early()));
                output.0.finish(end.unwrap_or_else(defect));
            })
            .ok()?;
        running.push((Arc::clone(&pipe), thread));
        Some(FolderStream(pipe))
    }
}

impl<E: Clone + Send + 'static> Drop for FolderStreams<E> {
    fn drop(&mut self) {
        let running = std::mem::take(self.running.get_mut().unwrap_or_else(|e| e.into_inner()));
        for (pipe, _) in &running {
            pipe.close();
        }
        for (_, thread) in running {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEHIND: usize = 1 << 20;
    const AHEAD: usize = 8 << 20;
    const LARGE: usize = 3 * (BEHIND + AHEAD);
    const WINDOW: StreamWindow = StreamWindow {
        behind: BEHIND,
        ahead: AHEAD,
    };

    fn byte(at: usize) -> u8 {
        (at % 251) as u8
    }

    fn data(size: usize) -> Vec<u8> {
        (0..size).map(byte).collect()
    }

    fn run(
        end: Result<(), ArchiveError>,
        read: impl FnOnce(&Pipe<ArchiveError>, &CancellationToken),
    ) -> usize {
        let pipe = Pipe::new(WINDOW, 0, |error| error);
        thread::scope(|scope| {
            let decoder = scope.spawn(|| {
                let data = data(LARGE);
                let mut sent = 0;
                for chunk in data.chunks(100_000) {
                    if Input(&pipe).write_all(chunk).is_err() {
                        return sent;
                    }
                    sent += chunk.len();
                }
                pipe.finish(end);
                sent
            });
            read(&pipe, &CancellationToken::new());
            pipe.close();
            decoder.join().unwrap()
        })
    }

    #[test]
    fn a_program_that_reads_in_order_gets_the_whole_file_from_a_small_window() {
        run(Ok(()), |pipe, cancel| {
            let mut at = 0;
            while at < LARGE {
                let len = (LARGE - at).min(131_072);
                let part = pipe.read(at as u64, len, LARGE as u64, cancel);
                let part = part.unwrap().unwrap();
                assert!(part.iter().enumerate().all(|(n, b)| *b == byte(at + n)));
                assert!(pipe.window().data.len() <= BEHIND + AHEAD);
                at += len;
            }
        });
    }

    #[test]
    fn the_decoder_waits_for_a_program_that_stops_reading() {
        let sent = run(Ok(()), |pipe, cancel| {
            pipe.read(0, 4096, LARGE as u64, cancel).unwrap().unwrap();
            while pipe.window().data.len() < BEHIND + AHEAD {
                thread::sleep(Duration::from_millis(1));
            }
        });
        assert!(sent <= BEHIND + AHEAD);
    }

    #[test]
    fn reads_out_of_order_stay_in_the_window_and_a_jump_leaves_it() {
        run(Ok(()), |pipe, cancel| {
            let read = |at: usize| pipe.read(at as u64, 4096, LARGE as u64, cancel).unwrap();
            for at in [131_072, 0, 262_144, BEHIND + AHEAD - 4096, AHEAD] {
                assert_eq!(read(at).unwrap()[0], byte(at));
            }
            assert_eq!(read(0), None);
            assert_eq!(read(LARGE - 4096), None);
        });
    }

    #[test]
    fn only_the_end_of_the_file_reports_a_wrong_checksum() {
        let pipe = Pipe::new(WINDOW, 0, |error| error);
        let cancel = CancellationToken::new();
        Input(&pipe).write_all(&data(8192)).unwrap();
        pipe.finish(Err(ArchiveError::SourceChanged));
        let read = |at| pipe.read(at, 4096, 8192, &cancel);
        assert_eq!(read(0).unwrap().unwrap(), data(4096));
        assert_eq!(read(4096), Err(ArchiveError::SourceChanged));
        // Again, for a program that tries once more.
        assert_eq!(read(4096), Err(ArchiveError::SourceChanged));
    }

    #[test]
    fn the_last_read_waits_for_the_checksum_and_can_be_interrupted() {
        let pipe = Pipe::new(WINDOW, 0, |error| error);
        let cancel = CancellationToken::new();
        Input(&pipe).write_all(&data(8192)).unwrap();
        thread::scope(|scope| {
            let last = scope.spawn(|| pipe.read(4096, 4096, 8192, &cancel));
            thread::sleep(Duration::from_millis(50));
            assert!(!last.is_finished());
            cancel.cancel();
            assert_eq!(last.join().unwrap(), Err(ArchiveError::Cancelled));
            let last = scope.spawn(|| pipe.read(4096, 4096, 8192, &CancellationToken::new()));
            pipe.finish(Ok(()));
            assert_eq!(last.join().unwrap().unwrap().unwrap().len(), 4096);
        });
    }

    #[test]
    fn a_later_start_waits_for_its_place_and_keeps_nothing_before_it() {
        let streams = FolderStreams::new(1, WINDOW, |error| error);
        let cancel = CancellationToken::new();
        let place = 2 * (BEHIND + AHEAD);
        let stream = streams.start_at(place as u64, |output| {
            assert!(output.from_start().write_all(&data(LARGE)).is_ok());
            Ok(())
        });
        let stream = stream.unwrap();
        let read = |at: usize| stream.read(at as u64, 4096, LARGE as u64, &cancel).unwrap();
        assert_eq!(read(place - 4096), None);
        for at in [place + 8192, place, LARGE - 4096] {
            assert_eq!(read(at).unwrap()[0], byte(at));
        }
    }

    #[test]
    fn a_repeated_start_does_not_repeat_bytes() {
        let pipe = Pipe::new(WINDOW, 0, |error| error);
        let cancel = CancellationToken::new();
        Input(&pipe).write_all(&data(5000)).unwrap();
        pipe.restart();
        Input(&pipe).write_all(&data(8192)).unwrap();
        pipe.finish(Ok(()));
        let all = pipe.read(0, 8192, 8192, &cancel).unwrap().unwrap();
        assert_eq!(all, data(8192));
    }

    #[test]
    fn a_stream_without_reads_makes_room_and_a_failed_decoder_ends_its_file() {
        let streams = FolderStreams::new(1, WINDOW, |error| error);
        let cancel = CancellationToken::new();
        let write = |output: &StreamOutput<ArchiveError>| {
            let _ = output.from_start().write_all(&data(LARGE));
            Ok(())
        };
        let first = streams.start(write).unwrap();
        assert!(
            first
                .read(0, 4096, LARGE as u64, &cancel)
                .unwrap()
                .is_some()
        );
        assert!(streams.start(write).is_none());
        thread::sleep(IDLE);
        let second = streams.start(|_| panic!("defect in a decoder")).unwrap();
        // The file whose stream had to go needs a copy now.
        assert_eq!(first.read(4096, 4096, LARGE as u64, &cancel), Ok(None));
        let failed = second.read(0, 4096, LARGE as u64, &cancel);
        assert_eq!(failed, Err(ended_early()));
    }
}
