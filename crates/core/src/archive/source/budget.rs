//! Aggregate budgets for one traversal (#53).
//!
//! A traversal is everything a document chain opens, decodes and spools,
//! from the file the user selected down to the deepest nested layer. Its
//! budget is created once by whoever owns the chain (the desktop document,
//! one CLI invocation) and shared by every layer, detection pass, spool and
//! provider attempt below it. Cloning a [`TraversalBudget`] shares its
//! counters; nothing resets them, so a child layer, a fallback provider or
//! a retry draws on what is left rather than on a fresh allowance. Only
//! metadata charged for a layer whose open failed is given back (see
//! [`MetadataCharge`]): a layer that did not open retains none.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;

use super::super::{ArchiveError, ArchiveLimits, CancellationToken, StreamLimits};
use super::FileState;

/// What one traversal may use in total.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TraversalLimits {
    /// Layers below the selected file: 1 allows an archive inside it, 2 an
    /// archive inside that one.
    pub max_depth: u32,
    /// Physical bytes read from every backing source: detection, spooling
    /// and the providers' own reads while opening.
    pub max_read_bytes: u64,
    /// Bytes decoded out of entries into spools and child sources.
    pub max_decoded_bytes: u64,
    /// Metadata the opened layers retain, counted from their raw names,
    /// extra fields and comments.
    pub max_metadata_bytes: u64,
    /// Buffers detection and spooling hold in memory at once.
    pub max_memory_bytes: u64,
    /// Private temporary disk the spools hold at once.
    pub max_temp_bytes: u64,
    /// Wall-clock limit for the whole traversal, checked between bounded
    /// reads. [`Duration::MAX`] means none.
    pub time_limit: Duration,
}

/// The limits of work the user started, sees progress for and can cancel,
/// such as opening an archive inside another: none, except the buffers held
/// in memory at once. A private copy stops only while its volume keeps its
/// free-space reserve, as extraction does. Scripts can set explicit limits,
/// which nothing in the traversal can reset.
impl Default for TraversalLimits {
    fn default() -> Self {
        Self {
            max_depth: u32::MAX,
            max_read_bytes: u64::MAX,
            max_decoded_bytes: u64::MAX,
            max_metadata_bytes: u64::MAX,
            max_memory_bytes: 64 << 20,
            max_temp_bytes: u64::MAX,
            time_limit: Duration::MAX,
        }
    }
}

/// What a traversal has used so far, and the most it held at once.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct BudgetUsage {
    pub read_bytes: u64,
    pub decoded_bytes: u64,
    pub metadata_bytes: u64,
    pub memory_bytes: u64,
    pub peak_memory_bytes: u64,
    pub temp_bytes: u64,
    pub peak_temp_bytes: u64,
}

#[derive(Debug)]
struct BudgetState {
    limits: TraversalLimits,
    deadline: Option<Instant>,
    cancel: CancellationToken,
    read: AtomicU64,
    decoded: AtomicU64,
    metadata: AtomicU64,
    memory: AtomicU64,
    peak_memory: AtomicU64,
    temp: AtomicU64,
    peak_temp: AtomicU64,
    /// Handles of files beside the archive held open, and the handles
    /// reopened from them.
    file_handles: Arc<AtomicUsize>,
    /// A file beside the archive was wanted, and its folder may not be read.
    folder_refused: AtomicBool,
}

/// Metadata charged for a layer that is still being opened, given back
/// when dropped unless [kept](Self::keep). An open that fails, and is
/// perhaps read again, retains nothing of the layer, so its charge must
/// not narrow the next attempt's limits.
#[derive(Debug)]
#[must_use = "a charge that is not kept is given back when dropped"]
pub(in crate::archive) struct MetadataCharge {
    state: Arc<BudgetState>,
    bytes: u64,
}

impl MetadataCharge {
    /// Keep the charge: the layer opened and retains the metadata.
    pub(in crate::archive) fn keep(mut self) {
        self.bytes = 0;
    }
}

impl Drop for MetadataCharge {
    fn drop(&mut self) {
        if self.bytes > 0 {
            let _ = self
                .state
                .metadata
                .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                    Some(used.saturating_sub(self.bytes))
                });
        }
    }
}

/// The session-owned budget of one traversal. Clones share it.
#[derive(Clone, Debug)]
pub struct TraversalBudget {
    state: Arc<BudgetState>,
    /// Only clones within the same open share the sidecar list. Another open
    /// on the traversal must neither check nor discard this one's files.
    beside: Option<Arc<Mutex<Vec<FileState>>>>,
}

/// Which held resource a [`Reservation`] counts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Held {
    Memory,
    Temp,
}

/// Memory or temporary disk held until this is dropped.
#[derive(Debug)]
pub struct Reservation {
    state: Arc<BudgetState>,
    held: Held,
    bytes: u64,
}

impl TraversalBudget {
    /// A new budget, with its deadline counted from now. `cancel` stops
    /// every read, spool and provider call made under it.
    pub fn new(limits: TraversalLimits, cancel: &CancellationToken) -> Self {
        let deadline = Instant::now().checked_add(limits.time_limit);
        Self {
            state: Arc::new(BudgetState {
                limits,
                deadline,
                cancel: cancel.clone(),
                read: AtomicU64::new(0),
                decoded: AtomicU64::new(0),
                metadata: AtomicU64::new(0),
                memory: AtomicU64::new(0),
                peak_memory: AtomicU64::new(0),
                temp: AtomicU64::new(0),
                peak_temp: AtomicU64::new(0),
                file_handles: Arc::default(),
                folder_refused: AtomicBool::new(false),
            }),
            beside: None,
        }
    }

    /// Share all limits and charges, but track only files used by this open.
    pub(super) fn for_open(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
            beside: Some(Arc::default()),
        }
    }

    /// A budget for opening a document's files again long after its open,
    /// as a volume set's reads do: no limit, deadline or cancellation of
    /// its own, but this traversal's count of the handles held, so a file
    /// opened again takes a place among the files of the whole chain.
    pub(in crate::archive) fn for_reopening(&self) -> Self {
        Self {
            state: Arc::new(BudgetState {
                limits: TraversalLimits::default(),
                deadline: None,
                cancel: CancellationToken::default(),
                read: AtomicU64::new(0),
                decoded: AtomicU64::new(0),
                metadata: AtomicU64::new(0),
                memory: AtomicU64::new(0),
                peak_memory: AtomicU64::new(0),
                temp: AtomicU64::new(0),
                peak_temp: AtomicU64::new(0),
                file_handles: Arc::clone(&self.state.file_handles),
                folder_refused: AtomicBool::new(false),
            }),
            beside: None,
        }
    }

    /// The handles of files beside the archive, such as other volumes,
    /// that every layer of the traversal holds open now, including the
    /// handles providers reopened from them.
    pub fn open_file_handles(&self) -> usize {
        self.state.file_handles.load(Ordering::Acquire)
    }

    /// Remember a file beside the archive that is about to be read.
    pub(super) fn remember(&self, path: &Path, metadata: &std::fs::Metadata) {
        if let Some(beside) = &self.beside {
            let mut beside = beside.lock().unwrap_or_else(PoisonError::into_inner);
            beside.push(FileState::new(path, metadata));
        }
    }

    /// How many files beside the archive are remembered.
    pub(super) fn count_beside(&self) -> usize {
        let beside = self.beside.as_ref();
        beside.map_or(0, |beside| {
            beside.lock().unwrap_or_else(PoisonError::into_inner).len()
        })
    }

    /// Forget files that turned out to be no part of the archive, and may change.
    pub(super) fn forget_beside(&self, files: std::ops::Range<usize>) {
        if let Some(beside) = &self.beside {
            let mut beside = beside.lock().unwrap_or_else(PoisonError::into_inner);
            beside.drain(files);
        }
    }

    /// `error` of the open, or that one of the files beside the archive changed since it
    /// was opened: another volume of a set, or the disk that an image is based on.
    pub(super) fn or_changed(&self, error: ArchiveError) -> ArchiveError {
        error.after_a_look(|| self.check_beside())
    }

    /// Fail when one of the files beside the archive changed since it was opened.
    pub(super) fn check_beside(&self) -> Result<(), ArchiveError> {
        let Some(beside) = &self.beside else {
            return Ok(());
        };
        let beside = beside.lock().unwrap_or_else(PoisonError::into_inner);
        beside.iter().try_for_each(FileState::check)
    }

    /// A place for one more such handle, refused when `max` are open.
    pub(in crate::archive) fn take_file_handle(
        &self,
        max: usize,
    ) -> Result<super::sidecar::HandleSlot, ArchiveError> {
        super::sidecar::HandleSlot::take(&self.state.file_handles, max)
    }

    /// Record that a file beside the archive was wanted from a folder that
    /// may not be read.
    pub(in crate::archive) fn note_refused_folder(&self) {
        self.state.folder_refused.store(true, Ordering::Release);
    }

    pub(in crate::archive) fn folder_refused(&self) -> bool {
        self.state.folder_refused.load(Ordering::Acquire)
    }

    pub fn limits(&self) -> &TraversalLimits {
        &self.state.limits
    }

    pub fn cancellation(&self) -> &CancellationToken {
        &self.state.cancel
    }

    /// Fail once the traversal is cancelled or past its deadline.
    pub fn check(&self) -> Result<(), ArchiveError> {
        self.state.cancel.check()?;
        if self
            .state
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(ArchiveError::LimitExceeded("traversal time".into()));
        }
        Ok(())
    }

    /// The time left before the deadline; [`Duration::MAX`] without one.
    pub fn remaining_time(&self) -> Duration {
        match self.state.deadline {
            Some(deadline) => deadline.saturating_duration_since(Instant::now()),
            None => Duration::MAX,
        }
    }

    /// Count bytes that were read. The count is kept even when it passes
    /// the limit, so the traversal stays exhausted.
    pub fn charge_read(&self, bytes: u64) -> Result<(), ArchiveError> {
        charge(
            &self.state.read,
            bytes,
            self.state.limits.max_read_bytes,
            "traversal bytes read",
        )
    }

    /// Count bytes decoded out of an entry.
    pub fn charge_decoded(&self, bytes: u64) -> Result<(), ArchiveError> {
        charge(
            &self.state.decoded,
            bytes,
            self.state.limits.max_decoded_bytes,
            "traversal decoded bytes",
        )
    }

    /// Count metadata a layer retains.
    pub fn charge_metadata(&self, bytes: u64) -> Result<(), ArchiveError> {
        charge(
            &self.state.metadata,
            bytes,
            self.state.limits.max_metadata_bytes,
            "traversal metadata bytes",
        )
    }

    /// Count metadata a layer still being opened will retain once it
    /// opens. The charge narrows what the rest of the open may use, and is
    /// given back unless kept.
    pub(in crate::archive) fn charge_pending_metadata(
        &self,
        bytes: u64,
    ) -> Result<MetadataCharge, ArchiveError> {
        self.charge_metadata(bytes)?;
        Ok(MetadataCharge {
            state: Arc::clone(&self.state),
            bytes,
        })
    }

    /// Hold `bytes` of memory, refused before anything is allocated when
    /// the traversal does not have them.
    pub fn reserve_memory(&self, bytes: u64) -> Result<Reservation, ArchiveError> {
        self.reserve(Held::Memory, bytes)
    }

    /// Hold `bytes` of temporary disk, refused before anything is written
    /// when the traversal does not have them.
    pub fn reserve_temp(&self, bytes: u64) -> Result<Reservation, ArchiveError> {
        self.reserve(Held::Temp, bytes)
    }

    fn reserve(&self, held: Held, bytes: u64) -> Result<Reservation, ArchiveError> {
        self.check()?;
        let mut reservation = Reservation {
            state: Arc::clone(&self.state),
            held,
            bytes: 0,
        };
        reservation.grow(bytes)?;
        Ok(reservation)
    }

    /// Read bytes still allowed.
    pub fn remaining_read(&self) -> u64 {
        remaining(&self.state.read, self.state.limits.max_read_bytes)
    }

    /// Decoded bytes still allowed.
    pub fn remaining_decoded(&self) -> u64 {
        remaining(&self.state.decoded, self.state.limits.max_decoded_bytes)
    }

    /// Metadata bytes still allowed.
    pub fn remaining_metadata(&self) -> u64 {
        remaining(&self.state.metadata, self.state.limits.max_metadata_bytes)
    }

    /// Temporary disk not held now.
    pub fn remaining_temp(&self) -> u64 {
        remaining(&self.state.temp, self.state.limits.max_temp_bytes)
    }

    pub fn usage(&self) -> BudgetUsage {
        let load = |counter: &AtomicU64| counter.load(Ordering::Acquire);
        BudgetUsage {
            read_bytes: load(&self.state.read),
            decoded_bytes: load(&self.state.decoded),
            metadata_bytes: load(&self.state.metadata),
            memory_bytes: load(&self.state.memory),
            peak_memory_bytes: load(&self.state.peak_memory),
            temp_bytes: load(&self.state.temp),
            peak_temp_bytes: load(&self.state.peak_temp),
        }
    }

    /// The limits one provider call may use: the caller's, narrowed to
    /// what the traversal has left. The provider's reads are charged to
    /// the traversal afterwards, so a later call gets less.
    pub(in crate::archive) fn provider_limits(
        &self,
        requested: &ArchiveLimits,
    ) -> Result<ArchiveLimits, ArchiveError> {
        self.check()?;
        let mut limits = requested.clone();
        limits.max_read_bytes = limits.max_read_bytes.min(self.remaining_read());
        limits.max_metadata_bytes = limits.max_metadata_bytes.min(self.remaining_metadata());
        limits.max_central_directory_bytes = limits
            .max_central_directory_bytes
            .min(self.remaining_metadata());
        limits.operation_timeout = limits.operation_timeout.min(self.remaining_time());
        if limits.max_read_bytes == 0 {
            return Err(ArchiveError::LimitExceeded("traversal bytes read".into()));
        }
        if limits.operation_timeout.is_zero() {
            return Err(ArchiveError::LimitExceeded("traversal time".into()));
        }
        Ok(limits)
    }

    /// The limits for decoding one entry into a spool of at most
    /// `spool_limit` bytes, its decoders taking what `decoder_memory`
    /// allows.
    pub(in crate::archive) fn stream_limits(
        &self,
        spool_limit: u64,
        decoder_memory: super::super::DecoderMemory,
    ) -> StreamLimits {
        let decoded = self.remaining_decoded();
        StreamLimits {
            max_entries: 1,
            // The caller already bounded this spool and reserved its space.
            // Decoded bytes may also include a predecessor that is never written.
            max_entry_bytes: spool_limit.min(decoded),
            max_total_bytes: decoded,
            max_read_bytes: self.remaining_read(),
            operation_timeout: self.remaining_time(),
            decoder_memory,
        }
    }
}

impl Reservation {
    /// Hold `more` bytes in addition.
    pub fn grow(&mut self, more: u64) -> Result<(), ArchiveError> {
        if more == 0 {
            return Ok(());
        }
        let (counter, peak, limit, what) = match self.held {
            Held::Memory => (
                &self.state.memory,
                &self.state.peak_memory,
                self.state.limits.max_memory_bytes,
                "traversal memory",
            ),
            Held::Temp => (
                &self.state.temp,
                &self.state.peak_temp,
                self.state.limits.max_temp_bytes,
                "traversal temporary disk",
            ),
        };
        let total = counter
            .try_update(Ordering::AcqRel, Ordering::Acquire, |held| {
                held.checked_add(more).filter(|total| *total <= limit)
            })
            .map_err(|_| ArchiveError::LimitExceeded(what.into()))?
            + more;
        peak.fetch_max(total, Ordering::AcqRel);
        self.bytes += more;
        Ok(())
    }

    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let counter = match self.held {
            Held::Memory => &self.state.memory,
            Held::Temp => &self.state.temp,
        };
        counter.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

fn charge(counter: &AtomicU64, bytes: u64, limit: u64, what: &str) -> Result<(), ArchiveError> {
    let previous = counter
        .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
            Some(used.saturating_add(bytes))
        })
        .unwrap_or(u64::MAX);
    if previous.saturating_add(bytes) > limit {
        Err(ArchiveError::LimitExceeded(what.into()))
    } else {
        Ok(())
    }
}

/// What `counter` leaves of `limit`. `u64::MAX` is no limit and stays
/// one: a provider under a traversal the user started must not see a large
/// finite allowance and take it for a background budget (#543).
fn remaining(counter: &AtomicU64, limit: u64) -> u64 {
    if limit == u64::MAX {
        return u64::MAX;
    }
    limit.saturating_sub(counter.load(Ordering::Acquire))
}
