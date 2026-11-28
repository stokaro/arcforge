//! Bounded read-only checks over an opened archive's verified entry streams.

use std::collections::BTreeSet;
use std::io;
use std::time::Instant;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{
    ArchiveCapability, ArchiveError, ArchiveSnapshot, CancellationToken, EntryId, EntryKind,
    StreamLimits, StreamProgress,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntegrityMode {
    Test,
    Sha256,
}

#[derive(Debug, Serialize)]
pub struct CheckedEntry {
    pub entry_id: EntryId,
    pub bytes_verified: u64,
    pub crc32_verified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct IntegrityReport {
    pub whole_archive: bool,
    pub entries: Vec<CheckedEntry>,
    pub bytes_verified: u64,
    pub bytes_read: u64,
}

#[derive(Debug)]
pub struct IntegrityFailure {
    pub entry_id: Option<EntryId>,
    pub entries_completed: usize,
    pub error: ArchiveError,
}

impl From<ArchiveError> for IntegrityFailure {
    fn from(error: ArchiveError) -> Self {
        Self {
            entry_id: None,
            entries_completed: 0,
            error,
        }
    }
}

/// Check exact record IDs in directory order. An empty selection checks the
/// whole archive in Test mode. Digests are released only after the session's
/// final source verification succeeds.
pub fn inspect_archive(
    snapshot: &ArchiveSnapshot,
    selected: &BTreeSet<EntryId>,
    mode: IntegrityMode,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(StreamProgress),
) -> Result<IntegrityReport, IntegrityFailure> {
    let started = Instant::now();
    cancel.check()?;
    let capability = match mode {
        IntegrityMode::Test => ArchiveCapability::Test,
        IntegrityMode::Sha256 => ArchiveCapability::Hash,
    };
    snapshot.require(capability)?;
    let whole_archive = selected.is_empty();
    if whole_archive && mode == IntegrityMode::Sha256 {
        return Err(
            ArchiveError::Unsupported("select at least one file entry to hash".into()).into(),
        );
    }
    let count = if whole_archive {
        snapshot.entries.len()
    } else {
        selected.len()
    };
    if count as u64 > limits.max_entries {
        return Err(ArchiveError::LimitExceeded("checked entry count".into()).into());
    }
    for &entry_id in selected {
        cancel.check()?;
        let failure = |error| IntegrityFailure {
            entry_id: Some(entry_id),
            entries_completed: 0,
            error,
        };
        let entry = snapshot
            .entry(entry_id)
            .ok_or_else(|| failure(ArchiveError::EntryNotFound(entry_id)))?;
        if mode == IntegrityMode::Sha256 && entry.kind != EntryKind::File {
            return Err(failure(ArchiveError::Unsupported(
                "hash requires a regular file entry".into(),
            )));
        }
    }
    let ids: Box<dyn Iterator<Item = EntryId>> = if whole_archive {
        Box::new(snapshot.entries.iter().map(|entry| entry.id))
    } else {
        Box::new(selected.iter().copied())
    };
    let mut stream_limits = limits.clone();
    stream_limits.operation_timeout = limits.operation_timeout.saturating_sub(started.elapsed());
    let mut stream = snapshot
        .session
        .begin_stream(&snapshot.policy, &stream_limits, cancel)?;
    let mut entries = Vec::with_capacity(count);
    for entry_id in ids {
        let failure = |error| IntegrityFailure {
            entry_id: Some(entry_id),
            entries_completed: entries.len(),
            error,
        };
        let (result, sha256) = match mode {
            IntegrityMode::Test => (
                stream
                    .copy_entry(entry_id, &mut io::sink(), progress)
                    .map_err(failure)?,
                None,
            ),
            IntegrityMode::Sha256 => {
                let mut hash = Sha256::new();
                let result = stream
                    .copy_entry(entry_id, &mut hash, progress)
                    .map_err(failure)?;
                (result, Some(format!("{:x}", hash.finalize())))
            }
        };
        if mode == IntegrityMode::Test && !result.crc32_verified {
            return Err(failure(ArchiveError::Unsupported(
                "entry has no CRC32 verification result".into(),
            )));
        }
        entries.push(CheckedEntry {
            entry_id,
            bytes_verified: result.bytes_written,
            crc32_verified: result.crc32_verified,
            sha256,
        });
    }
    let totals = stream.finish().map_err(|error| IntegrityFailure {
        entry_id: None,
        entries_completed: entries.len(),
        error,
    })?;
    Ok(IntegrityReport {
        whole_archive,
        entries,
        bytes_verified: totals.bytes_written,
        bytes_read: totals.bytes_read,
    })
}
