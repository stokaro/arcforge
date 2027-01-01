//! Bounded read-only checks over an opened archive's verified entry streams.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io;
use std::time::Instant;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{
    ArchiveCapability, ArchiveEntry, ArchiveError, ArchiveLimits, ArchiveSnapshot, ArchiveStream,
    CancellationToken, EntryAccess, EntryId, EntryKind, EntryLink, PasswordEvidence,
    PasswordStatus, StreamLimits, StreamProgress, StreamTotals,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntegrityMode {
    Test,
    Sha256,
}

#[cfg(target_os = "macos")]
impl ArchiveSnapshot {
    /// Recheck a delayed test answer against the session that produced it.
    /// The empty pass runs the test's source checks without reading the
    /// individual payloads again or requiring extraction permission.
    pub fn check_test_source(&self, cancel: &CancellationToken) -> Result<(), ArchiveError> {
        cancel.check()?;
        self.check_backing()?;
        self.require(ArchiveCapability::Test)?;
        self.session
            .begin_stream(&self.policy, &StreamLimits::user_started(), cancel)?
            .finish()?;
        self.check_backing()?;
        cancel.check()
    }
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
    /// Encrypted, and the session's password does not decrypt it: the
    /// format's check value refused it, or the decrypted data failed its
    /// checksum, which damage would also cause.
    WrongPassword { evidence: PasswordEvidence },
    /// ArcForge cannot read this kind of entry or its compression.
    Unsupported { reason: String },
    /// Larger than the test's limit for one entry.
    Skipped { reason: String },
    /// The file could not be read at this entry.
    Unreadable { reason: String },
    /// Its data is in another file that is missing or was refused, such as a cabinet
    /// beside an installer or the WIM that this one is based on.
    MissingFile {
        /// What it is to the archive, as in [`ArchiveError::MissingSidecar`].
        needs: String,
        /// Its name, for people.
        file: String,
        reason: String,
        /// See [`ArchiveError::MissingSidecar`].
        #[serde(skip)]
        native: Box<std::ffi::OsString>,
    },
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
            Self::Unreadable { reason } | Self::MissingFile { reason, .. } => Some(reason.clone()),
            Self::Encrypted => Some("encrypted, and no password was given".into()),
            Self::WrongPassword {
                evidence: PasswordEvidence::CheckValue,
            } => Some("the password does not open this entry".into()),
            Self::WrongPassword {
                evidence: PasswordEvidence::Checksum,
            } => Some(
                "it fails its checksum after decryption: the password is wrong or the data is damaged"
                    .into(),
            ),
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
    /// Damage after the last entry the archive lists, such as a truncated
    /// TAR: the entries before it can be read, the archive is damaged.
    /// Reported for a test of the whole archive, and when the end of the data
    /// that was read is damaged and no tested entry is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive_damage: Option<String>,
    /// What the test compared and what it did not, in sentences, where the
    /// format's checks need saying: a package's digests are checked, and its
    /// signatures are not.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<String>,
    /// What the test found that is no damage, as sentences: data behind a
    /// compressed stream.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub entries: Vec<TestedEntry>,
}

impl TestReport {
    /// The entries that did not pass, in directory order.
    pub fn problems(&self) -> impl Iterator<Item = &TestedEntry> {
        self.entries
            .iter()
            .filter(|entry| !entry.verdict.verified())
    }

    /// The files that entries of the archive need and that are missing, each once.
    pub fn missing_files(&self) -> Vec<(&str, &std::ffi::OsStr)> {
        let mut files = Vec::new();
        for entry in &self.entries {
            if let EntryVerdict::MissingFile { file, native, .. } = &entry.verdict
                && !files.iter().any(|(_, known)| *known == native.as_os_str())
            {
                files.push((file.as_str(), native.as_os_str()));
            }
        }
        files
    }

    /// How many of the entries in `damaged` failed because the archive's file
    /// could not be read, as opposed to what it holds.
    pub fn unreadable(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| matches!(entry.verdict, EntryVerdict::Unreadable { .. }))
            .count()
    }
}

/// How far a test is: entries finished out of all, and bytes decoded.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TestProgress {
    pub entries_done: usize,
    pub entries_total: usize,
    pub bytes_done: u64,
}

/// Read every selected entry (all entries when `selected` is empty) and
/// report each one, going on past damaged entries. In Sha256 mode only
/// files are read, and each verified file carries its digest.
///
/// After a damaged entry the provider's stream goes on with the next one;
/// a stream that cannot (a read failed) is replaced by a new one with what
/// is left of the limits. A cancellation or a change to the file ends the
/// test with an error; a limit ends it with the entries not reached marked
/// as not tested. Before reporting, the source is checked once more against
/// the snapshot. After a limit that check has the read and time allowance
/// of opening an archive, and if even that is not enough the report says
/// the test stopped, so a limit never discards what was found.
pub fn test_archive(
    snapshot: &ArchiveSnapshot,
    selected: &BTreeSet<EntryId>,
    mode: IntegrityMode,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(TestProgress),
) -> Result<TestReport, ArchiveError> {
    test(snapshot, selected, mode, limits, cancel, progress, false)
}

/// [`test_archive`] for an archive that was opened only to test it. The list of a
/// compressed TAR needs the whole stream, so the open has compared its check
/// already, and the test does not decode it again. A digest needs the data.
pub fn test_opened_archive(
    snapshot: &ArchiveSnapshot,
    selected: &BTreeSet<EntryId>,
    mode: IntegrityMode,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(TestProgress),
) -> Result<TestReport, ArchiveError> {
    let after_open = mode == IntegrityMode::Test;
    test(
        snapshot, selected, mode, limits, cancel, progress, after_open,
    )
}

fn test(
    snapshot: &ArchiveSnapshot,
    selected: &BTreeSet<EntryId>,
    mode: IntegrityMode,
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(TestProgress),
    after_open: bool,
) -> Result<TestReport, ArchiveError> {
    let started = Instant::now();
    cancel.check()?;
    // An archive inside another reads a copy, which stays intact when the
    // file it came from changes; the test is of the file's content.
    snapshot.check_backing()?;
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
        after_open,
        ids: ids.clone(),
        read: 0,
        written: 0,
    };
    let total = ids.len();
    // A hard link or copy holds the data of the entry it names. When this
    // test reads that entry, the link takes its result rather than reading
    // the same data again, which in a solid archive means decoding from the
    // start.
    let linked = |entry: &ArchiveEntry| match entry.link {
        Some(EntryLink::HardLink { source } | EntryLink::Copy { source }) => Some(source),
        _ => None,
    };
    let named: HashSet<EntryId> = ids
        .iter()
        .filter_map(|&id| snapshot.entry(id).and_then(linked))
        .collect();
    let mut results: HashMap<EntryId, (EntryVerdict, Option<String>)> = HashMap::new();
    let mut entries = Vec::with_capacity(total);
    let mut stopped = None;
    for id in ids {
        cancel.check()?;
        let entry = snapshot.entry(id).ok_or(ArchiveError::EntryNotFound(id))?;
        if stopped.is_none() && started.elapsed() >= limits.operation_timeout {
            stopped = Some("test time".to_owned());
        }
        let (verdict, sha256) = if stopped.is_some() {
            (EntryVerdict::NotTested, None)
        } else if let Some(result) = linked(entry).and_then(|source| results.get(&source)) {
            result.clone()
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
        if named.contains(&id) {
            results.insert(id, (verdict.clone(), sha256.clone()));
        }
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
    let mut rest = None;
    if whole_archive && mode == IntegrityMode::Test && stopped.is_none() {
        let before = run.decoded();
        let mut report = |read: u64| {
            progress(TestProgress {
                entries_done: total,
                entries_total: total,
                bytes_done: before.saturating_add(read),
            });
        };
        match run.rest(&mut report) {
            Ok(damage) => rest = damage,
            Err(Stop::Limit(limit)) => stopped = Some(limit),
            Err(Stop::Fatal(error)) => return Err(error),
        }
    }
    let End {
        read: bytes_read,
        limit: final_limit,
        damage: end,
    } = run.finish(stopped.is_some())?;
    if stopped.is_none() {
        stopped = final_limit.map(|limit| format!("{limit} (checking the file again)"));
    }
    let bytes_verified = entries
        .iter()
        .map(|entry| match entry.verdict {
            EntryVerdict::Verified { bytes } => bytes,
            _ => 0,
        })
        .sum();
    let count = |test: fn(&EntryVerdict) -> bool| {
        entries.iter().filter(|entry| test(&entry.verdict)).count()
    };
    let verified = count(EntryVerdict::verified);
    let damaged = count(EntryVerdict::damaged);
    let not_tested = count(|verdict| *verdict == EntryVerdict::NotTested);
    let unverified = entries.len() - verified - damaged - not_tested;
    let recovered = snapshot.capabilities().format.id == super::recovery::RECOVERED_FORMAT;
    let archive_damage = whole_archive
        .then(|| snapshot.session.damage())
        .flatten()
        .or(rest)
        // The entries say it when any is damaged.
        .or(end.filter(|_| damaged == 0));
    let outcome = if damaged > 0 || archive_damage.is_some() {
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
        archive_damage,
        checks: snapshot.session.checks(),
        warnings: [
            snapshot.session.found_while_reading(),
            snapshot.cautions.clone(),
        ]
        .concat(),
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

/// What the check after the last entry found.
#[derive(Default)]
struct End {
    /// The bytes read in all.
    read: u64,
    /// The limit that kept the check from running.
    limit: Option<String>,
    /// What is wrong with the stream of the entries.
    damage: Option<String>,
}

/// A test in progress: the provider's current stream and what the earlier
/// streams used of the limits.
struct TestRun<'a> {
    snapshot: &'a ArchiveSnapshot,
    limits: &'a StreamLimits,
    cancel: &'a CancellationToken,
    started: Instant,
    stream: Option<ArchiveStream<'a>>,
    /// What the open checked counts.
    after_open: bool,
    /// The entries the test reads, in order, for each new stream's
    /// `will_read`.
    ids: Vec<EntryId>,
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

    /// The current stream, or a new one that knows the test reads `id`
    /// and the entries after it.
    fn stream(&mut self, id: EntryId) -> Result<&mut ArchiveStream<'a>, ArchiveError> {
        if self.stream.is_none() {
            let limits = self.remaining();
            let mut stream =
                self.snapshot
                    .session
                    .begin_stream(&self.snapshot.policy, &limits, self.cancel)?;
            if self.after_open {
                stream.count_the_open();
            }
            stream.will_read(&mut self.ids.iter().copied().skip_while(|&next| next != id));
            self.stream = Some(stream);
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

    /// Compare what the archive records besides its entries.
    fn rest(&mut self, read: &mut dyn FnMut(u64)) -> Result<Option<String>, Stop> {
        // The stream stays: its end can have a check of its own.
        let streamed = self
            .stream
            .as_ref()
            .map_or(0, |stream| stream.totals().bytes_read);
        let mut limits = self.remaining();
        limits.max_read_bytes = limits.max_read_bytes.saturating_sub(streamed);
        match self
            .snapshot
            .session
            .verify_rest(&limits, self.cancel, read)
        {
            Ok((damage, bytes)) => {
                self.read = self.read.saturating_add(bytes);
                Ok(damage)
            }
            Err(ArchiveError::LimitExceeded(limit)) => Err(Stop::Limit(limit)),
            Err(error) => Err(Stop::Fatal(error)),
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
        // An entry the session has a password for is read like any other;
        // a wrong password shows as its own verdict.
        if entry.encrypted
            && !matches!(
                self.snapshot.password_status(),
                PasswordStatus::Checked | PasswordStatus::Unchecked
            )
        {
            // A password would not help with a cipher ArcForge does not read.
            let verdict = match self.snapshot.check_entry(EntryAccess::Extract, id) {
                Err(ArchiveError::Unsupported(reason)) => EntryVerdict::Unsupported { reason },
                _ => EntryVerdict::Encrypted,
            };
            return Ok((verdict, None));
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
            // A link's target is its data; the stream reads it for a test
            // as it reads a file, with the same CRC check.
            EntryKind::Symlink => {}
            EntryKind::File | EntryKind::Directory => {
                if let Err(error) = self.snapshot.check_entry(EntryAccess::Extract, id) {
                    return verdict(error).map(|verdict| (verdict, None));
                }
            }
        }
        // A stream that cannot start says something about the archive, not
        // about this entry: a limit stops the test, anything else fails it.
        // Giving it to the entry as a verdict would start another stream,
        // and another source check, for every entry left.
        let stream = match self.stream(id) {
            Ok(stream) => stream,
            Err(ArchiveError::LimitExceeded(limit)) => return Err(Stop::Limit(limit)),
            Err(error) => return Err(Stop::Fatal(error)),
        };
        let mut hash = (mode == IntegrityMode::Sha256).then(Sha256::new);
        let result = match &mut hash {
            Some(hash) => stream.verify_entry(id, hash, progress),
            None => stream.verify_entry(id, &mut io::sink(), progress),
        };
        match result {
            Ok(copied) if copied.crc32_verified => Ok((
                EntryVerdict::Verified {
                    bytes: copied.bytes_written,
                },
                hash.map(|hash| format!("{:x}", hash.finalize())),
            )),
            // The digest is of the data as read, which nothing in the
            // archive confirms; the verdict says so.
            Ok(_) => Ok((
                EntryVerdict::Unsupported {
                    reason: if hash.is_some() {
                        "the archive records no checksum of this entry's data, so its SHA-256 is of the data as read, unconfirmed".into()
                    } else {
                        "nothing in the archive checks this entry's data".into()
                    },
                },
                hash.map(|hash| format!("{:x}", hash.finalize())),
            )),
            Err(error) => {
                // Damage in this entry's data leaves the stream usable for
                // the next; anything else gets the next entry a new stream.
                if !stream.resume_after_entry_error() {
                    self.retire();
                }
                verdict(error).map(|verdict| (verdict, None))
            }
        }
    }

    /// Check the source once more, through a stream, before reporting.
    /// After the test's own limits stopped it, or stop the check, the check
    /// has the allowance of opening an archive, so a limit never turns what
    /// was found into an error. Neither does damage that the stream of the
    /// entries reports again at its end.
    fn finish(mut self, stopped: bool) -> Result<End, ArchiveError> {
        let mut damage = None;
        if !stopped {
            let checked = match self.stream.take() {
                Some(stream) => {
                    let before = stream.totals();
                    stream.finish().map_err(|error| (error, before))
                }
                None => {
                    let limits = self.remaining();
                    self.snapshot
                        .session
                        .begin_stream(&self.snapshot.policy, &limits, self.cancel)
                        .map_err(|error| (error, StreamTotals::default()))
                        .and_then(|stream| {
                            let before = stream.totals();
                            stream.finish().map_err(|error| (error, before))
                        })
                }
            };
            match checked {
                Ok(totals) => {
                    return Ok(End {
                        read: self.read.saturating_add(totals.bytes_read),
                        ..End::default()
                    });
                }
                Err((ArchiveError::LimitExceeded(_), totals)) => {
                    self.read = self.read.saturating_add(totals.bytes_read);
                }
                Err((ArchiveError::InvalidArchive(reason), totals)) => {
                    self.read = self.read.saturating_add(totals.bytes_read);
                    damage = Some(reason);
                }
                Err((error, _)) => return Err(error),
            }
        }
        self.retire();
        // The allowance of opening an archive the user chose: no read or
        // time limit, since the user can still cancel.
        let allowance = ArchiveLimits::user_started();
        let limits = StreamLimits {
            max_read_bytes: allowance.max_read_bytes,
            operation_timeout: allowance.operation_timeout,
            ..self.limits.clone()
        };
        let checked = self
            .snapshot
            .session
            .begin_stream(&self.snapshot.policy, &limits, self.cancel)
            .and_then(|stream| {
                let read = stream.totals().bytes_read;
                stream.finish().map(|totals| totals.bytes_read.max(read))
            });
        match checked {
            Ok(read) => Ok(End {
                read: self.read.saturating_add(read),
                limit: None,
                damage,
            }),
            Err(ArchiveError::LimitExceeded(limit)) => Ok(End {
                read: self.read,
                limit: Some(limit),
                damage,
            }),
            Err(error) => Err(error),
        }
    }
}

/// The verdict for an entry that failed with `error`.
fn verdict(error: ArchiveError) -> Result<EntryVerdict, Stop> {
    Ok(match error {
        // A decoder that needs more memory than the test may take stops
        // it with the amount, so the user can allow it and test again.
        // So does a disk of the user that has no room for a private copy.
        ArchiveError::Cancelled
        | ArchiveError::SourceChanged
        | ArchiveError::InsufficientSpace { .. }
        | ArchiveError::SpoolSpace { .. }
        | ArchiveError::MemoryNeeded { .. } => {
            return Err(Stop::Fatal(error));
        }
        ArchiveError::MissingSidecar {
            ref kind,
            ref reference,
            ref native,
            ..
        }
        | ArchiveError::SidecarDenied {
            ref kind,
            ref reference,
            ref native,
            ..
        } => EntryVerdict::MissingFile {
            needs: kind.clone(),
            file: reference.clone(),
            reason: error.to_string(),
            native: native.clone(),
        },
        ArchiveError::ProviderUnavailable { .. } => EntryVerdict::Unsupported {
            reason: error.to_string(),
        },
        ArchiveError::LimitExceeded(limit) => return Err(Stop::Limit(limit)),
        ArchiveError::PasswordRequired { .. } => EntryVerdict::Encrypted,
        ArchiveError::WrongPassword { evidence, .. } => EntryVerdict::WrongPassword { evidence },
        ArchiveError::Unsupported(reason) => EntryVerdict::Unsupported { reason },
        ArchiveError::InvalidArchive(reason) => EntryVerdict::Damaged { reason },
        ArchiveError::DamagedOrEncrypted { problem, .. } => EntryVerdict::Damaged {
            reason: format!("it is damaged, or it has a password that was not given: {problem}"),
        },
        ArchiveError::Io(reason) => EntryVerdict::Unreadable { reason },
        other => EntryVerdict::Unreadable {
            reason: other.to_string(),
        },
    })
}
