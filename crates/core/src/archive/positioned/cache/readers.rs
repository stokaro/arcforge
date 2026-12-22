//! Several readers of one mounted archive. Each decode owns a cache, so a
//! long pass over a solid stream does not hold up the files of others.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::neighbors::MAX_BATCH;
use super::{DecodedCache, FolderReadProgress, PositionedReads, check};
use crate::archive::folder_index::{FolderIndex, ItemId};
use crate::archive::{ArchiveError, CancellationToken, EntryId, StreamLimits};

/// A cancellation flag cannot wake a waiting reader. Look at it this often.
const CANCEL_POLL: Duration = Duration::from_millis(25);

/// How much longer than its own decode a reader waits for a shared one.
/// Files of one group end within a read-ahead batch of each other.
const WORTH_WAITING: u64 = MAX_BATCH;

/// A fixed number of caches over the same checked listing.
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
}

impl FolderReaders {
    /// `count` includes the given cache. Each cache has its own limits.
    pub fn new(cache: DecodedCache, count: usize) -> Self {
        let mut idle: Vec<_> = (1..count).map(|_| cache.for_another_worker()).collect();
        let reads = cache.direct_reads().clone();
        idle.push(cache);
        Self {
            reads,
            pool: Mutex::new(Pool {
                idle,
                busy: Vec::new(),
                next: 0,
            }),
            changed: Condvar::new(),
        }
    }

    /// Prepare a file and hand its cache to `read`. If another worker is
    /// about to deliver the same file, wait for it instead of doing the
    /// work twice. A file near the start of a long group does not wait.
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
        let entry = file
            .data_entry
            .ok_or_else(|| ArchiveError::Unsupported("this folder item has no file data".into()))?;
        let work = self
            .reads
            .session
            .decoded_before(entry)
            .saturating_add(file.size.unwrap_or_default());
        let mut worker = self.take(entry, work, cancel, limits.deadline(start))?;
        let limits = StreamLimits {
            operation_timeout: limits.operation_timeout.saturating_sub(start.elapsed()),
            ..limits.clone()
        };
        let id = worker.id;
        let cache = worker.cache.as_mut().expect("a worker owns its cache");
        cache.prepare_folder_read_with(index, item, &limits, cancel, &mut |at| {
            self.announce(id, at);
            progress(at);
        })?;
        Ok(read(cache))
    }

    /// The number of private copies in the caches that nobody is using.
    pub fn files(&self) -> usize {
        self.pool().idle.iter().map(DecodedCache::files).sum()
    }

    fn pool(&self) -> MutexGuard<'_, Pool> {
        self.pool.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn announce(&self, worker: u64, at: FolderReadProgress<'_>) {
        let mut pool = self.pool();
        let busy = pool.busy.iter_mut().find(|busy| busy.worker == worker);
        if let Some(busy) = busy {
            busy.left = at.total.saturating_sub(at.decoded);
            if busy.group.as_deref() != Some(at.entries) {
                busy.group = Some(at.entries.to_vec());
                self.changed.notify_all();
            }
        }
    }

    fn take(
        &self,
        entry: EntryId,
        work: u64,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<Worker<'_>, ArchiveError> {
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
                None => (!pool.idle.is_empty()).then_some(0),
            };
            if let Some(at) = found {
                let cache = pool.idle.remove(at);
                let id = pool.next;
                pool.next += 1;
                pool.busy.push(Busy {
                    worker: id,
                    group: hit.map(|_| Vec::new()),
                    held: cache.entries().collect(),
                    left: 0,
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
