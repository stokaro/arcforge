//! Compressed blocks that are read in turn. The blocks after the one that is
//! needed are decoded on other threads, and the last blocks with parts of
//! several files stay: small files that follow each other often share one.
use super::super::index::{Span, bad};
use super::decoder::Decoder;
use super::packed::Block;
use crate::archive::{
    ArchiveError, CancellationToken, DecoderMemory, derived::Output, source::ReadSource,
};
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// What stays of blocks that several files share.
pub(super) const SHARED: u64 = 4 << 20;
/// What the blocks that are decoded ahead take.
const AHEAD: u64 = 16 << 20;
const MAX_THREADS: usize = 8;
/// Fewer blocks than this are not worth a thread.
const FEW: usize = 4;
/// Nobody wakes a reader that is canceled. It looks at that this often.
const POLL: Duration = Duration::from_millis(25);

/// A decoded block, or what there is of it, and what went wrong.
pub(super) struct Decoded {
    pub data: Vec<u8>,
    pub result: Result<(), ArchiveError>,
}

impl Decoded {
    fn failed(error: ArchiveError) -> Self {
        Self {
            data: Vec::new(),
            result: Err(error),
        }
    }
}

/// The limits of the work ahead.
#[derive(Clone, Copy)]
pub(in crate::archive::views) struct Work<'a> {
    pub cancel: &'a CancellationToken,
    pub deadline: Option<Instant>,
    pub memory: DecoderMemory,
}

struct Job {
    block: Block,
    packed: Vec<u8>,
    data: Vec<u8>,
    cancel: CancellationToken,
    deadline: Option<Instant>,
    done: Sender<(Decoded, Vec<u8>)>,
}

impl Job {
    fn run(mut self, decoder: &mut Decoder) {
        let result = self.cancel.check().and_then(|()| {
            self.block.decode(
                decoder,
                &mut self.packed,
                &mut self.data,
                &self.cancel,
                self.deadline,
            )
        });
        let data = self.data;
        // The reader can be gone.
        let _ = self.done.send((Decoded { data, result }, self.packed));
    }
}

#[derive(Debug)]
struct Pool {
    jobs: Option<Sender<Job>>,
    threads: Vec<JoinHandle<()>>,
}

impl Pool {
    fn new(count: usize) -> Self {
        let (jobs, next) = channel::<Job>();
        let next = Arc::new(Mutex::new(next));
        let threads = (0..count).map_while(|_| {
            let next = Arc::clone(&next);
            let work = move || {
                let mut decoder = Decoder::default();
                loop {
                    let job = next.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    match job {
                        Ok(job) => job.run(&mut decoder),
                        Err(_) => break,
                    }
                }
            };
            let name = "arcforge-blocks".into();
            thread::Builder::new().name(name).spawn(work).ok()
        });
        Self {
            threads: threads.collect(),
            jobs: Some(jobs),
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // Each thread ends with the block that it has.
        self.jobs = None;
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

#[derive(Debug)]
enum State {
    Waiting,
    Failed(ArchiveError),
    Running(Receiver<(Decoded, Vec<u8>)>),
}

#[derive(Debug)]
struct Pending {
    block: Block,
    state: State,
}

#[derive(Debug, Default)]
pub(in crate::archive::views) struct Blocks {
    decoder: Decoder,
    /// Buffers that are free for the next block.
    packed: Vec<Vec<u8>>,
    data: Vec<Vec<u8>>,
    shared: VecDeque<(Span, Vec<u8>)>,
    queue: VecDeque<Pending>,
    /// How many blocks the queue can have.
    ahead: usize,
    pool: Option<Pool>,
}

/// How many threads may help with blocks like this one.
fn threads(block: &Block, memory: DecoderMemory) -> usize {
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let fits = |count: &usize| {
        let needed = (*count as u64).saturating_mul(block.memory());
        memory.limit_for(needed.saturating_add(AHEAD)).is_none()
    };
    let count = (2..=cores.min(MAX_THREADS)).rev().find(fits);
    count.unwrap_or(0)
}

impl Blocks {
    fn has(&self, area: Span) -> bool {
        self.shared.iter().any(|(kept, _)| *kept == area)
            || self.queue.iter().any(|next| next.block.source == area)
    }

    /// Forget the blocks ahead: something else is read now.
    pub fn restart(&mut self) {
        self.queue.clear();
        self.ahead = 0;
    }

    /// Start on the blocks that `next` gives, which are needed after each
    /// other from now on.
    pub fn prepare(
        &mut self,
        source: &dyn ReadSource,
        work: Work<'_>,
        next: &mut dyn FnMut() -> Option<Block>,
    ) {
        let most = self
            .pool
            .as_ref()
            .map_or(FEW, |pool| 2 * pool.threads.len());
        // Somebody may want only the start of a file.
        self.ahead = (2 * self.ahead).clamp(FEW, most.max(FEW));
        let mut held: u64 = self.queue.iter().map(|next| next.block.held()).sum();
        while self.queue.len() < self.ahead && held < AHEAD {
            let Some(block) = next() else {
                break;
            };
            if !self.has(block.source) {
                held += block.held();
                self.queue.push_back(Pending {
                    block,
                    state: State::Waiting,
                });
            }
        }
        if self.pool.is_none() {
            if self.queue.len() < FEW {
                return;
            }
            self.pool = Some(Pool::new(threads(&self.queue[0].block, work.memory)));
        }
        let Some(pool) = self.pool.as_ref().filter(|pool| !pool.threads.is_empty()) else {
            return;
        };
        for pending in &mut self.queue {
            if !matches!(pending.state, State::Waiting) {
                continue;
            }
            let mut packed = self.packed.pop().unwrap_or_default();
            if let Err(error) = pending.block.read(source, &mut packed, work.cancel) {
                pending.state = State::Failed(error);
                continue;
            }
            let (done, result) = channel();
            let job = Job {
                block: pending.block,
                packed,
                data: self.data.pop().unwrap_or_default(),
                cancel: work.cancel.clone(),
                deadline: work.deadline,
                done,
            };
            let sent = pool
                .jobs
                .as_ref()
                .is_some_and(|jobs| jobs.send(job).is_ok());
            pending.state = if sent {
                State::Running(result)
            } else {
                State::Failed(bad("a compressed block was not decoded"))
            };
        }
    }

    /// A block that stayed because other files have parts of it.
    pub(super) fn kept(&mut self, area: Span) -> Option<&[u8]> {
        let at = self.shared.iter().position(|(kept, _)| *kept == area)?;
        let kept = self.shared.remove(at)?;
        self.shared.push_back(kept);
        self.shared.back().map(|(_, data)| data.as_slice())
    }

    /// The data of a block: the one that a thread decoded, or else decoded
    /// here.
    pub(super) fn take(
        &mut self,
        block: &Block,
        source: &dyn ReadSource,
        out: &Output<'_>,
    ) -> Decoded {
        let found = self
            .queue
            .iter()
            .position(|next| next.block.source == block.source)
            .and_then(|at| {
                // The ones before it were for entries that were left out.
                self.queue.drain(..at);
                self.queue.pop_front()
            });
        match found.map(|pending| pending.state) {
            None | Some(State::Waiting) => self.decode(block, source, out),
            Some(State::Failed(error)) => Decoded::failed(error),
            Some(State::Running(done)) => loop {
                if let Err(error) = out.check() {
                    return Decoded::failed(error);
                }
                match done.recv_timeout(POLL) {
                    Ok((decoded, packed)) => {
                        self.packed.push(packed);
                        return decoded;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => {
                        return Decoded::failed(bad("a compressed block was not decoded"));
                    }
                }
            },
        }
    }

    fn decode(&mut self, block: &Block, source: &dyn ReadSource, out: &Output<'_>) -> Decoded {
        let mut packed = self.packed.pop().unwrap_or_default();
        let mut data = self.data.pop().unwrap_or_default();
        data.clear();
        let result = block.read(source, &mut packed, out.cancel).and_then(|()| {
            block.decode(
                &mut self.decoder,
                &mut packed,
                &mut data,
                out.cancel,
                out.deadline,
            )
        });
        self.packed.push(packed);
        Decoded { data, result }
    }

    /// Take the buffer of a block back, or keep its data for other files.
    pub(super) fn give_back(&mut self, area: Span, data: Vec<u8>, keep: bool) {
        if !keep {
            self.data.push(data);
            return;
        }
        self.shared.push_back((area, data));
        let mut held: u64 = self.shared.iter().map(|(_, b)| b.capacity() as u64).sum();
        while held > SHARED && self.shared.len() > 1 {
            if let Some((_, old)) = self.shared.pop_front() {
                held -= old.capacity() as u64;
                self.data.push(old);
            }
        }
    }
}
