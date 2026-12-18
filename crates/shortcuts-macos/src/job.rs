//! A job's shared state: its cancellation, its progress and the watch
//! that notices a cancel in Shortcuts.

use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Duration;

use arcforge_core::archive::CancellationToken;

use crate::watch::CancelWatch;

/// One action's run. The Swift side reads its progress and feeds its watch
/// from another thread while [`crate::run`] works on this one.
#[derive(Debug)]
pub struct Job {
    token: CancellationToken,
    /// Thousandths done, or -1 while the total is unknown.
    progress: AtomicI32,
    watch: Mutex<CancelWatch>,
}

impl Default for Job {
    fn default() -> Self {
        Self::new()
    }
}

impl Job {
    pub fn new() -> Self {
        Self {
            token: CancellationToken::new(),
            progress: AtomicI32::new(-1),
            watch: Mutex::new(CancelWatch::default()),
        }
    }

    /// Stop the work at the core's next check.
    pub fn cancel(&self) {
        self.token.cancel();
    }

    pub fn is_canceled(&self) -> bool {
        self.token.is_cancelled()
    }

    /// Thousandths of the work done, or `None` before the total is known.
    pub fn progress(&self) -> Option<u32> {
        u32::try_from(self.progress.load(Ordering::Relaxed)).ok()
    }

    /// One sample of the base priority of the extension's watching thread,
    /// `at` since the job started. Returns true once the watch decided the
    /// run was canceled, which cancels the job.
    pub fn priority(&self, priority: i32, at: Duration) -> bool {
        let canceled = self
            .watch
            .lock()
            .map(|mut watch| watch.sample(priority, at))
            .unwrap_or(false);
        if canceled {
            self.cancel();
        }
        canceled
    }

    pub(crate) fn token(&self) -> &CancellationToken {
        &self.token
    }

    /// `done` of `total`, in units of the phase; `phase` of `phases` splits
    /// the bar between phases such as writing and checking.
    pub(crate) fn report(&self, phase: u32, phases: u32, done: u64, total: u64) {
        if total == 0 || phases == 0 {
            return;
        }
        let share = u128::from(done.min(total)) * 1000 / u128::from(total);
        let share = u32::try_from(share).unwrap_or(1000);
        let overall = (phase.min(phases - 1) * 1000 + share) / phases;
        self.progress
            .store(i32::try_from(overall).unwrap_or(1000), Ordering::Relaxed);
    }
}
