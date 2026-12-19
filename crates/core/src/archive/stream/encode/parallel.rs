//! A Deflate writer that compresses blocks of its input on several threads,
//! as pigz does, into one stream that any Deflate or gzip reader takes
//! (#874).
//!
//! The input is cut into blocks of [`BLOCK`] bytes. Each block is
//! compressed alone, with the last 32 KiB of the block before it as its
//! dictionary, so matches still reach back across the cut. A block ends with
//! a sync flush, an empty stored block that ends on a whole byte, so the
//! compressed blocks follow one another as one stream; the last block ends
//! the stream. A block's bytes depend only on its input, its dictionary and
//! the level, so the output is the same for any number of threads and for
//! any way the input arrives in writes. Each block gets a new compressor:
//! one used before keeps bytes of its last block in its window, which the
//! match search reads past the end of the input, so a reused one may choose
//! other matches.
//!
//! The calling thread cuts the blocks and writes the compressed ones to the
//! sink in order. At most [`IN_FLIGHT_PER_THREAD`] blocks per thread wait to
//! be compressed or written: when all are taken, a write waits for the
//! oldest one, so memory stays bounded and the input is read no faster than
//! it is compressed. An input of one block or less is compressed on the
//! calling thread and starts no thread. Dropping the writer, after an error
//! or Cancel, stops the threads once each has finished the block it holds.
//!
//! Each level is compressed by the encoder [`way`] chooses for it. zlib-rs
//! takes the dictionary as a preset dictionary; miniz_oxide compresses it
//! first and drops that output ([`miniz_block`]).
//!
//! This file uses only the standard library, flate2, crc32fast and its
//! sibling `deflate.rs`, so the measurement program in
//! `research/deflate-backends` compiles the same code. The preset dictionary
//! needs flate2's zlib-rs backend.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use flate2::{Compress, Compression, FlushCompress, Status};

use super::deflate::{Backend, Way, miniz_block, way};

/// The input of one block, as pigz's default.
pub(crate) const BLOCK: usize = 128 * 1024;

/// Deflate's window: the most a match reaches back.
const WINDOW: usize = 32 * 1024;

/// Blocks per thread that may wait to be compressed or written.
const IN_FLIGHT_PER_THREAD: usize = 2;

/// The most threads one writer starts: past this the reading and writing on
/// the calling thread limit the speed, and each thread holds its own
/// compressor and blocks.
const MAX_THREADS: usize = 16;

/// The threads a writer uses on this machine.
pub(crate) fn default_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .clamp(1, MAX_THREADS)
}

/// A raw Deflate stream written a block at a time on several threads, with
/// the CRC-32 and size of its input for a gzip trailer.
pub(crate) struct ParallelDeflate<W: Write> {
    sink: W,
    way: Way,
    threads: usize,
    block_size: usize,
    /// The input of the block being filled.
    block: Vec<u8>,
    /// The last [`WINDOW`] bytes of the block before it.
    dictionary: Option<Vec<u8>>,
    crc: crc32fast::Hasher,
    size: u32,
    /// The blocks given to the threads, oldest first.
    pending: VecDeque<Receiver<io::Result<Vec<u8>>>>,
    pool: Option<Pool>,
}

impl<W: Write> ParallelDeflate<W> {
    /// A writer at gzip `level` 1 to 9 on [`default_threads`] threads.
    pub(crate) fn new(sink: W, level: u32) -> Self {
        Self::with_threads(sink, way(level), default_threads(), BLOCK)
    }

    /// A writer with the encoder and level of `way`, on at most `threads`
    /// threads, with blocks of `block_size` bytes, at least the 32 KiB
    /// window.
    pub(crate) fn with_threads(sink: W, way: Way, threads: usize, block_size: usize) -> Self {
        let block_size = block_size.max(WINDOW);
        Self {
            sink,
            way,
            threads: threads.clamp(1, MAX_THREADS),
            block_size,
            block: Vec::with_capacity(block_size),
            dictionary: None,
            crc: crc32fast::Hasher::new(),
            size: 0,
            pending: VecDeque::new(),
            pool: None,
        }
    }

    /// The sink, for a header written before the first block.
    pub(crate) fn sink_mut(&mut self) -> &mut W {
        &mut self.sink
    }

    /// End the stream with the last block and return the sink, the CRC-32
    /// of the input and its size modulo 2^32.
    pub(crate) fn finish(mut self) -> io::Result<(W, u32, u32)> {
        self.dispatch(true)?;
        while !self.pending.is_empty() {
            self.write_oldest()?;
        }
        // Stop the threads before the sink is handed back.
        drop(self.pool.take());
        let crc = self.crc.clone().finalize();
        Ok((self.sink, crc, self.size))
    }

    /// Give the filled block to a thread, or compress it here while none
    /// runs. The last block may be shorter or empty.
    fn dispatch(&mut self, last: bool) -> io::Result<()> {
        let capacity = if last { 0 } else { self.block_size };
        let data = std::mem::replace(&mut self.block, Vec::with_capacity(capacity));
        let dictionary = if last {
            self.dictionary.take()
        } else {
            let tail = data[data.len() - WINDOW..].to_vec();
            self.dictionary.replace(tail)
        };
        if self.pool.is_none() && !last && self.threads > 1 {
            self.pool = Pool::start(self.threads, self.way);
        }
        let Some(pool) = &self.pool else {
            let compressed = deflate_block(self.way, dictionary.as_deref(), &data, last)?;
            return self.sink.write_all(&compressed);
        };
        let limit = pool.threads * IN_FLIGHT_PER_THREAD;
        let (sender, receiver) = sync_channel(1);
        let job = Job {
            dictionary,
            data,
            last,
            result: sender,
        };
        pool.jobs
            .as_ref()
            .ok_or_else(stopped)?
            .send(job)
            .map_err(|_| stopped())?;
        self.pending.push_back(receiver);
        while self.pending.len() >= limit {
            self.write_oldest()?;
        }
        Ok(())
    }

    /// Wait for the oldest block and write it.
    fn write_oldest(&mut self) -> io::Result<()> {
        let Some(receiver) = self.pending.pop_front() else {
            return Ok(());
        };
        let compressed = receiver.recv().map_err(|_| stopped())??;
        self.sink.write_all(&compressed)
    }

    /// Write the oldest blocks that are already compressed, without waiting.
    fn write_ready(&mut self) -> io::Result<()> {
        while let Some(receiver) = self.pending.front() {
            match receiver.try_recv() {
                Ok(compressed) => {
                    self.pending.pop_front();
                    self.sink.write_all(&compressed?)?;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Err(stopped()),
            }
        }
        Ok(())
    }
}

impl<W: Write> Write for ParallelDeflate<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut rest = bytes;
        while !rest.is_empty() {
            let take = rest.len().min(self.block_size - self.block.len());
            let (now, later) = rest.split_at(take);
            self.block.extend_from_slice(now);
            self.crc.update(now);
            self.size = self.size.wrapping_add(take as u32);
            rest = later;
            if self.block.len() == self.block_size {
                self.dispatch(false)?;
            }
        }
        self.write_ready()?;
        Ok(bytes.len())
    }

    /// Write what is compressed. Data still in the block being filled stays
    /// there: a flush would cut a block and change the output.
    fn flush(&mut self) -> io::Result<()> {
        self.write_ready()?;
        self.sink.flush()
    }
}

fn stopped() -> io::Error {
    io::Error::other("the Deflate compressor thread stopped")
}

/// One block for a thread, and where its compressed bytes go.
struct Job {
    dictionary: Option<Vec<u8>>,
    data: Vec<u8>,
    last: bool,
    result: SyncSender<io::Result<Vec<u8>>>,
}

/// The compressing threads. Dropping it closes their queue and waits for
/// each to finish its block.
struct Pool {
    jobs: Option<SyncSender<Job>>,
    threads: usize,
    workers: Vec<JoinHandle<()>>,
}

impl Pool {
    /// Start `threads` threads, or none when the system refuses the first;
    /// the calling thread then compresses every block itself.
    fn start(threads: usize, way: Way) -> Option<Self> {
        let (jobs, queue) = sync_channel::<Job>(threads * IN_FLIGHT_PER_THREAD);
        let queue = Arc::new(Mutex::new(queue));
        let mut workers = Vec::with_capacity(threads);
        for _ in 0..threads {
            let queue = Arc::clone(&queue);
            let spawned = std::thread::Builder::new()
                .name("deflate-block".into())
                .spawn(move || work(&queue, way));
            match spawned {
                Ok(worker) => workers.push(worker),
                Err(_) => break,
            }
        }
        if workers.is_empty() {
            return None;
        }
        Some(Self {
            jobs: Some(jobs),
            threads: workers.len(),
            workers,
        })
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        drop(self.jobs.take());
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// Compress blocks from the queue until it closes. A result nobody waits
/// for any more is dropped.
fn work(queue: &Mutex<Receiver<Job>>, way: Way) {
    loop {
        let job = match queue.lock() {
            Ok(queue) => queue.recv(),
            Err(_) => return,
        };
        let Ok(job) = job else {
            return;
        };
        let compressed = deflate_block(way, job.dictionary.as_deref(), &job.data, job.last);
        let _ = job.result.send(compressed);
    }
}

/// The raw Deflate bytes of one block: with `dictionary` as the data before
/// it, ending with a sync flush, or with the end of the stream when `last`.
fn deflate_block(
    way: Way,
    dictionary: Option<&[u8]>,
    data: &[u8],
    last: bool,
) -> io::Result<Vec<u8>> {
    match way.backend {
        Backend::MinizOxide => miniz_block(way.level, dictionary, data, last),
        Backend::ZlibRs => zlib_rs_block(way.level, dictionary, data, last),
    }
}

/// [`deflate_block`] by zlib-rs at `level`.
fn zlib_rs_block(
    level: u8,
    dictionary: Option<&[u8]>,
    data: &[u8],
    last: bool,
) -> io::Result<Vec<u8>> {
    let mut compress = Compress::new(Compression::new(u32::from(level)), false);
    if let Some(dictionary) = dictionary {
        compress
            .set_dictionary(dictionary)
            .map_err(io::Error::other)?;
    }
    let flush = if last {
        FlushCompress::Finish
    } else {
        FlushCompress::Sync
    };
    // Stored blocks add 5 bytes per 16 KiB at worst.
    let mut output = Vec::with_capacity(data.len() + data.len() / 1024 + 64);
    let start = compress.total_in();
    loop {
        if output.len() == output.capacity() {
            output.reserve(output.capacity() / 2 + 64);
        }
        let consumed = usize::try_from(compress.total_in() - start).map_err(io::Error::other)?;
        let status = compress
            .compress_vec(&data[consumed..], &mut output, flush)
            .map_err(io::Error::other)?;
        let consumed = usize::try_from(compress.total_in() - start).map_err(io::Error::other)?;
        match status {
            Status::StreamEnd => return Ok(output),
            // A sync flush is complete once all input is taken and the
            // compressor left room in the output.
            Status::Ok | Status::BufError
                if !last && consumed == data.len() && output.len() < output.capacity() =>
            {
                return Ok(output);
            }
            Status::Ok | Status::BufError => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use super::*;

    /// Text with repeats near and far, and stretches that do not compress.
    fn sample(length: usize) -> Vec<u8> {
        let mut state = 0x9e37_79b9_u32;
        let mut out = Vec::with_capacity(length);
        while out.len() < length {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            if state.is_multiple_of(4) {
                out.extend((0..64).map(|index| (state >> (index % 24)) as u8));
            } else {
                out.extend_from_slice(
                    format!("line {} of the sample text\n", state % 977).as_bytes(),
                );
            }
        }
        out.truncate(length);
        out
    }

    fn compress(
        way: Way,
        data: &[u8],
        threads: usize,
        block: usize,
        write: usize,
    ) -> (Vec<u8>, u32, u32) {
        let mut writer = ParallelDeflate::with_threads(Vec::new(), way, threads, block);
        for chunk in data.chunks(write.max(1)) {
            writer.write_all(chunk).unwrap();
        }
        writer.finish().unwrap()
    }

    fn inflate(stream: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut decoder = flate2::read::DeflateDecoder::new(stream);
        decoder.read_to_end(&mut out).unwrap();
        // The decoder stopped at the end of the stream, which is the end of
        // the bytes.
        assert_eq!(decoder.total_in(), stream.len() as u64);
        out
    }

    #[test]
    fn every_size_round_trips_as_one_stream() {
        for length in [
            0,
            1,
            WINDOW - 1,
            BLOCK - 1,
            BLOCK,
            BLOCK + 1,
            3 * BLOCK,
            5 * BLOCK + 12_345,
        ] {
            let data = sample(length);
            for level in [1, 6] {
                let (stream, crc, size) = compress(way(level), &data, 4, BLOCK, 64 * 1024);
                assert_eq!(inflate(&stream), data, "{length} bytes at level {level}");
                assert_eq!(crc, crc32fast::hash(&data));
                assert_eq!(size, length as u32);
            }
        }
    }

    #[test]
    fn every_level_of_both_encoders_round_trips_the_same_for_any_threads() {
        let data = sample(4 * BLOCK + 4321);
        for level in 1..=9 {
            for backend in [Backend::MinizOxide, Backend::ZlibRs] {
                let way = Way { backend, level };
                let (one, crc, _) = compress(way, &data, 1, BLOCK, data.len());
                assert_eq!(inflate(&one), data, "{way:?}");
                assert_eq!(crc, crc32fast::hash(&data));
                let (other, _, _) = compress(way, &data, 3, BLOCK, 5000);
                assert_eq!(other, one, "{way:?} on three threads");
            }
        }
    }

    #[test]
    fn the_bytes_do_not_depend_on_threads_or_writes() {
        let data = sample(7 * BLOCK + 999);
        for level in [1, 6] {
            let way = way(level);
            let (one, _, _) = compress(way, &data, 1, BLOCK, data.len());
            for (threads, write) in [(2, 1), (3, 4096), (8, 100_003), (16, BLOCK)] {
                let (other, _, _) = compress(way, &data, threads, BLOCK, write);
                assert_eq!(other, one, "{way:?}, {threads} threads, writes of {write}");
            }
        }
    }

    #[test]
    fn matches_reach_into_the_block_before() {
        // Bytes that do not compress, repeated every 20,000 bytes: most of
        // a block matches only the block before it.
        let mut state = 0x2545_f491_u32;
        let unit: Vec<u8> = (0..20_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let data: Vec<u8> = unit.iter().copied().cycle().take(8 * WINDOW).collect();
        for way in [
            Way {
                backend: Backend::ZlibRs,
                level: 6,
            },
            Way {
                backend: Backend::MinizOxide,
                level: 1,
            },
        ] {
            let (with, _, _) = compress(way, &data, 4, WINDOW, data.len());
            let alone: usize = data
                .chunks(WINDOW)
                .map(|chunk| deflate_block(way, None, chunk, true).unwrap().len())
                .sum();
            assert_eq!(inflate(&with), data, "{way:?}");
            // miniz_oxide's level 1 keeps one position per hash, so it finds
            // fewer of the matches than zlib-rs's level 6.
            assert!(
                with.len() * 2 < alone,
                "{way:?}: {} against {alone}",
                with.len()
            );
        }
    }

    #[test]
    fn a_sink_error_stops_the_writer() {
        struct Full(usize);
        impl Write for Full {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                if self.0 < bytes.len() {
                    return Err(io::Error::new(io::ErrorKind::StorageFull, "full"));
                }
                self.0 -= bytes.len();
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let data = sample(40 * BLOCK);
        let mut writer = ParallelDeflate::with_threads(Full(BLOCK), way(6), 4, BLOCK);
        let failed = data
            .chunks(BLOCK)
            .map(|chunk| writer.write_all(chunk))
            .find_map(Result::err)
            .or_else(|| writer.finish().err())
            .expect("the sink fills up");
        assert_eq!(failed.kind(), io::ErrorKind::StorageFull);
    }

    #[test]
    fn dropping_a_busy_writer_stops_its_threads() {
        let data = sample(64 * BLOCK);
        let mut writer = ParallelDeflate::with_threads(Vec::new(), way(9), 8, BLOCK);
        writer.write_all(&data).unwrap();
        // Blocks are still queued and compressing; the drop must not hang.
        drop(writer);
    }
}
