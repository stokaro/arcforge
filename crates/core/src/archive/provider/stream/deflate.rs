//! An optional, bounded head start for small unencrypted files.
//!
//! The worker has no file handles. Its answer is only a hint: the entry
//! stream rereads the source in order, compares every compressed byte and
//! falls back to the usual decoder on any discrepancy or missed deadline.

use std::collections::VecDeque;
use std::io::{Cursor, Read};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;

use super::super::{crypt::Encryption, entry_data::EntryData, io::PREFETCH_MAX};
use super::{BudgetReader, CancellationToken, EntryId, EntryKind, ProviderRecord, entry_kind};

use crate::archive::registry::STREAM_LOOKAHEAD as DEPTH;

// At most DEPTH + 1 pairs of input/output buffers, one active decoder
// and a bounded input queue. Leave room for its workspace and stack.
const ALLOWANCE: u64 = 8 * 1024 * 1024;
// Below a page, a second read and waking a worker usually cost more
// than inflating the entry inline. Keep small files on the direct path.
const MIN_OUTPUT: u64 = 4 * 1024;
const MAX_OUTPUT: u64 = 128 * 1024;

#[derive(Debug)]
struct Job {
    input: Vec<u8>,
    size: usize,
    crc: u32,
    result: SyncSender<Sample>,
}

impl Job {
    fn decode(&self) -> Option<Vec<u8>> {
        let mut bytes = Cursor::new(self.input.as_slice());
        let mut file = EntryData::from_payload(
            &mut bytes,
            8,
            self.input.len() as u64,
            self.size as u64,
            self.crc,
        )
        .ok()?;
        let mut plain = vec![0; self.size];
        file.read_exact(&mut plain).ok()?;
        // A nonempty read at EOF checks both the exact length and CRC.
        (file.read(&mut [0]).ok()? == 0).then_some(plain)
    }

    fn run(self) {
        if let Some(plain) = self.decode() {
            let _ = self.result.try_send(Sample {
                input: self.input,
                plain,
            });
        }
    }
}

#[derive(Debug)]
struct Sample {
    input: Vec<u8>,
    plain: Vec<u8>,
}

#[derive(Debug)]
struct Slot {
    id: EntryId,
    answer: Receiver<Sample>,
    active: Arc<()>,
}

#[derive(Debug)]
struct Scheduled {
    job: Job,
    active: Weak<()>,
    _ticket: Arc<()>,
}

impl Scheduled {
    fn wanted(&self) -> bool {
        self.active.strong_count() > 0
    }
}

#[derive(Debug)]
pub(super) struct Ahead {
    stop: CancellationToken,
    sender: Option<SyncSender<Scheduled>>,
    pending: Arc<()>,
    worker: Option<JoinHandle<()>>,
    slots: VecDeque<Slot>,
}

impl Ahead {
    pub(super) fn eligible(record: &ProviderRecord) -> bool {
        let raw = &record.raw;
        let descriptor = if raw.flags() & 8 != 0 { 24 } else { 0 };
        raw.method() == 8
            && record.encryption == Encryption::None
            && entry_kind(record) == EntryKind::File
            && (MIN_OUTPUT..=MAX_OUTPUT).contains(&raw.size)
            && record
                .local
                .data_end
                .saturating_sub(raw.local_offset)
                .saturating_add(descriptor)
                <= PREFETCH_MAX
            && raw.compressed_size <= PREFETCH_MAX
    }

    pub(super) fn start(cancel: &CancellationToken) -> Option<Self> {
        crate::archive::DecoderMemory::Available
            .check(ALLOWANCE)
            .ok()?;
        #[cfg(test)]
        let required = super::super::DEFLATE_HITS.get().is_some();
        #[cfg(not(test))]
        let required = false;
        if !required && std::thread::available_parallelism().ok()?.get() < 2 {
            return None;
        }
        let (sender, jobs) = mpsc::sync_channel::<Scheduled>(DEPTH);
        let stop = cancel.child();
        let stopping = stop.clone();
        let worker = std::thread::Builder::new()
            .name("arcforge-inflate".into())
            .spawn(move || {
                while let Ok(task) = jobs.recv() {
                    if stopping.is_cancelled() {
                        break;
                    }
                    if task.wanted() {
                        task.job.run();
                    }
                }
            })
            .ok()?;
        Some(Self {
            stop,
            sender: Some(sender),
            worker: Some(worker),
            pending: Arc::new(()),
            slots: VecDeque::new(),
        })
    }

    pub(super) fn submit(
        &mut self,
        id: EntryId,
        record: &ProviderRecord,
        reader: &mut BudgetReader,
    ) {
        debug_assert!(Self::eligible(record));
        let raw = &record.raw;
        self.queue(id, raw.size as usize, raw.crc32(), || {
            let mut input = vec![0; raw.compressed_size as usize];
            reader.read_at(record.local.data_start, &mut input).ok()?;
            Some(input)
        });
    }

    fn queue(
        &mut self,
        id: EntryId,
        size: usize,
        crc: u32,
        read: impl FnOnce() -> Option<Vec<u8>>,
    ) {
        // Only this producer creates tickets. Each queued or running job
        // holds one, even if its consumer has already moved on. A full
        // queue must cost neither a disk read nor a payload allocation.
        if Arc::strong_count(&self.pending) > DEPTH || self.stop.is_cancelled() {
            return;
        }
        let Some(sender) = &self.sender else { return };
        let Some(input) = read() else { return };
        let (tx, answer) = mpsc::sync_channel(1);
        let slot = Slot {
            id,
            answer,
            active: Arc::new(()),
        };
        let scheduled = Scheduled {
            job: Job {
                input,
                size,
                crc,
                result: tx,
            },
            active: Arc::downgrade(&slot.active),
            _ticket: Arc::clone(&self.pending),
        };
        if sender.try_send(scheduled).is_ok() {
            if self.slots.len() > DEPTH {
                self.slots.pop_front();
            }
            self.slots.push_back(slot);
        }
    }

    pub(super) fn ready(&mut self, id: EntryId, current: Option<&[u8]>) -> Option<Vec<u8>> {
        let i = self.slots.iter().position(|slot| slot.id == id)?;
        let slot = self.slots.remove(i)?;
        #[cfg(test)]
        let sample = if super::super::DEFLATE_HITS.get().is_some() {
            slot.answer
                .recv_timeout(std::time::Duration::from_secs(5))
                .ok()?
        } else {
            slot.answer.try_recv().ok()?
        };
        #[cfg(not(test))]
        let sample = slot.answer.try_recv().ok()?;
        if sample.input != current? {
            return None;
        }
        #[cfg(test)]
        super::super::DEFLATE_HITS.update(|hits| hits.map(|n| n + 1));
        Some(sample.plain)
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.stop.cancel();
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write;

    #[test]
    fn streaming_deflate_hint_does_not_read_when_the_worker_is_full() {
        let (sender, jobs) = mpsc::sync_channel(DEPTH);
        let mut ahead = Ahead {
            stop: CancellationToken::new(),
            sender: Some(sender),
            worker: None,
            pending: Arc::new(()),
            slots: VecDeque::new(),
        };
        // Leave the worker blocked. The main thread times out on the first
        // result, which expires its queued job without freeing capacity yet.
        for id in 0..DEPTH {
            ahead.queue(id as EntryId, 20, 0, || Some(vec![1]));
        }
        assert!(ahead.ready(0, Some(&[1])).is_none());
        ahead.queue(22, 20, 0, || panic!("read while the queue was full"));
        let first = jobs.try_recv().unwrap();
        assert!(!first.wanted());
        drop(first);
        ahead.queue(23, 20, 0, || Some(vec![2]));
        assert_eq!(ahead.slots.back().unwrap().id, 23);
        let next = jobs.try_recv().unwrap();
        assert!(next.wanted());
        drop(ahead);
        assert!(!next.wanted());
    }

    #[test]
    fn streaming_deflate_hint_only_consumes_its_matching_fresh_payload() {
        let mut ahead = Ahead {
            stop: CancellationToken::new(),
            sender: None,
            worker: None,
            pending: Arc::new(()),
            slots: VecDeque::new(),
        };
        let queue = |ahead: &mut Ahead| {
            let (send, receive) = mpsc::sync_channel(1);
            ahead.slots.push_back(Slot {
                id: 7,
                answer: receive,
                active: Arc::new(()),
            });
            send.send(Sample {
                input: vec![5, 6, 7],
                plain: vec![8, 9],
            })
            .unwrap();
        };
        let current = [5, 6, 7];
        queue(&mut ahead);
        assert!(ahead.ready(6, Some(&current)).is_none());
        assert_eq!(ahead.ready(7, Some(&current)), Some(vec![8, 9]));
        assert!(ahead.ready(7, Some(&current)).is_none());
        for miss in [None, Some(&current[..2]), Some([5, 7, 7].as_slice())] {
            queue(&mut ahead);
            assert!(ahead.ready(7, miss).is_none());
            assert!(ahead.ready(7, Some(&current)).is_none());
        }
        let (send, receive) = mpsc::sync_channel(1);
        ahead.slots.push_back(Slot {
            id: 7,
            answer: receive,
            active: Arc::new(()),
        });
        assert!(ahead.ready(7, Some(&current)).is_none());
        assert!(
            send.try_send(Sample {
                input: vec![5, 6, 7],
                plain: vec![8]
            })
            .is_err()
        );
    }

    #[test]
    fn streaming_deflate_hint_requires_exact_length_and_checksum() {
        let data = b"first second third".repeat(2200);
        let mut zip = DeflateEncoder::new(Vec::new(), Compression::default());
        zip.write_all(&data).unwrap();
        let mut job = Job {
            input: zip.finish().unwrap(),
            size: data.len(),
            crc: crc32fast::hash(&data),
            result: mpsc::sync_channel(1).0,
        };
        assert_eq!(job.decode().unwrap(), data);
        job.size += 1;
        assert!(job.decode().is_none());
        job.size -= 2;
        assert!(job.decode().is_none());
        job.size = data.len();
        job.crc ^= 1;
        assert!(job.decode().is_none());
        job.crc ^= 1;
        job.input[0] = 0x07;
        assert!(job.decode().is_none());
    }
}
