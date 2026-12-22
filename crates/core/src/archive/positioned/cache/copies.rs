//! The finished private copies of one mounted archive. Every reader takes
//! them from here, so none of them waits for a decoder of another file.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::CacheLimits;
use crate::archive::EntryId;

/// A program that reads a copy comes back within this time.
const IN_USE: Duration = Duration::from_secs(1);

/// A larger copy takes longer to decode again. Keep it longer for a program
/// that pauses, one second more for each of these.
const PER_SECOND: u64 = 4 << 20;

/// A program that pauses for longer waits for another decode.
const LONGEST_PAUSE: Duration = Duration::from_secs(5 * 60);

#[derive(Debug)]
pub(super) struct Copies<M> {
    copies: BTreeMap<EntryId, Copy<M>>,
    limits: CacheLimits,
}

#[derive(Debug)]
struct Copy<M> {
    size: u64,
    used: Instant,
    /// False for a neighbor that a decoder passed and nobody asked for yet.
    wanted: bool,
    /// The last read came to the end of the file.
    done: bool,
    /// A reader keeps the file open without the lock.
    member: Arc<M>,
}

impl<M> Copy<M> {
    fn unused(&self, now: Instant) -> bool {
        let mut keep = IN_USE;
        if self.wanted && !self.done {
            let pause = Duration::from_secs(self.size / PER_SECOND);
            keep = pause.clamp(IN_USE, LONGEST_PAUSE);
        }
        now.saturating_duration_since(self.used) >= keep
    }
}

impl<M> Copies<M> {
    pub fn new(limits: CacheLimits) -> Self {
        Self {
            copies: BTreeMap::new(),
            limits,
        }
    }

    pub fn holds(&self, entry: EntryId) -> bool {
        self.copies.contains_key(&entry)
    }

    pub fn entries(&self) -> impl Iterator<Item = EntryId> {
        self.copies.keys().copied()
    }

    pub fn files(&self) -> usize {
        self.copies.len()
    }

    pub fn bytes(&self) -> u64 {
        self.copies.values().map(|copy| copy.size).sum()
    }

    /// Take a copy for a read that ends at the byte `end` of the file.
    pub fn read(&mut self, entry: EntryId, end: u64, now: Instant) -> Option<Arc<M>> {
        let copy = self.copies.get_mut(&entry)?;
        copy.used = now;
        copy.wanted = true;
        copy.done = end >= copy.size;
        Some(Arc::clone(&copy.member))
    }

    pub fn add(&mut self, entry: EntryId, size: u64, member: Arc<M>, now: Instant) {
        self.copies.entry(entry).or_insert(Copy {
            size,
            used: now,
            wanted: false,
            done: false,
            member,
        });
    }

    pub fn remove(&mut self, entry: EntryId) {
        self.copies.remove(&entry);
    }

    /// Evict copies until `coming` more bytes fit, the least recently used
    /// first. A copy in use stays, even over the limit. The free space
    /// reserve of the disk is the limit then.
    pub fn trim(&mut self, coming: u64, now: Instant) {
        let limit = self.limits.max_bytes;
        // A file over the limit does not push out the others.
        self.copies
            .retain(|_, copy| copy.size <= limit || !copy.unused(now));
        let small = |size: u64| if size <= limit { size } else { 0 };
        let mut bytes: u64 = small(coming);
        bytes += self
            .copies
            .values()
            .map(|copy| small(copy.size))
            .sum::<u64>();
        let mut order: Vec<_> = self
            .copies
            .iter()
            .filter(|(_, copy)| copy.size <= limit && copy.unused(now))
            .map(|(&entry, copy)| (copy.wanted, copy.used, entry))
            .collect();
        order.sort_unstable();
        for (_, _, entry) in order {
            if bytes <= limit && self.copies.len() <= self.limits.max_files {
                break;
            }
            if let Some(copy) = self.copies.remove(&entry) {
                bytes -= copy.size;
            }
        }
        // Each copy is an open file, and a process has only so many.
        while self.copies.len() > self.limits.max_files {
            let oldest = self.copies.iter().min_by_key(|(_, copy)| copy.used);
            let Some((&entry, _)) = oldest else { break };
            self.copies.remove(&entry);
        }
    }

    /// Evict every copy without a program that reads it right now, because
    /// the disk is full. Return whether there was one.
    pub fn empty_for_space(&mut self, now: Instant) -> bool {
        let before = self.copies.len();
        self.copies
            .retain(|_, copy| now.saturating_duration_since(copy.used) < IN_USE);
        self.copies.len() < before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1 << 20;

    struct Store {
        copies: Copies<()>,
        start: Instant,
    }

    impl Store {
        fn new(max_files: usize, max_bytes: u64) -> Self {
            Self {
                copies: Copies::new(CacheLimits {
                    max_files,
                    max_bytes,
                }),
                start: Instant::now(),
            }
        }

        fn at(&self, second: u64) -> Instant {
            self.start + Duration::from_secs(second)
        }

        /// Decode a file for a program that reads its first byte.
        fn open(&mut self, entry: EntryId, size: u64, second: u64) {
            let now = self.at(second);
            self.copies.trim(size, now);
            self.copies.add(entry, size, Arc::new(()), now);
            self.copies.read(entry, 1, now).unwrap();
            self.copies.trim(0, now);
        }

        fn read(&mut self, entry: EntryId, end: u64, second: u64) -> bool {
            let now = self.at(second);
            self.copies.read(entry, end, now).is_some()
        }

        fn left(&mut self, coming: u64, second: u64) -> Vec<EntryId> {
            let now = self.at(second);
            self.copies.trim(coming, now);
            self.copies.entries().collect()
        }
    }

    #[test]
    fn the_oldest_unused_copies_make_room() {
        let mut store = Store::new(10, 10);
        store.open(1, 4, 0);
        store.open(2, 4, 1);
        assert!(store.read(1, 1, 2));
        assert_eq!(store.left(2, 5), [1, 2]);
        assert_eq!(store.left(3, 5), [1]);
        assert_eq!(store.copies.bytes(), 4);
    }

    #[test]
    fn copies_in_use_stay_over_the_limit_and_go_afterward() {
        let mut store = Store::new(10, 10);
        store.open(1, 8, 0);
        store.open(2, 8, 0);
        assert_eq!(store.left(8, 0), [1, 2]);
        assert_eq!(store.left(8, 1), Vec::<EntryId>::new());
    }

    #[test]
    fn a_neighbor_nobody_asked_for_goes_before_a_file_somebody_read() {
        let mut store = Store::new(10, 10);
        store.open(1, 4, 0);
        store.copies.add(2, 4, Arc::new(()), store.at(1));
        assert_eq!(store.left(4, 3), [1]);
    }

    #[test]
    fn a_new_neighbor_outlives_old_copies_when_there_are_too_many_files() {
        let mut store = Store::new(2, 100);
        store.open(1, 1, 0);
        store.open(2, 1, 0);
        let now = store.start + Duration::from_millis(500);
        store.copies.add(3, 1, Arc::new(()), now);
        store.copies.trim(0, now);
        assert_eq!(store.copies.files(), 2);
        assert!(store.copies.holds(3));
    }

    #[test]
    fn a_file_over_the_limit_leaves_the_others_and_waits_for_a_paused_program() {
        let mut store = Store::new(10, 1024 * MIB);
        store.open(1, MIB, 0);
        store.open(2, 4096 * MIB, 0);
        store.open(3, MIB, 100);
        assert_eq!(store.left(0, 299), [1, 2, 3]);
        assert!(store.read(2, 5000, 299));
        assert_eq!(store.left(4096 * MIB, 598), [1, 2, 3]);
        assert_eq!(store.left(0, 599), [1, 3]);
    }

    #[test]
    fn a_delivered_copy_goes_as_soon_as_its_room_is_needed() {
        let mut store = Store::new(10, 1024 * MIB);
        store.open(1, 400 * MIB, 0);
        store.open(2, 400 * MIB, 0);
        assert!(store.read(1, 400 * MIB, 1));
        assert_eq!(store.left(400 * MIB, 3), [2]);
        assert_eq!(store.left(900 * MIB, 99), [2]);
        assert_eq!(store.left(900 * MIB, 100), Vec::<EntryId>::new());
    }

    #[test]
    fn a_full_disk_leaves_only_what_a_program_reads_now() {
        let mut store = Store::new(10, 1024 * MIB);
        store.open(1, 2048 * MIB, 0);
        store.open(2, MIB, 5);
        assert!(store.copies.empty_for_space(store.at(5)));
        assert_eq!(store.left(0, 5), [2]);
        assert!(!store.copies.empty_for_space(store.at(5)));
    }
}
