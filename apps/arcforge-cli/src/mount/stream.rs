//! Hand a large file to a program while it is decoded. A program that reads
//! in order needs no private copy, and it gets the first bytes at once. One
//! that jumps gets a copy from the cache instead.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use arcforge_core::archive::CancellationToken;
use fuser::Errno;

use super::volume::{File, READERS, Volume};

/// A smaller file is decoded in a moment. As a copy it also serves jumps.
const SMALLEST: u64 = 8 << 20;

/// The decoder works this far ahead of the program and then waits.
const AHEAD: usize = 8 << 20;

/// What stays behind the last read, for reads that arrive out of order.
const BEHIND: usize = 1 << 20;

/// Each stream keeps a decoder. One always remains for other files.
const MAX_STREAMS: usize = READERS - 1;

/// A stream without reads for this long gives way to another one.
const IDLE: Duration = Duration::from_secs(1);

/// An interrupt cannot wake a waiting read. Look at it this often.
const CANCEL_POLL: Duration = Duration::from_millis(25);

struct Window {
    /// The offset of the first byte in `data`.
    start: u64,
    data: VecDeque<u8>,
    /// Bytes that the decoder repeats after the archive moved.
    skip: u64,
    /// The checked end of the file, or why it never came.
    end: Option<Result<(), Errno>>,
    closed: bool,
    read: Instant,
}

/// The decoded bytes between a decoder thread and one open file.
struct Pipe {
    window: Mutex<Window>,
    changed: Condvar,
    cancel: CancellationToken,
}

impl Pipe {
    fn new() -> Self {
        Self {
            window: Mutex::new(Window {
                start: 0,
                data: VecDeque::new(),
                skip: 0,
                end: None,
                closed: false,
                read: Instant::now(),
            }),
            changed: Condvar::new(),
            cancel: CancellationToken::new(),
        }
    }

    fn window(&self) -> MutexGuard<'_, Window> {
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
    ) -> Result<Option<Vec<u8>>, Errno> {
        let end = at + len as u64;
        let mut window = self.window();
        loop {
            if cancel.is_cancelled() {
                return Err(Errno::EINTR);
            }
            window.read = Instant::now();
            let reach = window.start + (BEHIND + AHEAD) as u64;
            if window.closed || at < window.start || end > reach {
                return Ok(None);
            }
            let ready = end <= window.start + window.data.len() as u64;
            match window.end {
                Some(Ok(())) if !ready => return Err(Errno::EIO),
                Some(Err(error)) if !ready || end == size => return Err(error),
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
        let old = (from + len).saturating_sub(BEHIND);
        window.data.drain(..old);
        window.start += old as u64;
        self.changed.notify_all();
        Ok(Some(bytes))
    }

    /// The decoder starts the file again. What it sent already is right,
    /// because only the same archive under a new name gets this far.
    fn restart(&self) {
        let mut window = self.window();
        window.skip = window.start + window.data.len() as u64;
    }

    fn finish(&self, end: Result<(), Errno>) {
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
struct Input<'a>(&'a Pipe);

impl Write for Input<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut window = self.0.window();
        let known = usize::try_from(window.skip)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        if known > 0 {
            window.skip -= known as u64;
            return Ok(known);
        }
        window = self
            .0
            .changed
            .wait_while(window, |w| !w.closed && w.data.len() >= BEHIND + AHEAD)
            .unwrap_or_else(|e| e.into_inner());
        if window.closed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let count = bytes.len().min(BEHIND + AHEAD - window.data.len());
        window.data.extend(&bytes[..count]);
        self.0.changed.notify_all();
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// How an open file is read. It starts with a stream if its first read is
/// at the start, and changes to a copy for good after a jump.
#[derive(Default)]
pub(super) enum Mode {
    #[default]
    New,
    Stream(Open),
    Copy,
}

/// Ends the decoder with the open file.
pub(super) struct Open(Arc<Pipe>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// The streams of one mount.
#[derive(Default)]
pub(super) struct Streams(Mutex<Vec<(Arc<Pipe>, JoinHandle<()>)>>);

impl Streams {
    pub fn read(
        &self,
        volume: &Arc<Volume>,
        file: &File,
        offset: u64,
        size: u32,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, Errno> {
        if file.len > SMALLEST && !file.protected && !file.is_direct() {
            let len = file.len.saturating_sub(offset).min(u64::from(size)) as usize;
            let mut mode = file.mode.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(*mode, Mode::New) {
                let started = offset == 0 && !volume.has_copy(file)?;
                *mode = started
                    .then(|| self.start(volume, file))
                    .flatten()
                    .map_or(Mode::Copy, Mode::Stream);
            }
            if let Mode::Stream(open) = &*mode {
                volume.check_source()?;
                if len == 0 {
                    return Ok(Vec::new());
                }
                if let Some(bytes) = open.0.read(offset, len, file.len, cancel)? {
                    return Ok(bytes);
                }
                *mode = Mode::Copy;
            }
        }
        volume.read(file, offset, size, cancel)
    }

    /// None if there are too many streams already.
    fn start(&self, volume: &Arc<Volume>, file: &File) -> Option<Open> {
        let mut streams = self.0.lock().unwrap_or_else(|e| e.into_inner());
        streams.retain(|(_, thread)| !thread.is_finished());
        let active: Vec<_> = streams
            .iter()
            .filter_map(|(pipe, _)| Some((pipe.idle()?, pipe)))
            .collect();
        if active.len() >= MAX_STREAMS {
            let (idle, pipe) = active.iter().max_by_key(|(idle, _)| *idle)?;
            if *idle < IDLE {
                return None;
            }
            pipe.close();
        }
        let pipe = Arc::new(Pipe::new());
        let (volume, member) = (Arc::clone(volume), file.member);
        let output = Arc::clone(&pipe);
        let thread = thread::Builder::new()
            .name("afc-folder-stream".into())
            .spawn(move || {
                // A defect in one format must not leave the program waiting.
                let end = catch_unwind(AssertUnwindSafe(|| {
                    volume.stream(member, &output.cancel, || {
                        output.restart();
                        Input(&output)
                    })
                }));
                output.finish(end.unwrap_or(Err(Errno::EIO)));
            })
            .ok()?;
        streams.push((Arc::clone(&pipe), thread));
        Some(Open(pipe))
    }
}

impl Drop for Streams {
    fn drop(&mut self) {
        let streams = std::mem::take(self.0.get_mut().unwrap_or_else(|e| e.into_inner()));
        for (pipe, _) in &streams {
            pipe.close();
        }
        for (_, thread) in streams {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LARGE: usize = 3 * (BEHIND + AHEAD);

    fn byte(at: usize) -> u8 {
        (at % 251) as u8
    }

    fn data(size: usize) -> Vec<u8> {
        (0..size).map(byte).collect()
    }

    fn run(end: Result<(), Errno>, read: impl FnOnce(&Pipe, &CancellationToken)) -> usize {
        let pipe = Pipe::new();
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
        let pipe = Pipe::new();
        let cancel = CancellationToken::new();
        Input(&pipe).write_all(&data(8192)).unwrap();
        pipe.finish(Err(Errno::EIO));
        let read = |at| pipe.read(at, 4096, 8192, &cancel);
        assert_eq!(read(0).unwrap().unwrap(), data(4096));
        assert_eq!(read(4096), Err(Errno::EIO));
        // Again, for a program that tries once more.
        assert_eq!(read(4096), Err(Errno::EIO));
    }

    #[test]
    fn the_last_read_waits_for_the_checksum_and_can_be_interrupted() {
        let pipe = Pipe::new();
        let cancel = CancellationToken::new();
        Input(&pipe).write_all(&data(8192)).unwrap();
        thread::scope(|scope| {
            let last = scope.spawn(|| pipe.read(4096, 4096, 8192, &cancel));
            thread::sleep(Duration::from_millis(50));
            assert!(!last.is_finished());
            cancel.cancel();
            assert_eq!(last.join().unwrap(), Err(Errno::EINTR));
            let last = scope.spawn(|| pipe.read(4096, 4096, 8192, &CancellationToken::new()));
            pipe.finish(Ok(()));
            assert_eq!(last.join().unwrap().unwrap().unwrap().len(), 4096);
        });
    }

    #[test]
    fn a_repeated_start_does_not_repeat_bytes() {
        let pipe = Pipe::new();
        let cancel = CancellationToken::new();
        Input(&pipe).write_all(&data(5000)).unwrap();
        pipe.restart();
        Input(&pipe).write_all(&data(8192)).unwrap();
        pipe.finish(Ok(()));
        let all = pipe.read(0, 8192, 8192, &cancel).unwrap().unwrap();
        assert_eq!(all, data(8192));
    }
}
