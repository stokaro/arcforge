//! Only the compressor runs off the writer thread. Workers have no handle
//! to the inputs, the destination, the stage, the password, or the UI.

use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use zip::write::{DeflatedEntry, EntryDeflater};

use super::{
    ArchiveError, CancellationToken, StagedInput, StreamLimits, remaining_time, zip_error,
};

const MIB: usize = 1024 * 1024;
pub(super) const BUFFER_LIMIT: usize = 16 * MIB;
const MAX_THREADS: usize = 8;
// Include each worker's 2 MiB stack, compressor state, channels and bookkeeping.
const WORKER_ALLOWANCE: usize = 4 * MIB;

// Account for the peak, when the encoder still owns the input and already
// holds the output. Keep the reservation until the writer consumes the result.
pub(super) fn charge(input: &StagedInput) -> Option<usize> {
    if input.directory || input.link.is_some() {
        return None;
    }
    let size = usize::try_from(input.size).ok()?;
    Some(size + EntryDeflater::output_capacity(size)?)
}

fn budget() -> usize {
    #[cfg(test)]
    if let Some(request) = super::tests::REQUEST.get() {
        return request.min(MAX_THREADS);
    }
    let available = thread::available_parallelism().map_or(1, usize::from);
    let requested = std::env::var("ARCFORGE_ZIP_THREADS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(MAX_THREADS);
    available.min(MAX_THREADS).min(requested)
}

struct Job {
    input: Vec<u8>,
    done: SyncSender<Result<DeflatedEntry, ArchiveError>>,
}

pub(super) struct Ticket(Receiver<Result<DeflatedEntry, ArchiveError>>);

impl Ticket {
    pub(super) fn wait(
        self,
        cancel: &CancellationToken,
        started: Instant,
        limits: &StreamLimits,
    ) -> Result<DeflatedEntry, ArchiveError> {
        loop {
            cancel.check()?;
            let wait = remaining_time(started, limits)?.min(Duration::from_millis(25));
            match self.0.recv_timeout(wait) {
                Ok(result) => {
                    cancel.check()?;
                    remaining_time(started, limits)?;
                    return result;
                }
                Err(RecvTimeoutError::Disconnected) => return Err(disconnected(cancel)),
                Err(RecvTimeoutError::Timeout) => (),
            }
        }
    }
}

// Cancellation can close a job or result channel while the caller waits.
fn disconnected(cancel: &CancellationToken) -> ArchiveError {
    cancel.check().err().unwrap_or_else(stopped)
}

fn stopped() -> ArchiveError {
    io::Error::other("ZIP compression worker stopped").into()
}

pub(super) struct Pool {
    send: Option<SyncSender<Job>>,
    handles: Vec<JoinHandle<()>>,
    stop: CancellationToken,
}

impl Pool {
    pub(super) fn start(
        entries: &[(&str, &StagedInput)],
        level: i64,
        limits: &StreamLimits,
        cancel: &CancellationToken,
    ) -> Option<Self> {
        // Count only work that can actually overlap. A lone large member or
        // a handful of tiny inputs should cost no thread or memory probes.
        let mut files = 0;
        let mut bytes = 0;
        for &(_, input) in entries {
            if cancel.is_cancelled() {
                return None;
            }
            if input.size > 0 && charge(input).is_some() {
                files += 1;
                bytes += input.size;
                if files >= MAX_THREADS && bytes >= 128 * 1024 {
                    break;
                }
            }
        }
        if files < 2 || bytes < 128 * 1024 {
            return None;
        }
        let count = files.min(budget());
        if count < 2
            || limits
                .decoder_memory
                .check((BUFFER_LIMIT + count * WORKER_ALLOWANCE) as u64)
                .is_err()
        {
            return None;
        }
        let (send, receive) = mpsc::sync_channel(count * 3);
        let receive = Arc::new(Mutex::new(receive));
        let mut pool = Self {
            send: Some(send),
            handles: Vec::with_capacity(count),
            stop: cancel.child(),
        };
        for _ in 0..count {
            let jobs = Arc::clone(&receive);
            let stop = pool.stop.clone();
            let handle = thread::Builder::new()
                .name("zip-deflate".into())
                .stack_size(2 * MIB)
                .spawn(move || compress(jobs, stop, level))
                .ok()?;
            pool.handles.push(handle);
        }
        Some(pool)
    }

    pub(super) fn slots(&self) -> usize {
        self.handles.len() * 3
    }

    pub(super) fn submit(&self, input: Vec<u8>) -> Result<Ticket, ArchiveError> {
        self.stop.check()?;
        let (done, result) = mpsc::sync_channel(1);
        // The writer reserves a slot before submission. No worker waits for
        // the writer to read an earlier result.
        self.send
            .as_ref()
            .ok_or_else(stopped)?
            .try_send(Job { input, done })
            .map_err(|_| disconnected(&self.stop))?;
        Ok(Ticket(result))
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.stop.cancel();
        self.send.take();
        for handle in self.handles.drain(..) {
            // A worker lost while processing a job disconnects its ticket.
            let _ = handle.join();
        }
    }
}

fn compress(jobs: Arc<Mutex<Receiver<Job>>>, stop: CancellationToken, level: i64) {
    let mut encoder = EntryDeflater::default();
    while !stop.is_cancelled() {
        let Some(job) = jobs.lock().ok().and_then(|queue| queue.recv().ok()) else {
            break;
        };
        let result = encoder
            .compress(&job.input, level, || stop.check().map_err(io::Error::other))
            .map_err(zip_error);
        // Release the input before the writer may retire its reservation.
        drop(job.input);
        let _ = job.done.send(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_takes_precedence_over_a_disconnected_worker() {
        let cancel = CancellationToken::new();
        assert!(matches!(disconnected(&cancel), ArchiveError::Io(_)));
        let (sender, receiver) = mpsc::sync_channel(1);
        let job = cancel.clone();
        let worker = thread::spawn(move || {
            job.cancel();
            drop(sender);
        });
        let result = Ticket(receiver).wait(&cancel, Instant::now(), &StreamLimits::default());
        worker.join().unwrap();
        assert!(matches!(result, Err(ArchiveError::Cancelled)));
        assert!(matches!(disconnected(&cancel), ArchiveError::Cancelled));
    }
}
