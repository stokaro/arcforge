//! Private, checked copies of explicitly requested files in one archive.

mod listing;
mod neighbors;
mod outlet;
mod readers;

pub use self::neighbors::FolderReadProgress;
pub use self::readers::FolderReaders;

use self::listing::{Listing, Member};
use self::outlet::Outlet;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{PositionedMember, PositionedReads, check};
use crate::archive::source::{SpoolWriter, TraversalBudget, TraversalLimits};
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryAccess, EntryId,
    StreamLimits, StreamProgress, StreamTotals, preview_spool,
};

/// Limits on live payloads and private files. Both must fit, including
/// while decoding a batch. A zero limit disables the cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CacheLimits {
    pub max_files: usize,
    pub max_bytes: u64,
}

#[derive(Debug)]
struct Slot {
    last_use: u64,
    used: Instant,
    member: PositionedMember,
}

/// A worker's cache for one opened archive. Requesting a batch shares one
/// decoder pass over a solid source. Only copied bytes leave the cache.
/// Clear or drop the cache at unmount.
pub struct DecodedCache {
    listing: Arc<Listing>,
    permits_spooling: bool,
    read_ahead: bool,
    reads: PositionedReads,
    limits: CacheLimits,
    slots: BTreeMap<EntryId, Slot>,
    order: BTreeSet<(u64, EntryId)>,
    clock: u64,
    bytes: u64,
}

impl std::fmt::Debug for DecodedCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecodedCache")
            .field("limits", &self.limits)
            .field("files", &self.files())
            .field("bytes", &self.bytes())
            .finish_non_exhaustive()
    }
}

impl DecodedCache {
    /// Check the listing once. Keep the existing snapshot by reference.
    pub fn new(
        snapshot: Arc<ArchiveSnapshot>,
        limits: CacheLimits,
        checks: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let reads = snapshot.positioned_reads(checks, cancel)?;
        let permits_spooling = snapshot.permits_spooling();
        Ok(Self::empty(
            Listing::Shared(snapshot),
            permits_spooling,
            reads,
            limits,
        ))
    }

    /// Take ownership of a listing after building the folder index. Keep a
    /// compact copy of the metadata needed to prepare members, releasing
    /// per-entry edit and display state before the mount becomes ready.
    pub fn for_folder(
        snapshot: ArchiveSnapshot,
        limits: CacheLimits,
        checks: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let deadline = checks.deadline(Instant::now());
        let reads = snapshot.positioned_reads(checks, cancel)?;
        let permits_spooling = snapshot.permits_spooling();
        let listing = Listing::compact(snapshot, cancel, deadline)?;
        reads.check_source()?;
        check(cancel, deadline)?;
        Ok(Self::empty(listing, permits_spooling, reads, limits))
    }

    fn empty(
        listing: Listing,
        permits_spooling: bool,
        reads: PositionedReads,
        limits: CacheLimits,
    ) -> Self {
        let limits = CacheLimits {
            max_files: limits.max_files.min(reads.entry_count as usize),
            ..limits
        };
        Self {
            listing: Arc::new(listing),
            permits_spooling,
            read_ahead: true,
            reads,
            limits,
            slots: BTreeMap::new(),
            order: BTreeSet::new(),
            clock: 0,
            bytes: 0,
        }
    }

    /// An empty cache for another worker on the same checked listing. A
    /// long decode in one worker then does not hold up the files of others.
    fn for_another_worker(&self) -> Self {
        Self {
            listing: Arc::clone(&self.listing),
            permits_spooling: self.permits_spooling,
            read_ahead: true,
            reads: self.reads.clone(),
            limits: self.limits,
            slots: BTreeMap::new(),
            order: BTreeSet::new(),
            clock: 0,
            bytes: 0,
        }
    }

    /// Clone this reader to serve directly addressable files independently
    /// while a worker owns the cache. Both use the same verified session.
    pub fn direct_reads(&self) -> &PositionedReads {
        &self.reads
    }

    pub fn limits(&self) -> CacheLimits {
        self.limits
    }

    pub fn files(&self) -> usize {
        self.slots.len()
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Drop the private copy of a file that the caller has passed on.
    pub fn remove(&mut self, entry: EntryId) {
        if let Some(slot) = self.slots.remove(&entry) {
            self.order.remove(&(slot.last_use, entry));
            self.bytes -= slot.member.size();
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.order.clear();
        self.clock = 0;
        self.bytes = 0;
    }

    /// The size of the copies that nobody has read for `idle`.
    fn evictable(&self, idle: Duration) -> u64 {
        self.slots
            .values()
            .filter(|slot| slot.used.elapsed() >= idle)
            .map(|slot| slot.member.size())
            .sum()
    }

    /// Drop such copies until at least `bytes` are free, the least recently
    /// used one first. Return how much that was.
    fn evict(&mut self, bytes: u64, idle: Duration) -> u64 {
        let mut freed = 0;
        for (age, id) in self.order.clone() {
            if freed >= bytes {
                break;
            }
            if self.slots[&id].used.elapsed() < idle {
                continue;
            }
            self.order.remove(&(age, id));
            if let Some(slot) = self.slots.remove(&id) {
                freed += slot.member.size();
            }
        }
        self.bytes -= freed;
        freed
    }

    /// Whether a read of this entry needs no decoding.
    pub fn holds(&self, entry: EntryId) -> bool {
        self.slots.contains_key(&entry)
    }

    fn entries(&self) -> impl Iterator<Item = EntryId> {
        self.slots.keys().copied()
    }

    /// Read up to 128 KiB without decoding. A successful read marks the
    /// entry recently used. A miss or error leaves eviction order intact.
    pub fn read_at(
        &mut self,
        entry: EntryId,
        offset: u64,
        requested: usize,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<Vec<u8>>, ArchiveError> {
        let deadline = super::read_deadline(limits, cancel)?;
        let member = self.member(entry, cancel)?;
        check(cancel, deadline)?;
        let Some(member) = member else {
            return Ok(None);
        };
        let bytes = member.read_at(offset, requested, limits, cancel)?;
        check(cancel, deadline)?;
        self.touch(entry)?;
        Ok(Some(bytes))
    }

    pub(in crate::archive) fn member(
        &self,
        entry: EntryId,
        cancel: &CancellationToken,
    ) -> Result<Option<&PositionedMember>, ArchiveError> {
        cancel.check()?;
        self.reads.origin.source.check_unchanged()?;
        cancel.check()?;
        self.listing.member(entry)?;
        Ok(self.slots.get(&entry).map(|slot| &slot.member))
    }

    /// Prepare exactly the requested data entries. Progress and totals count
    /// misses. Hits still count toward the caller's entry and size limits.
    /// No new copy is visible until the complete stream passes its checks.
    /// Older, unrelated copies may have been evicted if decoding fails.
    pub fn prepare(
        &mut self,
        entries: &[EntryId],
        limits: &StreamLimits,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamTotals, ArchiveError> {
        self.prepare_group(entries, None, None, limits, cancel, progress)
    }

    fn prepare_group(
        &mut self,
        entries: &[EntryId],
        requested_file: Option<EntryId>,
        outlet: Option<&mut Outlet<'_>>,
        limits: &StreamLimits,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamTotals, ArchiveError> {
        let deadline = limits.deadline(Instant::now());
        check(cancel, deadline)?;
        self.reads.origin.source.check_unchanged()?;
        // This file gets no copy and takes no room.
        let through = outlet.as_ref().map(|outlet| outlet.entry);
        let copies = entries.len() - usize::from(through.is_some());
        if copies > self.limits.max_files
            || entries.len() as u64 > limits.max_entries
            || (copies > 0 && self.limits.max_bytes == 0)
        {
            return Err(ArchiveError::LimitExceeded("decoded cache capacity".into()));
        }
        let mut group = BTreeSet::new();
        let mut missing = BTreeMap::new();
        let mut bytes = 0u64;
        let mut kept = 0u64;
        for &id in entries {
            check(cancel, deadline)?;
            if !group.insert(id) {
                return Err(ArchiveError::Unsupported("duplicate cache entry".into()));
            }
            let size = self.member_size(id)?;
            bytes = bytes.checked_add(size).ok_or_else(size_limit)?;
            if through != Some(id) {
                kept += size;
            }
            if size > limits.max_entry_bytes
                || bytes > limits.max_total_bytes
                || kept > self.limits.max_bytes
            {
                return Err(size_limit());
            }
            if let Some(slot) = self.slots.get(&id) {
                slot.member.0.check_private_copy()?;
            } else {
                missing.insert(id, size);
            }
        }
        self.clock
            .checked_add(entries.len() as u64)
            .ok_or_else(clock_limit)?;
        check(cancel, deadline)?;
        let totals = if missing.is_empty() {
            self.reads.origin.source.check_unchanged()?;
            check(cancel, deadline)?;
            StreamTotals::default()
        } else {
            self.decode(&group, missing, outlet, limits, deadline, cancel, progress)?
        };
        // Refresh in the order requested by the caller, independent of
        // the order in which the provider had to decode the entries.
        for &id in entries {
            if through == Some(id) {
                continue;
            }
            if requested_file.is_some_and(|file| file != id) {
                // A new neighbor has no client access yet. Evict it before
                // any file the user has read, until its first real hit.
                debug_assert_eq!(self.slots[&id].last_use, 0);
                self.order.insert((0, id));
            } else {
                self.touch(id)?;
            }
        }
        Ok(totals)
    }

    fn touch(&mut self, id: EntryId) -> Result<(), ArchiveError> {
        let slot = self
            .slots
            .get_mut(&id)
            .ok_or(ArchiveError::EntryNotFound(id))?;
        let tick = self.clock.checked_add(1).ok_or_else(clock_limit)?;
        self.order.remove(&(slot.last_use, id));
        self.clock = tick;
        slot.last_use = tick;
        slot.used = Instant::now();
        self.order.insert((tick, id));
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn decode(
        &mut self,
        group: &BTreeSet<EntryId>,
        missing: BTreeMap<EntryId, u64>,
        mut outlet: Option<&mut Outlet<'_>>,
        limits: &StreamLimits,
        deadline: Option<Instant>,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<StreamTotals, ArchiveError> {
        let through = outlet.as_ref().map(|outlet| outlet.entry);
        let copies = missing.iter().filter(|(id, _)| through != Some(**id));
        let count = copies.clone().count();
        let needed = copies.map(|(_, size)| size).sum();
        let budget = TraversalBudget::new(
            TraversalLimits {
                max_read_bytes: limits.max_read_bytes,
                max_decoded_bytes: limits.max_total_bytes,
                max_temp_bytes: needed,
                time_limit: deadline.map_or(std::time::Duration::MAX, |end| {
                    end.saturating_duration_since(Instant::now())
                }),
                ..TraversalLimits::default()
            },
            cancel,
        );
        let request = StreamLimits {
            max_entries: missing.len() as u64,
            ..budget.stream_limits(limits.max_entry_bytes, limits.decoder_memory)
        };
        let mut stream =
            self.reads
                .session
                .begin_positioned_stream(&self.reads, &request, cancel)?;
        stream.preflight_entries(&mut missing.keys().copied())?;
        let victims = self.victims(group, count, needed, cancel, deadline)?;
        for (age, id) in victims {
            check(cancel, deadline)?;
            if let Some(slot) = self.slots.remove(&id) {
                self.order.remove(&(age, id));
                self.bytes -= slot.member.size();
            }
        }
        let mut ready = Vec::new();
        for (id, size) in missing {
            check(cancel, deadline)?;
            if let Some(outlet) = outlet.as_deref_mut().filter(|outlet| outlet.entry == id) {
                let copied = stream.copy_entry(id, outlet, progress)?;
                if copied.entry_id != id || copied.bytes_written != size {
                    return Err(ArchiveError::InvalidArchive(
                        "a file disagrees with its recorded size".into(),
                    ));
                }
                continue;
            }
            let mut writer = SpoolWriter::create(&budget, "payload", Some(size), size)?;
            let copied = stream.copy_entry(id, &mut writer, progress)?;
            let backing = Arc::clone(&self.reads.origin.source);
            let (spool, integrity) =
                preview_spool::finish_copy(self.listing.origin(id)?, backing, writer, copied)?;
            let range = preview_spool::spool_range(id, spool, integrity);
            ready.push((id, PositionedMember(range)));
        }
        let totals = stream.finish()?;
        budget.charge_read(totals.bytes_read)?;
        // A progress callback or a long decode can separate the first
        // check from publication. Recheck both old and newly written files.
        for id in group {
            check(cancel, deadline)?;
            if let Some(slot) = self.slots.get(id) {
                slot.member.0.check_private_copy()?;
            }
        }
        for (_, member) in &ready {
            check(cancel, deadline)?;
            member.0.check_private_copy()?;
        }
        self.reads.origin.source.check_unchanged()?;
        check(cancel, deadline)?;
        for (id, member) in ready {
            self.bytes += member.size();
            self.slots.insert(
                id,
                Slot {
                    last_use: 0,
                    used: Instant::now(),
                    member,
                },
            );
        }
        Ok(totals)
    }

    fn member_size(&self, id: EntryId) -> Result<u64, ArchiveError> {
        let kind = self.listing.member(id)?;
        if matches!(kind, Member::Link) {
            return Err(ArchiveError::Unsupported(
                "use the data entry of a file instead of its link".into(),
            ));
        }
        // positioned_reads checked the archive's Extract capability. Ask
        // the live session about each request, including hits, so a change
        // in provider access still takes effect.
        self.reads.session.check_entry(EntryAccess::Extract, id)?;
        if !self.permits_spooling
            || matches!(kind, Member::Unavailable)
            || self
                .reads
                .session
                .check_entry(EntryAccess::Preview, id)
                .is_err()
        {
            return Err(ArchiveError::Unsupported(
                "this entry cannot be cached".into(),
            ));
        }
        match kind {
            Member::File(size) => Ok(size),
            _ => Err(ArchiveError::Unsupported(
                "a cache entry needs a recorded size".into(),
            )),
        }
    }

    fn victims(
        &self,
        group: &BTreeSet<EntryId>,
        count: usize,
        needed: u64,
        cancel: &CancellationToken,
        deadline: Option<Instant>,
    ) -> Result<Vec<(u64, EntryId)>, ArchiveError> {
        // The entire group fits. Removing unrequested members in LRU order
        // must therefore make room without displacing a requested hit.
        let mut bytes = self.bytes;
        let mut victims = Vec::new();
        for &(age, id) in &self.order {
            check(cancel, deadline)?;
            if bytes <= self.limits.max_bytes - needed
                && self.slots.len() - victims.len() <= self.limits.max_files - count
            {
                break;
            }
            if !group.contains(&id) {
                bytes -= self.slots[&id].member.size();
                victims.push((age, id));
            }
        }
        Ok(victims)
    }
}

fn size_limit() -> ArchiveError {
    ArchiveError::LimitExceeded("decoded cache bytes".into())
}
fn clock_limit() -> ArchiveError {
    ArchiveError::LimitExceeded("decoded cache access count".into())
}
