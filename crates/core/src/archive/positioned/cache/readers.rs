//! Several readers of one mounted archive. Each decode owns a cache, so a
//! long pass over a solid stream does not hold up the files of others.

use std::io::Write;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::neighbors::MAX_BATCH;
use super::{DecodedCache, FolderReadProgress, Outlet, PositionedReads, check};
use crate::archive::folder_index::{FolderIndex, FolderItem, ItemId};
use crate::archive::{ArchiveError, ArchiveLimits, CancellationToken, EntryId, StreamLimits};

/// A cancellation flag cannot wake a waiting reader. Look at it this often.
const CANCEL_POLL: Duration = Duration::from_millis(25);

/// How much longer than its own decode a reader waits for a shared one.
/// Files of one group end within a read-ahead batch of each other.
const WORTH_WAITING: u64 = MAX_BATCH;

/// Do not evict a copy that a program read this recently. Two programs that
/// each read a large file would otherwise make each other decode again.
const IN_USE: Duration = Duration::from_secs(1);

/// The most that one read of a copy returns.
const COPY_CHUNK: usize = 128 * 1024;

/// How long such a copy can keep another file waiting.
const PATIENCE: Duration = Duration::from_secs(10);

/// A fixed number of caches over the same checked listing. All their copies
/// together stay within the byte limit of the first one, except that a file
/// over the limit gets a copy when no other one is in use.
#[derive(Debug)]
pub struct FolderReaders {
    reads: PositionedReads,
    pool: Mutex<Pool>,
    changed: Condvar,
}

#[derive(Debug)]
struct Pool {
    /// The most recently used cache is last. A new decode takes the first
    /// one and leaves the copies that a program is reading in place.
    idle: Vec<DecodedCache>,
    busy: Vec<Busy>,
    next: u64,
    /// The most that the copies of all workers may hold.
    max_bytes: u64,
}

#[derive(Debug)]
struct Busy {
    worker: u64,
    /// The files on their way. None while the worker is still choosing.
    group: Option<Vec<EntryId>>,
    /// The copies that come back with the cache.
    held: Vec<EntryId>,
    /// What this worker has yet to decode, and nobody knows at the start.
    left: u64,
    /// The size of its copies at the start, and the most it can reach.
    kept: u64,
    lease: u64,
}

impl Pool {
    /// Make room for a worker with the idle cache `at` and return the size
    /// its copies can reach. `missing` is the size of a file it has to
    /// decode. None means that the room is in use now.
    fn reserve(&mut self, at: usize, missing: Option<u64>, waited: Duration) -> Option<u64> {
        let need = match missing {
            Some(size) => size,
            // An empty file needs a cache that is not at its limit.
            None => u64::from(self.idle[at].bytes() == 0),
        };
        let leased: u64 = self.busy.iter().map(|busy| busy.lease).sum();
        let held: u64 = self.idle.iter().map(DecodedCache::bytes).sum();
        // A file over the limit gets its room alone. The free space of the
        // disk then is the limit.
        let limit = self.max_bytes.max(need);
        let mut free = limit.saturating_sub(leased + held);
        if free < need {
            let idle = if waited < PATIENCE {
                IN_USE
            } else {
                Duration::ZERO
            };
            let room: u64 = self.idle.iter().map(|cache| cache.evictable(idle)).sum();
            if free + room < need {
                return None;
            }
            for cache in &mut self.idle {
                free += cache.evict(need.saturating_sub(free), idle);
            }
        }
        let ahead = if missing.is_some() { WORTH_WAITING } else { 0 };
        Some(self.idle[at].bytes() + free.min(need + ahead))
    }
}

impl FolderReaders {
    /// `count` includes the given cache. The copies of all caches share its
    /// byte limit, and each cache holds up to its number of files.
    pub fn new(cache: DecodedCache, count: usize) -> Self {
        let max_bytes = cache.limits().max_bytes;
        let mut idle: Vec<_> = (1..count).map(|_| cache.for_another_worker()).collect();
        let reads = cache.direct_reads().clone();
        idle.push(cache);
        Self {
            reads,
            pool: Mutex::new(Pool {
                idle,
                busy: Vec::new(),
                next: 0,
                max_bytes,
            }),
            changed: Condvar::new(),
        }
    }

    /// Prepare a file and hand its cache to `read`. If another worker is
    /// about to deliver the same file, wait for it instead of doing the
    /// work twice. A file near the start of a long group does not wait. A
    /// file that does not fit beside those in use waits until it does.
    pub fn read<T>(
        &self,
        index: &FolderIndex,
        item: ItemId,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(FolderReadProgress<'_>),
        read: impl FnOnce(&mut DecodedCache) -> T,
    ) -> Result<T, ArchiveError> {
        let start = Instant::now();
        let file = index.item(item).ok_or(ArchiveError::SourceChanged)?;
        let entry = data_entry(file)?;
        let size = file.size.unwrap_or_default();
        let mut worker = self.take(entry, size, Use::Copy, cancel, limits.deadline(start))?;
        let limits = limits.remaining(start);
        let id = worker.id;
        let cache = worker.cache.as_mut().expect("a worker owns its cache");
        cache.prepare_folder_read_with(index, item, &limits, cancel, &mut |at| {
            self.announce(id, index, at);
            progress(at);
        })?;
        Ok(read(cache))
    }

    /// Decode a file straight into `sink`, without a private copy. The bytes
    /// come before their checksum is known, and only success vouches for
    /// them. If read-ahead left a copy, that one is delivered and dropped.
    pub fn stream(
        &self,
        index: &FolderIndex,
        item: ItemId,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(FolderReadProgress<'_>),
        sink: &mut dyn Write,
    ) -> Result<(), ArchiveError> {
        let start = Instant::now();
        let file = index.item(item).ok_or(ArchiveError::SourceChanged)?;
        let entry = data_entry(file)?;
        let size = file.size.unwrap_or_default();
        let deadline = limits.deadline(start);
        let mut worker = self.take(entry, size, Use::Stream, cancel, deadline)?;
        let limits = limits.remaining(start);
        let id = worker.id;
        let cache = worker.cache.as_mut().expect("a worker owns its cache");
        if cache.holds(entry) {
            let checks = ArchiveLimits::default();
            let mut at = 0;
            while at < size {
                let bytes = cache
                    .read_at(entry, at, COPY_CHUNK, &checks, cancel)?
                    .filter(|bytes| !bytes.is_empty())
                    .ok_or(ArchiveError::SourceChanged)?;
                sink.write_all(&bytes)?;
                at += bytes.len() as u64;
            }
            cache.remove(entry);
            return Ok(());
        }
        let mut outlet = Outlet::new(entry, sink);
        let mut report = |at: FolderReadProgress<'_>| {
            self.announce(id, index, at);
            progress(at);
        };
        cache.stream_folder_read(index, item, &limits, cancel, &mut report, &mut outlet)
    }

    /// Whether a private copy of this file is ready.
    pub fn holds(&self, entry: EntryId) -> bool {
        self.pool().idle.iter().any(|cache| cache.holds(entry))
    }

    /// The number of private copies in the caches that nobody is using.
    pub fn files(&self) -> usize {
        self.pool().idle.iter().map(DecodedCache::files).sum()
    }

    /// The size of those copies.
    pub fn bytes(&self) -> u64 {
        self.pool().idle.iter().map(DecodedCache::bytes).sum()
    }

    fn pool(&self) -> MutexGuard<'_, Pool> {
        self.pool.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn announce(&self, worker: u64, index: &FolderIndex, at: FolderReadProgress<'_>) {
        let mut pool = self.pool();
        let busy = pool.busy.iter_mut().find(|busy| busy.worker == worker);
        if let Some(busy) = busy {
            busy.left = at.total.saturating_sub(at.decoded);
            if busy.group.as_deref() != Some(at.entries) {
                busy.group = Some(at.entries.to_vec());
                // Give back what read-ahead did not take.
                let size = |&id: &EntryId| index.item(index.for_entry(id)?)?.size;
                let group: u64 = at.entries.iter().filter_map(size).sum();
                busy.lease = busy.lease.min(busy.kept.saturating_add(group));
                self.changed.notify_all();
            }
        }
    }

    fn take(
        &self,
        entry: EntryId,
        size: u64,
        usage: Use,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<Worker<'_>, ArchiveError> {
        let work = self
            .reads
            .session
            .decoded_before(entry)
            .saturating_add(size);
        // When this file first found no room.
        let mut waiting = None;
        let mut pool = self.pool();
        loop {
            check(cancel, deadline)?;
            let hit = pool.idle.iter().rposition(|cache| cache.holds(entry));
            let coming = || {
                pool.busy.iter().any(|busy| match &busy.group {
                    Some(group) => {
                        (group.contains(&entry) || busy.held.contains(&entry))
                            && busy.left <= work.saturating_add(WORTH_WAITING)
                    }
                    None => true,
                })
            };
            let found = match hit {
                Some(at) => Some(at),
                None if coming() => None,
                None => match usage {
                    Use::Copy => (!pool.idle.is_empty()).then_some(0),
                    // A long stream keeps the copies of its cache from the
                    // others. Take the one with the least.
                    Use::Stream => (0..pool.idle.len()).min_by_key(|&n| pool.idle[n].bytes()),
                },
            };
            let room = match usage {
                // An empty file still takes a place.
                Use::Copy => size.max(1),
                Use::Stream => 0,
            };
            let missing = hit.is_none().then_some(room);
            let waited = waiting.map_or(Duration::ZERO, |since: Instant| since.elapsed());
            let lease = found.and_then(|at| Some((at, pool.reserve(at, missing, waited)?)));
            if found.is_some() && lease.is_none() {
                waiting.get_or_insert_with(Instant::now);
            }
            if let Some((at, lease)) = lease {
                let mut cache = pool.idle.remove(at);
                cache.limits.max_bytes = lease;
                let id = pool.next;
                pool.next += 1;
                pool.busy.push(Busy {
                    worker: id,
                    group: hit.map(|_| Vec::new()),
                    held: cache.entries().collect(),
                    left: 0,
                    kept: cache.bytes(),
                    lease,
                });
                return Ok(Worker {
                    readers: self,
                    id,
                    cache: Some(cache),
                });
            }
            pool = self
                .changed
                .wait_timeout(pool, CANCEL_POLL)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// What becomes of the requested file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Use {
    Copy,
    Stream,
}

fn data_entry(file: &FolderItem) -> Result<EntryId, ArchiveError> {
    file.data_entry
        .ok_or_else(|| ArchiveError::Unsupported("this folder item has no file data".into()))
}

/// A cache on loan. It goes back however the read ends.
struct Worker<'a> {
    readers: &'a FolderReaders,
    id: u64,
    cache: Option<DecodedCache>,
}

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        let mut pool = self.readers.pool();
        pool.busy.retain(|busy| busy.worker != self.id);
        if let Some(mut cache) = self.cache.take() {
            if std::thread::panicking() {
                // The defect may have left the accounting half done.
                cache.clear();
            }
            pool.idle.push(cache);
        }
        drop(pool);
        self.readers.changed.notify_all();
    }
}
