//! Positioned reads for file systems. The caller chooses a new budget for
//! opening the session, opening each member and reading each byte range.

mod cache;
mod protected;
mod streams;
pub use cache::{CacheLimits, DecodedCache, FolderReadProgress, FolderReaders};
pub use protected::ProtectedFolderReads;
pub use streams::{FolderStream, FolderStreams, StreamOutput, StreamWindow};

use std::sync::Arc;
use std::time::Instant;

use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchiveSession, ArchiveSnapshot,
    CancellationToken, EntryAccess, EntryId, EntryPreviewRange, FilenamePolicy, Origin,
    PreviewRangeIntegrity,
};

/// An opened source with its provider's metadata checked once. Handles
/// remain usable when the caller drops the listing. Every subsequent
/// operation still checks the backing source. No mount or file is created.
#[derive(Clone, Debug)]
pub struct PositionedReads {
    session: Arc<dyn ArchiveSession>,
    policy: FilenamePolicy,
    origin: Origin,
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

fn read_deadline(
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<Option<Instant>, ArchiveError> {
    let deadline = limits.deadline(Instant::now());
    check(cancel, deadline)?;
    if limits.max_entries == 0 {
        return Err(ArchiveError::LimitExceeded(
            "positioned read entry count".into(),
        ));
    }
    Ok(deadline)
}

impl ArchiveSnapshot {
    /// Whether this provider implements direct member reads. Cheap to query while
    /// building a menu. Starting the reads still validates the particular source.
    pub fn supports_positioned_reads(&self) -> bool {
        self.session.supports_positioned_reads()
    }

    /// Start a group of reads on a worker. For a ZIP this rechecks the
    /// directory and all local metadata against the listing once.
    pub fn positioned_reads(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<PositionedReads, ArchiveError> {
        cancel.check()?;
        if self.is_lent() || self.inside_encrypted_layer() || self.names_encrypted() {
            return Err(ArchiveError::Unsupported(
                "this source cannot serve direct member reads".into(),
            ));
        }
        self.checked_positioned_reads(limits, cancel)
    }

    fn checked_positioned_reads(
        &self,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<PositionedReads, ArchiveError> {
        let deadline = limits.deadline(Instant::now());
        check(cancel, deadline)?;
        self.require(ArchiveCapability::Extract)?;
        let entry_count = self.entries.len() as u64;
        if entry_count > limits.max_entries {
            return Err(ArchiveError::LimitExceeded(
                "positioned read entry count".into(),
            ));
        }
        // Whole local files normally leave source checks to the provider.
        // Keep the full source stamp for this longer-lived group of reads,
        // including a request that ends without a direct representation.
        let mut origin = self.origin.clone();
        if let Some(origin) = &mut origin {
            origin.checked = true;
            origin.source.check_unchanged()?;
        }
        self.session.start_positioned(limits, cancel)?;
        let origin = match origin {
            Some(origin) => origin,
            // A just-published file has no input origin. Only accept the
            // file whose identity the provider kept through publication.
            None => {
                let file = self
                    .published_host_file(self.path())
                    .ok_or(ArchiveError::SourceChanged)?;
                Origin {
                    source: Arc::new(file),
                    checked: true,
                    nested_copy_capabilities: None,
                    _held: None,
                    opened_read: None,
                    uncharged_read: 0,
                    outer: None,
                }
            }
        };
        origin.source.check_unchanged()?;
        let reads = PositionedReads {
            session: Arc::clone(&self.session),
            policy: self.policy.clone(),
            origin,
            entry_count,
        };
        check(cancel, deadline)?;
        Ok(reads)
    }
}

impl PositionedReads {
    /// Check that the open file and its original path still name the same
    /// unchanged source, even when there have been no recent reads. This
    /// does not replace the per-read checks or reparse the listing.
    pub fn check_source(&self) -> Result<(), ArchiveError> {
        self.origin.source.check_unchanged()
    }

    pub(super) fn policy_for<S: ArchiveSession + ?Sized>(
        &self,
        session: &S,
    ) -> Result<&FilenamePolicy, ArchiveError> {
        // A prechecked stream must use the exact provider session whose
        // directory was verified. Neither an equal name nor equal bytes
        // identify that session.
        if !std::ptr::addr_eq(self.session.as_ref(), session) {
            return Err(ArchiveError::SourceChanged);
        }
        Ok(&self.policy)
    }

    /// Open a file by its source entry ordinal. A directory or a readable
    /// member requiring decoding returns `None`. Unsupported methods,
    /// unavailable passwords and changes to the source remain errors.
    pub fn open(
        &self,
        entry: EntryId,
        limits: &ArchiveLimits,
        cancel: &CancellationToken,
    ) -> Result<Option<PositionedMember>, ArchiveError> {
        let deadline = read_deadline(limits, cancel)?;
        if entry >= self.entry_count {
            return Err(ArchiveError::EntryNotFound(entry));
        }
        self.origin.source.check_unchanged()?;
        self.session.check_entry(EntryAccess::Extract, entry)?;
        let range =
            Arc::clone(&self.session).open_positioned(entry, &self.policy, limits, cancel)?;
        self.origin.source.check_unchanged()?;
        check(cancel, deadline)?;
        Ok(range.map(|r| PositionedMember(r.with_origin(Some(self.origin.clone())))))
    }
}

impl PositionedMember {
    #[cfg(test)]
    pub(super) fn verified_copy_path(&self) -> Option<&std::path::Path> {
        self.0.verified_spool().map(|copy| copy.path())
    }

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
        let deadline = read_deadline(limits, cancel)?;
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
