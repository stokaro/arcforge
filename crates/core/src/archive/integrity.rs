//! Bounded read-only checks over an opened archive's verified entry streams.

use std::collections::BTreeSet;
use std::io;
use std::time::Instant;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchiveSnapshot, ArchiveStream,
    CancellationToken, EntryAccess, EntryId, EntryKind, StreamLimits, StreamProgress,
    preview_entry,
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

/// What a test found for one entry.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum EntryVerdict {
    /// Read completely; its size and CRC32 match.
    Verified { bytes: u64 },
    /// Its data does not decode to its size and CRC32.
    Damaged { reason: String },
    /// Encrypted, and no password was given.
    Encrypted,
    /// ArcForge cannot read this kind of entry or its compression.
    Unsupported { reason: String },
    /// Larger than the test's limit for one entry.
    Skipped { reason: String },
    /// The file could not be read at this entry.
    Unreadable { reason: String },
    /// Not reached: a limit stopped the test first.
    NotTested,
}

impl EntryVerdict {
    pub fn verified(&self) -> bool {
        matches!(self, Self::Verified { .. })
    }

    /// Known to be bad, as opposed to not checked.
    pub fn damaged(&self) -> bool {
        matches!(self, Self::Damaged { .. } | Self::Unreadable { .. })
    }

    /// A short reason for a result other than Verified.
    pub fn reason(&self) -> Option<String> {
        match self {
            Self::Verified { .. } => None,
            Self::Damaged { reason } | Self::Unsupported { reason } | Self::Skipped { reason } => {
                Some(reason.clone())
            }
            Self::Unreadable { reason } => Some(reason.clone()),
            Self::Encrypted => Some("encrypted; ArcForge cannot read encrypted entries yet".into()),
            Self::NotTested => Some("not tested: the test stopped first".into()),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct TestedEntry {
    pub entry_id: EntryId,
    pub name: String,
    #[serde(flatten)]
    pub verdict: EntryVerdict,
    /// SHA-256 of the uncompressed bytes, when the test also hashed them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TestOutcome {
    /// Every tested entry was read and matched its CRC32.
    Verified,
    /// At least one entry is damaged or unreadable.
    Damaged,
    /// Nothing is damaged, but some entries could not be checked, or the
    /// listing was recovered and no directory confirms the archive.
    Unverified,
    /// A limit stopped the test before every entry was read.
    Incomplete,
}

#[derive(Clone, Debug, Serialize)]
pub struct TestReport {
    pub outcome: TestOutcome,
    pub whole_archive: bool,
    /// The listing came from Scan for Entries: each entry is checked against
    /// its own header, and no directory confirms the archive.
    pub recovered: bool,
    pub verified: usize,
    pub damaged: usize,
    pub unverified: usize,
    pub not_tested: usize,
    pub bytes_verified: u64,
    pub bytes_read: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    pub entries: Vec<TestedEntry>,
}

impl TestReport {
    /// The entries that did not pass, in directory order.
    pub fn problems(&self) -> impl Iterator<Item = &TestedEntry> {
        self.entries
            .iter()
            .filter(|entry| !entry.verdict.verified())
    }
}

/// How far a test is: entries finished out of all, and bytes decoded.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TestProgress {
    pub entries_done: usize,
    pub entries_total: usize,
    pub bytes_done: u64,
}

/// The stream limits for a test over `archive_bytes` of archive: nothing is
/// written, so output is bounded only per entry, by the declared sizes the
/// providers enforce; reads may cover the archive a few times, and the time
/// limit is an hour. A test can always be cancelled.
pub fn test_limits(archive_bytes: u64) -> StreamLimits {
    let defaults = StreamLimits::default();
    StreamLimits {
        max_entry_bytes: u64::MAX,
        max_total_bytes: u64::MAX,
        max_read_bytes: archive_bytes
            .saturating_mul(4)
            .saturating_add(defaults.max_read_bytes),
        operation_timeout: std::time::Duration::from_secs(60 * 60),
        ..defaults
    }
}

/// Read every selected entry (all entries when `selected` is empty) and
/// report each one, going on past damaged entries. In Sha256 mode only
/// files are read, and each verified file carries its digest.
///
/// A damaged entry ends the provider's stream, so the test starts a new
/// one for the rest, with what is left of the limits. A cancellation or a
/// change to the file ends the test with an error; any other limit ends it
/// with the entries not reached marked as not tested. Before reporting,
/// the source is checked once more against the snapshot.
pub fn test_archive(
    snapshot: &ArchiveSnapshot,
    selected: &BTreeSet<EntryId>,
    mode: IntegrityMode,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(TestProgress),
) -> Result<TestReport, ArchiveError> {
    let started = Instant::now();
    cancel.check()?;
    snapshot.require(match mode {
        IntegrityMode::Test => ArchiveCapability::Test,
        IntegrityMode::Sha256 => ArchiveCapability::Hash,
    })?;
    let whole_archive = selected.is_empty();
    let ids: Vec<EntryId> = if whole_archive {
        snapshot
            .entries
            .iter()
            .filter(|entry| mode == IntegrityMode::Test || entry.kind == EntryKind::File)
            .map(|entry| entry.id)
            .collect()
    } else {
        for &id in selected {
            snapshot.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
        }
        selected.iter().copied().collect()
    };
    if ids.len() as u64 > limits.max_entries {
        return Err(ArchiveError::LimitExceeded("tested entry count".into()));
    }
    let mut run = TestRun {
        snapshot,
        limits,
        cancel,
        started,
        stream: None,
        read: 0,
        written: 0,
    };
    let total = ids.len();
    let mut entries = Vec::with_capacity(total);
    let mut stopped = None;
    for id in ids {
        cancel.check()?;
        let entry = snapshot.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
        let (verdict, sha256) = if stopped.is_some() {
            (EntryVerdict::NotTested, None)
        } else {
            let before = run.decoded();
            let done = entries.len();
            let mut report = |step: StreamProgress| {
                progress(TestProgress {
                    entries_done: done,
                    entries_total: total,
                    bytes_done: before.saturating_add(step.entry_bytes_written),
                });
            };
            match run.entry(id, mode, &mut report) {
                Ok(result) => result,
                Err(Stop::Limit(limit)) => {
                    stopped = Some(limit);
                    (EntryVerdict::NotTested, None)
                }
                Err(Stop::Fatal(error)) => return Err(error),
            }
        };
        entries.push(TestedEntry {
            entry_id: id,
            name: entry.name.display.clone(),
            verdict,
            sha256,
        });
        progress(TestProgress {
            entries_done: entries.len(),
            entries_total: total,
            bytes_done: run.decoded(),
        });
    }
    let (bytes_read, bytes_verified) = run.finish()?;
    let count = |test: fn(&EntryVerdict) -> bool| {
        entries.iter().filter(|entry| test(&entry.verdict)).count()
    };
    let verified = count(EntryVerdict::verified);
    let damaged = count(EntryVerdict::damaged);
    let not_tested = count(|verdict| *verdict == EntryVerdict::NotTested);
    let unverified = entries.len() - verified - damaged - not_tested;
    let recovered = snapshot.capabilities().format.id == super::recovery::RECOVERED_FORMAT;
    let outcome = if damaged > 0 {
        TestOutcome::Damaged
    } else if stopped.is_some() {
        TestOutcome::Incomplete
    } else if unverified > 0 || recovered {
        // No directory confirms a recovered listing, so its archive is
        // never verified, however its entries read.
        TestOutcome::Unverified
    } else {
        TestOutcome::Verified
    };
    Ok(TestReport {
        outcome,
        whole_archive,
        recovered,
        verified,
        damaged,
        unverified,
        not_tested,
        bytes_verified,
        bytes_read,
        stopped,
        entries,
    })
}

/// Why a test cannot go on with an entry.
enum Stop {
    /// A limit for the whole test: the rest is not tested.
    Limit(String),
    /// Cancelled, or the file changed: the test fails.
    Fatal(ArchiveError),
}

/// A test in progress: the provider's current stream and what the earlier
/// streams used of the limits.
struct TestRun<'a> {
    snapshot: &'a ArchiveSnapshot,
    limits: &'a StreamLimits,
    cancel: &'a CancellationToken,
    started: Instant,
    stream: Option<ArchiveStream<'a>>,
    read: u64,
    written: u64,
}

impl<'a> TestRun<'a> {
    /// What is left of the limits for a new stream.
    fn remaining(&self) -> StreamLimits {
        StreamLimits {
            max_read_bytes: self.limits.max_read_bytes.saturating_sub(self.read),
            max_total_bytes: self.limits.max_total_bytes.saturating_sub(self.written),
            operation_timeout: self
                .limits
                .operation_timeout
                .saturating_sub(self.started.elapsed()),
            ..self.limits.clone()
        }
    }

    fn stream(&mut self) -> Result<&mut ArchiveStream<'a>, ArchiveError> {
        if self.stream.is_none() {
            let limits = self.remaining();
            self.stream = Some(self.snapshot.session.begin_stream(
                &self.snapshot.policy,
                &limits,
                self.cancel,
            )?);
        }
        Ok(self.stream.as_mut().expect("the stream was just started"))
    }

    /// Bytes decoded so far, by every stream.
    fn decoded(&self) -> u64 {
        let current = self
            .stream
            .as_ref()
            .map_or(0, |stream| stream.totals().bytes_written);
        self.written.saturating_add(current)
    }

    /// Count a stream's use of the limits and let it go.
    fn retire(&mut self) {
        if let Some(stream) = self.stream.take() {
            let totals = stream.totals();
            self.read = self.read.saturating_add(totals.bytes_read);
            self.written = self.written.saturating_add(totals.bytes_written);
        }
    }

    fn entry(
        &mut self,
        id: EntryId,
        mode: IntegrityMode,
        progress: &mut dyn FnMut(StreamProgress),
    ) -> Result<(EntryVerdict, Option<String>), Stop> {
        let entry = self
            .snapshot
            .entry(id)
            .ok_or(Stop::Fatal(ArchiveError::EntryNotFound(id)))?;
        if mode == IntegrityMode::Sha256 && entry.kind != EntryKind::File {
            return Ok((
                EntryVerdict::Unsupported {
                    reason: "only files have a digest".into(),
                },
                None,
            ));
        }
        if entry.encrypted {
            return Ok((EntryVerdict::Encrypted, None));
        }
        if entry.size > self.limits.max_entry_bytes {
            return Ok((
                EntryVerdict::Skipped {
                    reason: "larger than the limit for one entry".into(),
                },
                None,
            ));
        }
        match entry.kind {
            EntryKind::Special => {
                return Ok((
                    EntryVerdict::Unsupported {
                        reason: "special files are not read".into(),
                    },
                    None,
                ));
            }
            // A link's target is its data. Streams refuse links, so the
            // preview reads it, with the same CRC check.
            EntryKind::Symlink => {
                return match preview_entry(
                    self.snapshot,
                    id,
                    &ArchiveLimits::default(),
                    self.cancel,
                ) {
                    Ok(preview) if preview.crc32_verified => Ok((
                        EntryVerdict::Verified {
                            bytes: preview.bytes.len() as u64,
                        },
                        None,
                    )),
                    Ok(_) => Ok((
                        EntryVerdict::Unsupported {
                            reason: "the link has no CRC to check".into(),
                        },
                        None,
                    )),
                    Err(error) => verdict(entry.encrypted, error).map(|verdict| (verdict, None)),
                };
            }
            EntryKind::File | EntryKind::Directory => {}
        }
        if let Err(error) = self.snapshot.check_entry(EntryAccess::Extract, id) {
            return verdict(entry.encrypted, error).map(|verdict| (verdict, None));
        }
        let stream = match self.stream() {
            Ok(stream) => stream,
            Err(error) => return verdict(entry.encrypted, error).map(|verdict| (verdict, None)),
        };
        let mut hash = (mode == IntegrityMode::Sha256).then(Sha256::new);
        let result = match &mut hash {
            Some(hash) => stream.copy_entry(id, hash, progress),
            None => stream.copy_entry(id, &mut io::sink(), progress),
        };
        match result {
            Ok(copied) if copied.crc32_verified => Ok((
                EntryVerdict::Verified {
                    bytes: copied.bytes_written,
                },
                hash.map(|hash| format!("{:x}", hash.finalize())),
            )),
            Ok(_) => Ok((
                EntryVerdict::Unsupported {
                    reason: "the entry has no CRC to check".into(),
                },
                None,
            )),
            Err(error) => {
                // The stream stops at its first error; the next entry gets
                // a new one.
                self.retire();
                verdict(entry.encrypted, error).map(|verdict| (verdict, None))
            }
        }
    }

    /// Check the source once more, through a stream, before reporting.
    /// Returns the bytes read and decoded in all.
    fn finish(mut self) -> Result<(u64, u64), ArchiveError> {
        let stream = match self.stream.take() {
            Some(stream) => stream,
            None => {
                let limits = self.remaining();
                self.snapshot
                    .session
                    .begin_stream(&self.snapshot.policy, &limits, self.cancel)?
            }
        };
        let totals = stream.finish()?;
        Ok((
            self.read.saturating_add(totals.bytes_read),
            self.written.saturating_add(totals.bytes_written),
        ))
    }
}

/// The verdict for an entry that failed with `error`.
fn verdict(encrypted: bool, error: ArchiveError) -> Result<EntryVerdict, Stop> {
    Ok(match error {
        ArchiveError::Cancelled | ArchiveError::SourceChanged => return Err(Stop::Fatal(error)),
        ArchiveError::LimitExceeded(limit) => return Err(Stop::Limit(limit)),
        ArchiveError::Unsupported(_) if encrypted => EntryVerdict::Encrypted,
        ArchiveError::Unsupported(reason) => EntryVerdict::Unsupported { reason },
        ArchiveError::InvalidArchive(reason) => EntryVerdict::Damaged { reason },
        ArchiveError::Io(reason) => EntryVerdict::Unreadable { reason },
        other => EntryVerdict::Unreadable {
            reason: other.to_string(),
        },
    })
}
