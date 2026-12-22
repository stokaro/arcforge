//! Several readers of one mounted archive. A long decode, or a program that
//! pauses in the middle of a file, does not hold up the files of others.

use std::io::Write;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::copies::Copies;
use super::neighbors::MAX_BATCH;
use super::{DecodedCache, FolderReadProgress, Outlet, PositionedMember, check};
use crate::archive::folder_index::{FolderIndex, FolderItem, ItemId};
use crate::archive::{ArchiveError, ArchiveLimits, CancellationToken, EntryId, StreamLimits};

/// A cancellation flag cannot wake a waiting reader. Look at it this often.
const CANCEL_POLL: Duration = Duration::from_millis(25);

/// How much longer than its own decode a reader waits for a shared one.
/// Files of one group end within a read-ahead batch of each other.
const WORTH_WAITING: u64 = MAX_BATCH;

/// The most that one read of a copy returns.
const COPY_CHUNK: usize = 128 * 1024;

/// A few decoders over one checked listing, and the copies they made. A
/// decoder never keeps a copy that is ready from another reader.
#[derive(Debug)]
pub struct FolderReaders {
    /// Makes the empty cache of each decoder.
    empty: DecodedCache,
    decoders: usize,
    pool: Mutex<Pool>,
    changed: Condvar,
}

#[derive(Debug)]
struct Pool {
    copies: Copies<PositionedMember>,
    busy: Vec<Busy>,
    next: u64,
    /// False after a damaged neighbor spoiled a batch.
    read_ahead: bool,
}

/// A decoder at work.
#[derive(Debug)]
struct Busy {
    worker: u64,
    /// The copies on their way. None while the worker is still choosing.
    group: Option<Vec<EntryId>>,
    /// What this worker has yet to decode, and nobody knows at the start.
    left: u64,
}

/// A place in a file, for one read of a private copy.
#[derive(Clone, Copy, Debug)]
struct Place {
    entry: EntryId,
    size: u64,
    /// Where the read ends.
    end: u64,
}

enum Turn<'a> {
    Ready(Arc<PositionedMember>),
    Decode(Box<Worker<'a>>),
}

impl FolderReaders {
    /// Up to `decoders` files decode at the same time. The limits of `cache`
    /// hold for the copies that no program is using.
    pub fn new(mut cache: DecodedCache, decoders: usize) -> Self {
        let mut copies = Copies::new(cache.limits());
        let now = Instant::now();
        for (entry, member) in cache.take() {
            copies.add(entry, member.size(), member, now);
        }
        Self {
            empty: cache,
            decoders,
            pool: Mutex::new(Pool {
                copies,
                busy: Vec::new(),
                next: 0,
                read_ahead: true,
            }),
            changed: Condvar::new(),
        }
    }

    /// Read up to 128 KiB of a file, and make a private copy of it first if
    /// there is none. If another worker is about to deliver the same file,
    /// wait for it instead of doing the work twice. A file near the start of
    /// a long group does not wait.
    #[allow(clippy::too_many_arguments)]
    pub fn read_at(
        &self,
        index: &FolderIndex,
        item: ItemId,
        offset: u64,
        length: usize,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(FolderReadProgress<'_>),
    ) -> Result<Vec<u8>, ArchiveError> {
        let start = Instant::now();
        let file = index.item(item).ok_or(ArchiveError::SourceChanged)?;
        let place = Place {
            entry: data_entry(file)?,
            size: file.size.unwrap_or_default(),
            end: offset.saturating_add(length.min(COPY_CHUNK) as u64),
        };
        let copy = match self.prepare(index, item, place, start, limits, cancel, progress) {
            // Copies that no program reads now may stand in the way.
            Err(ArchiveError::SpoolSpace { .. })
                if self.pool().copies.empty_for_space(Instant::now()) =>
            {
                self.prepare(index, item, place, start, limits, cancel, progress)?
            }
            copy => copy?,
        };
        copy.read_at(offset, length, &ArchiveLimits::default(), cancel)
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &self,
        index: &FolderIndex,
        item: ItemId,
        place: Place,
        start: Instant,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(FolderReadProgress<'_>),
    ) -> Result<Arc<PositionedMember>, ArchiveError> {
        let room = place.size.max(1);
        let mut worker = match self.take(place, room, cancel, limits.deadline(start))? {
            Turn::Ready(copy) => return Ok(copy),
            Turn::Decode(worker) => worker,
        };
        let id = worker.id;
        let limits = limits.remaining(start);
        worker
            .cache
            .prepare_folder_read_with(index, item, &limits, cancel, &mut |at| {
                self.announce(id, at);
                progress(at);
            })?;
        worker.wanted = Some(place);
        worker
            .cache
            .shared(place.entry)
            .ok_or(ArchiveError::SourceChanged)
    }

    /// Decode a file straight into `sink`, without a private copy. The bytes
    /// come before their checksum is known, and only success vouches for
    /// them. If read-ahead left a copy, that one is delivered and dropped.
    /// Other readers can wait for the small neighbors of a small file, so a
    /// sink that pauses should ask for large files only.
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
        let place = Place {
            entry,
            size,
            end: size,
        };
        let mut worker = match self.take(place, 0, cancel, limits.deadline(start))? {
            Turn::Ready(copy) => {
                let checks = ArchiveLimits::default();
                let mut at = 0;
                while at < size {
                    let bytes = copy.read_at(at, COPY_CHUNK, &checks, cancel)?;
                    if bytes.is_empty() {
                        return Err(ArchiveError::SourceChanged);
                    }
                    sink.write_all(&bytes)?;
                    at += bytes.len() as u64;
                }
                self.pool().copies.remove(entry);
                return Ok(());
            }
            Turn::Decode(worker) => worker,
        };
        let id = worker.id;
        let limits = limits.remaining(start);
        let mut outlet = Outlet::new(entry, sink);
        let mut report = |at: FolderReadProgress<'_>| {
            self.announce(id, at);
            progress(at);
        };
        worker
            .cache
            .stream_folder_read(index, item, &limits, cancel, &mut report, &mut outlet)
    }

    /// Whether a private copy of this file is ready.
    pub fn holds(&self, entry: EntryId) -> bool {
        self.pool().copies.holds(entry)
    }

    /// The number of private copies.
    pub fn files(&self) -> usize {
        self.pool().copies.files()
    }

    /// The size of those copies.
    pub fn bytes(&self) -> u64 {
        self.pool().copies.bytes()
    }

    #[cfg(test)]
    pub(in crate::archive) fn copy_path(&self, entry: EntryId) -> Option<std::path::PathBuf> {
        let copy = self.pool().copies.read(entry, 0, Instant::now())?;
        Some(copy.verified_copy_path()?.to_owned())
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

    /// Get the copy of a file, or a decoder for it. `room` is what a copy
    /// of the file itself needs.
    fn take(
        &self,
        place: Place,
        room: u64,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<Turn<'_>, ArchiveError> {
        let entry = place.entry;
        let session = &self.empty.reads.session;
        let work = session.decoded_before(entry).saturating_add(place.size);
        // The provider can take back its permission while the folder is open.
        self.empty.member_size(entry)?;
        let mut pool = self.pool();
        loop {
            check(cancel, deadline)?;
            if let Some(copy) = pool.copies.read(entry, place.end, Instant::now()) {
                if copy.0.check_private_copy().is_ok() {
                    return Ok(Turn::Ready(copy));
                }
                // Somebody removed the file, such as a cleaner of old
                // temporary files. The archive can still give a new one.
                pool.copies.remove(entry);
            }
            let coming = pool.busy.iter().any(|busy| match &busy.group {
                Some(group) => {
                    group.contains(&entry) && busy.left <= work.saturating_add(WORTH_WAITING)
                }
                None => true,
            });
            if !coming && pool.busy.len() < self.decoders {
                pool.copies.trim(room, Instant::now());
                let mut cache = self.empty.for_another_worker();
                let limit = self.empty.limits.max_bytes;
                cache.limits.max_bytes = room.max(limit.min(room.saturating_add(MAX_BATCH)));
                cache.read_ahead = pool.read_ahead;
                cache.elsewhere = pool.copies.entries().collect();
                let id = pool.next;
                pool.next += 1;
                pool.busy.push(Busy {
                    worker: id,
                    group: None,
                    left: 0,
                });
                return Ok(Turn::Decode(Box::new(Worker {
                    readers: self,
                    id,
                    cache,
                    wanted: None,
                })));
            }
            pool = self
                .changed
                .wait_timeout(pool, CANCEL_POLL)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

fn data_entry(file: &FolderItem) -> Result<EntryId, ArchiveError> {
    file.data_entry
        .ok_or_else(|| ArchiveError::Unsupported("this folder item has no file data".into()))
}

/// A decoder at work. Its copies go to the others however it ends.
struct Worker<'a> {
    readers: &'a FolderReaders,
    id: u64,
    cache: DecodedCache,
    /// The read that this decode was for, once it succeeded.
    wanted: Option<Place>,
}

impl Drop for Worker<'_> {
    fn drop(&mut self) {
        let mut pool = self.readers.pool();
        pool.busy.retain(|busy| busy.worker != self.id);
        pool.read_ahead &= self.cache.read_ahead;
        // A defect may have left the accounting half done.
        if !std::thread::panicking() {
            let now = Instant::now();
            for (entry, member) in self.cache.take() {
                pool.copies.add(entry, member.size(), member, now);
            }
            if let Some(place) = self.wanted {
                pool.copies.read(place.entry, place.end, now);
            }
            pool.copies.trim(0, now);
        }
        drop(pool);
        self.readers.changed.notify_all();
    }
}
