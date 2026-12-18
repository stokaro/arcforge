//! Noticing that Shortcuts canceled a run.
//!
//! Shortcuts does not tell an App Intents extension that the user stopped a
//! shortcut: on macOS 15 and 26 the task of `perform()` is not canceled,
//! the progress object's cancellation handler is not called, and
//! `CancellableIntent` (macOS 26.4) was not called either. What does
//! happen is that the shortcut runner drops its assertion on the extension,
//! and RunningBoard moves the process into the background band at once:
//! the base priority of its threads falls from 31 or more to 4 within about
//! a third of a second. While a shortcut runs, the extension holds a
//! user-initiated activity, so the drop does not come from idling.
//!
//! The Swift side samples the base priority of a user-initiated thread
//! about four times a second and passes each sample here. The watch arms
//! itself once it has seen a normal priority, and decides the run was
//! canceled when the priority stays in the background band for a second.
//! A short dip, such as under memory pressure, does not cancel. Measured
//! in docs/decisions/shortcuts.md.

use std::time::Duration;

/// The highest base priority of the background band.
pub const BACKGROUND: i32 = 4;
/// The lowest base priority that counts as running normally: utility work
/// is 20, user-initiated work 31 and more.
pub const NORMAL: i32 = 20;
/// How long the priority stays in the background band before the run
/// counts as canceled.
pub const STEADY: Duration = Duration::from_secs(1);

/// The state of one job's watch.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CancelWatch {
    /// A normal priority was seen, so a drop means something.
    armed: bool,
    /// When the priority last fell into the background band.
    low_since: Option<Duration>,
    canceled: bool,
}

impl CancelWatch {
    /// One sample, `at` since the job started. Returns true from the
    /// sample that decides the run was canceled on.
    pub fn sample(&mut self, priority: i32, at: Duration) -> bool {
        if self.canceled {
            return true;
        }
        if priority >= NORMAL {
            self.armed = true;
            self.low_since = None;
        } else if priority <= BACKGROUND && self.armed {
            let since = *self.low_since.get_or_insert(at);
            if at.saturating_sub(since) >= STEADY {
                self.canceled = true;
            }
        } else {
            // In between: neither normal nor in the background band.
            self.low_since = None;
        }
        self.canceled
    }
}
