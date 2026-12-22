//! A few workers decode compressed files, each file on one worker at a
//! time. Never occupy the FUSE dispatch threads waiting for a decode,
//! including for an interrupt of a read that is still in the queue.

use std::collections::VecDeque;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use arcforge_core::archive::EntryId;
use fuser::Errno;

use super::activity::Request;

const MAX_WAITING: usize = 128;

type Reply = Box<dyn FnOnce(Result<(), Errno>) + Send>;

/// Reads of the same data follow one another on one worker. They would
/// only wait for its decode and keep the others from another file. An
/// entry belongs to the outer archive or to a nested folder.
pub(super) type Lane = Option<(u64, EntryId)>;

struct Job {
    request: Request,
    lane: Lane,
    reply: Reply,
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Job>,
    busy: Vec<Lane>,
    closed: bool,
}

impl Queue {
    /// The first read that a free worker can take, or after closing any
    /// read that still needs an answer.
    fn next(&self) -> Option<usize> {
        let free = |job: &Job| self.closed || !self.busy.contains(&job.lane);
        self.pending.iter().position(free)
    }
}

#[derive(Default)]
struct Work {
    queue: Mutex<Queue>,
    ready: Condvar,
}

impl Work {
    fn run(&self) {
        let mut queue = self.queue.lock().unwrap();
        loop {
            queue = self
                .ready
                .wait_while(queue, |q| q.next().is_none() && !q.closed)
                .unwrap();
            let Some(job) = queue.next().and_then(|at| queue.pending.remove(at)) else {
                return;
            };
            let canceled = queue.closed || job.request.cancel.is_cancelled();
            queue.busy.push(job.lane);
            drop(queue);
            let start = if canceled { Err(Errno::EINTR) } else { Ok(()) };
            // A defect in one format must not end the reads of all files.
            let _ = catch_unwind(AssertUnwindSafe(|| (job.reply)(start)));
            queue = self.queue.lock().unwrap();
            if let Some(at) = queue.busy.iter().position(|lane| *lane == job.lane) {
                queue.busy.swap_remove(at);
            }
            self.ready.notify_all();
        }
    }
}

pub(super) struct Decoder {
    work: Arc<Work>,
    workers: Vec<JoinHandle<()>>,
}

impl Decoder {
    pub fn new(workers: usize) -> io::Result<Self> {
        let mut decoder = Self {
            work: Arc::default(),
            workers: Vec::new(),
        };
        for _ in 0..workers {
            let work = Arc::clone(&decoder.work);
            let worker = thread::Builder::new()
                .name("afc-folder-reader".into())
                .spawn(move || work.run())?;
            decoder.workers.push(worker);
        }
        Ok(decoder)
    }

    pub fn submit(
        &self,
        request: Request,
        lane: Lane,
        reply: impl FnOnce(Result<(), Errno>) + Send + 'static,
    ) {
        let mut queue = self.work.queue.lock().unwrap();
        let error = if queue.closed || request.cancel.is_cancelled() {
            Errno::EINTR
        } else if queue.pending.len() >= MAX_WAITING {
            Errno::EAGAIN
        } else {
            queue.pending.push_back(Job {
                request,
                lane,
                reply: Box::new(reply),
            });
            self.work.ready.notify_one();
            return;
        };
        drop(queue);
        reply(Err(error));
    }

    pub fn interrupt(&self, id: u64) {
        let mut queue = self.work.queue.lock().unwrap();
        let canceled = queue
            .pending
            .iter()
            .position(|job| job.request.id == id)
            .and_then(|i| queue.pending.remove(i));
        drop(queue);
        if let Some(job) = canceled {
            (job.reply)(Err(Errno::EINTR));
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.work.queue.lock().unwrap().closed = true;
        self.work.ready.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}
