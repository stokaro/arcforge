//! Byte ranges without a whole-member copy.

use arcforge_core::archive as core;

use crate::{EntryId, Job, Result};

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
