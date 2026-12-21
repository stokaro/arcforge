//! A single cache owner works through compressed reads in order. Never
//! occupy the FUSE dispatch threads waiting for a decode, including for
//! an interrupt of a read that is still in the queue.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use fuser::Errno;

use super::activity::Request;

const MAX_WAITING: usize = 128;

type Reply = Box<dyn FnOnce(Result<(), Errno>) + Send>;

struct Job {
    request: Request,
    reply: Reply,
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<Job>,
    closed: bool,
}

#[derive(Default)]
struct Work {
    queue: Mutex<Queue>,
    ready: Condvar,
}

pub(super) struct Decoder {
    work: Arc<Work>,
    worker: Option<JoinHandle<()>>,
}

impl Decoder {
    pub fn new() -> io::Result<Self> {
        let work = Arc::new(Work::default());
        let next = Arc::clone(&work);
        let worker = thread::Builder::new()
            .name("afc-folder-reader".into())
            .spawn(move || {
                loop {
                    let current = next.queue.lock().unwrap();
                    let mut queue = next
                        .ready
                        .wait_while(current, |q| q.pending.is_empty() && !q.closed)
                        .unwrap();
                    let Some(job) = queue.pending.pop_front() else {
                        return;
                    };
                    let canceled = queue.closed || job.request.cancel.is_cancelled();
                    drop(queue);
                    (job.reply)(if canceled { Err(Errno::EINTR) } else { Ok(()) });
                }
            })?;
        Ok(Self {
            work,
            worker: Some(worker),
        })
    }

    pub fn submit(&self, request: Request, reply: impl FnOnce(Result<(), Errno>) + Send + 'static) {
        let mut queue = self.work.queue.lock().unwrap();
        let error = if queue.closed || request.cancel.is_cancelled() {
            Errno::EINTR
        } else if queue.pending.len() >= MAX_WAITING {
            Errno::EAGAIN
        } else {
            queue.pending.push_back(Job {
                request,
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
        self.work.ready.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
