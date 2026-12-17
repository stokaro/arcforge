use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use arcforge_core::archive::CancellationToken;

use crate::limits::Limits;

/// How often a callback hears of progress in one phase. A new phase and
/// the end of a phase are reported at once.
const REPORT_INTERVAL: Duration = Duration::from_millis(100);

/// What an operation is doing when it reports progress.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Phase {
    /// Reading the archive's list of entries.
    Opening,
    /// Reading entries and checking them against their checksums.
    Testing,
    /// Writing entries into the destination folder.
    Extracting,
    /// Writing a new archive or an edited copy.
    Writing,
    /// Reading back what was written.
    Verifying,
    /// Putting the verified file in its place.
    Publishing,
}

/// How far an operation has come. A total of 0 means it is not known.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Progress {
    pub phase: Phase,
    pub entries_done: u64,
    pub entries_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

impl Progress {
    pub(crate) fn new(
        phase: Phase,
        (entries_done, entries_total): (u64, u64),
        (bytes_done, bytes_total): (u64, u64),
    ) -> Self {
        Self {
            phase,
            entries_done,
            entries_total,
            bytes_done,
            bytes_total,
        }
    }
}

type Callback = dyn Fn(Progress) + Send + Sync;

/// One operation's work: its limits, where it reports progress, and the
/// flag that cancels it.
///
/// A job may run several operations, one after another. Canceling it
/// cancels the one that runs and every later one, so a canceled job is not
/// used again.
#[derive(Clone, Default)]
pub struct Job {
    cancel: CancellationToken,
    limits: Limits,
    progress: Option<Arc<Callback>>,
}

impl Job {
    /// A job without limits or a progress callback.
    pub fn new() -> Self {
        Self::default()
    }

    /// Hold every operation of the job to `limits`.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// The limits of the job's operations.
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// Call `progress` as the job's operations go on.
    ///
    /// The callback may run on a thread the library starts for the work,
    /// never on two threads at once, and never after the operation has
    /// returned. It must not start another operation with this job.
    pub fn with_progress(mut self, progress: impl Fn(Progress) + Send + Sync + 'static) -> Self {
        self.progress = Some(Arc::new(progress));
        self
    }

    /// A handle that cancels this job from another thread, or from the
    /// progress callback.
    pub fn cancel_handle(&self) -> CancelHandle {
        CancelHandle(self.cancel.clone())
    }

    /// Cancel the job. The operation that runs stops at its next check and
    /// returns [`ErrorCode::Canceled`](crate::ErrorCode::Canceled).
    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    /// Whether the job was canceled.
    pub fn is_canceled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub(crate) fn token(&self) -> &CancellationToken {
        &self.cancel
    }

    /// Where an operation reports, for as long as the returned value lives.
    pub(crate) fn reporter(&self) -> Reporter {
        Reporter {
            gate: Arc::new(Gate {
                callback: self.progress.clone(),
                state: Mutex::new(State {
                    open: true,
                    last: None,
                }),
            }),
        }
    }
}

impl fmt::Debug for Job {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Job")
            .field("canceled", &self.is_canceled())
            .field("limits", &self.limits)
            .field("progress", &self.progress.is_some())
            .finish()
    }
}

/// Cancels a [`Job`] from anywhere.
#[derive(Clone, Debug)]
pub struct CancelHandle(CancellationToken);

impl CancelHandle {
    pub fn cancel(&self) {
        self.0.cancel();
    }
}

struct State {
    /// The operation has not returned yet.
    open: bool,
    /// The last report passed on, and its phase.
    last: Option<(Instant, Phase)>,
}

struct Gate {
    callback: Option<Arc<Callback>>,
    state: Mutex<State>,
}

impl Gate {
    fn report(&self, progress: Progress, finished: bool) {
        let Some(callback) = &self.callback else {
            return;
        };
        // Held while the callback runs: it never runs twice at once, and
        // closing the gate waits for a call in progress.
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.open {
            return;
        }
        let now = Instant::now();
        let same_phase = state.last.is_some_and(|(at, phase)| {
            phase == progress.phase && now.duration_since(at) < REPORT_INTERVAL
        });
        if same_phase && !finished {
            return;
        }
        state.last = Some((now, progress.phase));
        callback(progress);
    }
}

/// An operation's progress reporter. Dropping it closes the gate: reports
/// that arrive later, from a thread still ending, are not passed on.
pub(crate) struct Reporter {
    gate: Arc<Gate>,
}

impl Reporter {
    pub(crate) fn report(&self, progress: Progress) {
        let finished =
            progress.entries_total != 0 && progress.entries_done == progress.entries_total;
        self.gate.report(progress, finished);
    }

    /// A function that reports, for a core sink that needs one of its own.
    pub(crate) fn sender(&self) -> impl Fn(Progress) + Send + Sync + 'static {
        let gate = Arc::clone(&self.gate);
        move |progress| gate.report(progress, false)
    }
}

impl Drop for Reporter {
    fn drop(&mut self) {
        self.gate
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn reports_stop_when_the_operation_returns() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let job = Job::new().with_progress(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        let reporter = job.reporter();
        let late = reporter.sender();
        reporter.report(Progress::new(Phase::Testing, (0, 2), (0, 0)));
        drop(reporter);
        late(Progress::new(Phase::Verifying, (1, 2), (0, 0)));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_phase_reports_at_most_every_interval_and_its_end_at_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&calls);
        let job = Job::new().with_progress(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        let reporter = job.reporter();
        for done in 0..10 {
            reporter.report(Progress::new(Phase::Extracting, (done, 10), (0, 0)));
        }
        reporter.report(Progress::new(Phase::Extracting, (10, 10), (0, 0)));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_cancel_handle_cancels_its_job() {
        let job = Job::new();
        let handle = job.cancel_handle();
        assert!(!job.is_canceled());
        handle.cancel();
        assert!(job.is_canceled());
    }
}
