//! Positioned reads for file systems. The caller chooses a new budget for
//! opening the session, opening each member and reading each byte range.

use std::sync::Arc;
use std::time::Instant;

use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchiveSession, ArchiveSnapshot,
    CancellationToken, EntryAccess, EntryId, EntryPreviewRange, FilenamePolicy, Origin,
    PreviewRangeIntegrity, check_origin,
};

/// An opened source with its provider's metadata checked once. Handles
/// remain usable when the caller drops the listing. Every subsequent
/// operation still checks the backing source. No mount or file is created.
#[derive(Debug)]
pub struct PositionedReads {
    session: Arc<dyn ArchiveSession>,
    policy: FilenamePolicy,
    origin: Option<Origin>,
    entry_count: u64,
}

/// An independently addressable member. A successful partial read is
/// not a verification of the full file's checksum.
#[derive(Debug)]
pub struct PositionedMember(EntryPreviewRange);

fn check(cancel: &CancellationToken, deadline: Option<Instant>) -> Result<(), ArchiveError> {
    cancel.check()?;
    if deadline.is_some_and(|end| Instant::now() >= end) {
        return Err(ArchiveError::LimitExceeded("positioned read time".into()));
    }
    Ok(())
}

impl ArchiveSnapshot {
    /// Start a group of reads on a worker. For a ZIP this rechecks the
    /// directory and all local metadata against the listing once.
    pub fn positioned_reads(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<PositionedReads, ArchiveError> {
        let deadline = limits.deadline(Instant::now());
        check(cancel, deadline)?;
        self.require(ArchiveCapability::Extract)?;
        if self.is_lent() || self.inside_encrypted_layer() || self.names_encrypted() {
            return Err(ArchiveError::Unsupported(
                "this source cannot serve direct member reads".into(),
            ));
        }
        let entry_count = self.entries.len() as u64;
        if entry_count > limits.max_entries {
            return Err(ArchiveError::LimitExceeded(
                "positioned read entry count".into(),
            ));
        }
        self.check_backing()?;
        self.session.start_positioned(limits, cancel)?;
        self.check_backing()?;
        let reads = PositionedReads {
            session: Arc::clone(&self.session),
            policy: self.policy.clone(),
            origin: self.origin.clone(),
            entry_count,
        };
        check(cancel, deadline)?;
        Ok(reads)
    }
}

impl PositionedReads {
    /// Open a file by its source entry ordinal. A directory or a member
    /// without a direct representation returns `None`. No decode starts.
    pub fn open(
        &self,
        entry: EntryId,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<PositionedMember>, ArchiveError> {
        let deadline = limits.deadline(Instant::now());
        check(cancel, deadline)?;
        if limits.max_entries == 0 {
            return Err(ArchiveError::LimitExceeded(
                "positioned read entry count".into(),
            ));
        }
        if entry >= self.entry_count {
            return Err(ArchiveError::EntryNotFound(entry));
        }
        check_origin(self.origin.as_ref())?;
        self.session.check_entry(EntryAccess::Extract, entry)?;
        let range =
            Arc::clone(&self.session).open_positioned(entry, &self.policy, limits, cancel)?;
        check_origin(self.origin.as_ref())?;
        check(cancel, deadline)?;
        Ok(range.map(|r| PositionedMember(r.with_origin(self.origin.clone()))))
    }
}

impl PositionedMember {
    pub fn entry_id(&self) -> EntryId {
        self.0.entry_id()
    }

    pub fn size(&self) -> u64 {
        self.0.size()
    }

    pub fn integrity(&self) -> PreviewRangeIntegrity {
        self.0.integrity()
    }

    /// Read at most 128 KiB from an entry-relative byte offset. A short
    /// result can be followed by another request. At or beyond EOF return
    /// an empty vector, still checking cancellation and source identity.
    /// No bytes are returned when a later check fails.
    pub fn read_at(
        &self,
        offset: u64,
        requested: usize,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, ArchiveError> {
        let deadline = limits.deadline(Instant::now());
        check(cancel, deadline)?;
        if limits.max_entries == 0 {
            return Err(ArchiveError::LimitExceeded(
                "positioned read entry count".into(),
            ));
        }
        let length = self
            .size()
            .saturating_sub(offset)
            .min(requested.min(super::preview_range::RANGE_READ_BYTES) as u64)
            as usize;
        let bytes = self.0.read_bytes(offset, length, limits, cancel)?;
        check(cancel, deadline)?;
        Ok(bytes)
    }
}
