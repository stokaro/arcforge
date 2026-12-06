//! How far work the user started over an opened archive has come: a
//! filename review, a UTF-8 conversion check, a listing export, a cleanup
//! review or a save, and a split or a join of numbered parts. The user waits for it and can cancel it, so it has no
//! entry or time limit of its own and reports its progress instead.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;

/// How often a sink passes reports on at most, apart from phase changes.
const REPORT_INTERVAL: Duration = Duration::from_millis(100);

/// What the work is doing.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkPhase {
    /// Reading the archive's directory and entry headers again, to make
    /// sure the file has not changed since it was opened.
    Verifying,
    /// Going through the entries.
    Entries,
    /// A save checking the entries it keeps before it writes anything.
    Checking,
    /// A save writing its entries to a private stage beside the
    /// destination, or a split or a join writing its parts or file there.
    Writing,
    /// A save reading the stage it wrote back and checking each entry, or
    /// a split or a join reading back what it wrote.
    CheckingWritten,
}

/// One progress report. `done` starts again at each phase.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct WorkProgress {
    pub phase: WorkPhase,
    /// Entries done in this phase; parts for a split or a join.
    pub done: u64,
    /// The entries this phase goes through; zero while verifying.
    pub total: u64,
    /// Bytes written to the stage while writing, the bytes of the entries
    /// checked while checking it, or the bytes a test has decoded; zero in
    /// the other phases. A
    /// writer that does not report its bytes as it goes, such as rars for a
    /// RAR 5 archive, leaves them at zero until it has written the stage.
    pub bytes: u64,
}

impl WorkProgress {
    pub fn verifying() -> Self {
        Self::step(WorkPhase::Verifying, 0, 0, 0)
    }

    pub fn entries(done: u64, total: u64) -> Self {
        Self::step(WorkPhase::Entries, done, total, 0)
    }

    /// A report of `phase` with `done` of `total` entries and `bytes`.
    pub fn step(phase: WorkPhase, done: u64, total: u64, bytes: u64) -> Self {
        Self {
            phase,
            done,
            total,
            bytes,
        }
    }
}

type Receiver = dyn Fn(WorkProgress) + Send + Sync;

struct Shared {
    receive: Box<Receiver>,
    last: Mutex<Option<(Instant, WorkPhase)>>,
}

/// Where the work reports how far it has come. Clones share one receiver,
/// and the default has none. The work may report after every entry: the
/// sink passes a report on at once when the phase changes and otherwise at
/// most every 100 ms. The receiver runs on the worker's thread, so it must
/// be quick.
#[derive(Clone, Default)]
pub struct WorkProgressSink(Option<Arc<Shared>>);

impl WorkProgressSink {
    pub fn new(receive: impl Fn(WorkProgress) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(Shared {
            receive: Box::new(receive),
            last: Mutex::new(None),
        })))
    }

    pub fn report(&self, progress: WorkProgress) {
        let Some(shared) = &self.0 else {
            return;
        };
        let now = Instant::now();
        {
            let mut last = shared.last.lock().unwrap_or_else(PoisonError::into_inner);
            if last.is_some_and(|(at, phase)| {
                phase == progress.phase && now.duration_since(at) < REPORT_INTERVAL
            }) {
                return;
            }
            *last = Some((now, progress.phase));
        }
        (shared.receive)(progress);
    }

    /// Report `done` of `total` entries, counting from zero.
    pub(super) fn entry(&self, index: usize, total: usize) {
        if self.0.is_some() {
            self.report(WorkProgress::entries(index as u64, total as u64));
        }
    }

    /// Report a step of `phase`, without building the report when nothing
    /// receives it.
    pub(super) fn step(&self, phase: WorkPhase, done: u64, total: u64, bytes: u64) {
        if self.0.is_some() {
            self.report(WorkProgress::step(phase, done, total, bytes));
        }
    }
}

impl fmt::Debug for WorkProgressSink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("WorkProgressSink")
            .field(&self.0.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_phase_changes_at_once_and_others_at_most_every_interval() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let seen = Arc::clone(&seen);
            WorkProgressSink::new(move |progress| seen.lock().unwrap().push(progress))
        };
        sink.report(WorkProgress::verifying());
        for done in 0..1000 {
            sink.entry(done, 1000);
        }
        sink.report(WorkProgress::verifying());
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0], WorkProgress::verifying());
        assert_eq!(seen[1], WorkProgress::entries(0, 1000));
        assert_eq!(seen.last(), Some(&WorkProgress::verifying()));
        // A thousand quick reports arrive as the first one, not each one.
        assert!(seen.len() < 10, "{} reports passed on", seen.len());
    }
}
