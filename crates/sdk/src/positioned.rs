//! Direct byte ranges and explicitly prepared private copies.

use arcforge_core::archive as core;

use crate::{EntryId, Error, ErrorCode, Job, Phase, Progress, Result};

/// A checked listing for direct reads. The original Archive can be
/// dropped. The source must stay available and unchanged.
#[derive(Debug)]
pub struct PositionedReads(pub(crate) core::PositionedReads);

/// An independently readable member, valid after dropping the session.
/// A byte range does not verify the checksum of the entire payload.
#[derive(Debug)]
pub struct PositionedMember(core::PositionedMember);

impl PositionedReads {
    /// Pass the original data entry ordinal. A directory or a readable
    /// member that needs decoding returns `None`. An unsupported method,
    /// unavailable password or change to the source returns an error.
    pub fn open(&self, entry: EntryId, job: &Job) -> Result<Option<PositionedMember>> {
        Ok(self
            .0
            .open(entry.get(), &job.limits().opening(), job.token())?
            .map(PositionedMember))
    }
}

impl PositionedMember {
    pub fn entry_id(&self) -> EntryId {
        EntryId::new(self.0.entry_id())
    }

    /// The uncompressed size in bytes.
    pub fn size(&self) -> u64 {
        self.0.size()
    }

    /// Read up to 128 KiB from an entry-relative byte offset, with no
    /// shared cursor. A short read can be followed by another request.
    /// The job's read limit and timeout apply to this call. At or beyond
    /// EOF a successful read is empty. Source changes still fail the read.
    pub fn read_at(&self, offset: u64, requested: usize, job: &Job) -> Result<Vec<u8>> {
        Ok(self
            .0
            .read_at(offset, requested, &job.limits().opening(), job.token())?)
    }
}

/// A bounded set of complete private copies. Kept separately from the
/// file manager's item handles. Drop it to remove the copies.
#[derive(Debug)]
pub struct DecodedCache(pub(crate) core::DecodedCache);

impl DecodedCache {
    /// Maximum number of entries in one request or in the cache, capped
    /// at the number of entries in the source listing.
    pub fn capacity(&self) -> usize {
        self.0.limits().max_files
    }

    /// The number of completed copies.
    pub fn files(&self) -> usize {
        self.0.files()
    }

    /// Payload bytes in live copies, excluding filesystem overhead.
    pub fn bytes(&self) -> u64 {
        self.0.bytes()
    }

    /// Remove all the copies. The checked source remains available.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Prepare a group of distinct data entry IDs using a single stream.
    /// Returns the number newly decoded. Zero means all were already
    /// available. The job reports the bytes written for new copies only.
    pub fn prepare(&mut self, entries: &[EntryId], job: &Job) -> Result<u64> {
        if job.is_canceled() {
            return Err(Error::new(
                ErrorCode::Canceled,
                "archive operation canceled",
            ));
        }
        let limits = job.limits().streaming();
        if entries.len() > self.capacity() || entries.len() as u64 > limits.max_entries {
            return Err(Error::new(
                ErrorCode::LimitExceeded,
                "decoded cache entry count",
            ));
        }
        let ids: Vec<_> = entries.iter().map(|id| id.get()).collect();
        let reporter = job.reporter();
        let totals = self.0.prepare(&ids, &limits, job.token(), &mut |sample| {
            reporter.report(Progress::new(
                Phase::Extracting,
                (0, ids.len() as u64),
                (sample.total_bytes_written, 0),
            ));
        })?;
        let count = ids.len() as u64;
        reporter.report(Progress::new(
            Phase::Extracting,
            (count, count),
            (totals.bytes_written, totals.bytes_written),
        ));
        Ok(totals.entries)
    }

    /// Return None on a miss, or a possibly short read capped at 128 KiB.
    /// A hit at end of file returns Some with an empty buffer. This call
    /// never decodes an entry. Use prepare to fill a miss on a worker.
    pub fn read_at(
        &mut self,
        entry: EntryId,
        offset: u64,
        requested: usize,
        job: &Job,
    ) -> Result<Option<Vec<u8>>> {
        Ok(self.0.read_at(
            entry.get(),
            offset,
            requested,
            &job.limits().opening(),
            job.token(),
        )?)
    }
}
