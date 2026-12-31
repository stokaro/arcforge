//! Notices an embedded Quick Look view that never receives its document.
//!
//! `QLPreviewView` draws a document in a system service. On macOS 15 and 26
//! that service sometimes creates its window and never gets the request to
//! open the file. The view then keeps its spinner until it is replaced. It
//! happens without ArcForge too, mostly when a view is attached right after
//! another one closed, and now and then on the first view of a process.

use std::time::{Duration, Instant};

/// How long a spinner may stay before the view is replaced. The slowest page
/// that did arrive on a hosted Intel Mac took seven seconds, so the second
/// view gets more time. After that the spinner stays for the user to reload.
const PATIENCE: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(15)];

/// Quick Look shows its spinner half a second after it starts to load. A view
/// without one for this long has its page.
const SETTLED: Duration = Duration::from_secs(3);

/// The most that the time between two looks can count. While something else
/// blocks the main thread, neither the spinner nor a finished page can appear.
const LONGEST_GAP: Duration = Duration::from_secs(1);

const LOOK_AGAIN: Duration = Duration::from_millis(500);

/// The time the service needs to let go of a closed view of the same file.
const REOPEN_PAUSE: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LoadStep {
    /// Leave the view alone until something else redraws the window.
    Rest,
    /// Look at the view again after this time.
    LookAgain(Duration),
    /// Close the view and attach another one to the same file.
    Replace,
}

/// The loading state of one document over its successive views.
#[derive(Debug, Default)]
pub struct LoadWatch {
    looked: Option<Instant>,
    spinning: bool,
    /// How long the view was seen with, or without, its spinner.
    lasted: Duration,
    replaced: usize,
}

impl LoadWatch {
    /// The view was attached again, or is visible again after another tab.
    /// The attempts so far still count.
    pub fn shown(&mut self) {
        *self = Self {
            replaced: self.replaced,
            ..Self::default()
        };
    }

    pub fn observe(&mut self, spinning: bool, now: Instant) -> LoadStep {
        let last = self.looked.replace(now).unwrap_or(now);
        if spinning == self.spinning {
            self.lasted += now.duration_since(last).min(LONGEST_GAP);
        } else {
            self.spinning = spinning;
            self.lasted = Duration::ZERO;
        }
        if !spinning {
            if self.lasted < SETTLED {
                return LoadStep::LookAgain(LOOK_AGAIN);
            }
            self.replaced = 0;
            return LoadStep::Rest;
        }
        let Some(patience) = PATIENCE.get(self.replaced) else {
            return LoadStep::Rest;
        };
        let left = patience.saturating_sub(self.lasted);
        if left.is_zero() {
            self.replaced += 1;
            self.lasted = Duration::ZERO;
            LoadStep::Replace
        } else {
            LoadStep::LookAgain(left.min(LOOK_AGAIN))
        }
    }

    /// What is left of the pause after a view of the same file closed.
    pub fn pause_after_close(closed: Instant, now: Instant) -> Option<Duration> {
        let left = REOPEN_PAUSE.saturating_sub(now.duration_since(closed));
        (!left.is_zero()).then_some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(start: Instant, seconds: f64) -> Instant {
        start + Duration::from_secs_f64(seconds)
    }

    /// Look twice a second until the watch asks for something else, and
    /// return that step with its time.
    fn look(
        watch: &mut LoadWatch,
        start: Instant,
        from: f64,
        spinning: impl Fn(f64) -> bool,
    ) -> (LoadStep, f64) {
        let mut at = from;
        loop {
            match watch.observe(spinning(at), after(start, at)) {
                LoadStep::LookAgain(wait) => at += wait.as_secs_f64(),
                step => return (step, at),
            }
            assert!(at < from + 120.0, "the watch never ends");
        }
    }

    #[test]
    fn a_page_that_arrives_ends_the_watch() {
        let mut watch = LoadWatch::default();
        // The slowest page that arrives within the first wait.
        let (step, at) = look(&mut watch, Instant::now(), 0.0, |at| {
            (0.5..5.0).contains(&at)
        });
        assert_eq!((step, at), (LoadStep::Rest, 8.0));
    }

    #[test]
    fn a_spinner_that_stays_gets_two_new_views_and_then_rests() {
        let start = Instant::now();
        let mut watch = LoadWatch::default();
        assert_eq!(
            look(&mut watch, start, 0.0, |at| at >= 0.5),
            (LoadStep::Replace, 5.5)
        );
        watch.shown();
        assert_eq!(
            look(&mut watch, start, 6.0, |at| at >= 6.5),
            (LoadStep::Replace, 21.5)
        );
        watch.shown();
        assert_eq!(
            look(&mut watch, start, 22.0, |at| at >= 22.5),
            (LoadStep::Rest, 22.5)
        );
        assert_eq!(watch.observe(true, after(start, 90.0)), LoadStep::Rest);
    }

    #[test]
    fn a_page_that_arrived_restores_both_attempts() {
        let start = Instant::now();
        let mut watch = LoadWatch::default();
        assert_eq!(look(&mut watch, start, 0.0, |_| true).0, LoadStep::Replace);
        watch.shown();
        assert_eq!(look(&mut watch, start, 6.0, |_| false).0, LoadStep::Rest);

        // The stall can also appear on return from the Hex tab.
        watch.shown();
        assert_eq!(
            look(&mut watch, start, 60.0, |_| true),
            (LoadStep::Replace, 65.0)
        );
    }

    #[test]
    fn a_blocked_main_thread_does_not_restore_the_attempts() {
        let start = Instant::now();
        let mut watch = LoadWatch::default();
        for (from, wait) in [(0.0, 5.0), (30.0, 15.0)] {
            // Attaching the view or an open menu kept the first look, and the
            // spinner, back for longer than a loaded page takes to settle.
            watch.shown();
            for at in [from, from + 4.0] {
                assert_eq!(
                    watch.observe(false, after(start, at)),
                    LoadStep::LookAgain(LOOK_AGAIN)
                );
            }
            assert_eq!(
                look(&mut watch, start, from + 4.5, |_| true),
                (LoadStep::Replace, from + 4.5 + wait)
            );
        }
        watch.shown();
        assert_eq!(watch.observe(true, after(start, 60.0)), LoadStep::Rest);
    }

    #[test]
    fn a_blocked_main_thread_does_not_use_up_the_wait() {
        let start = Instant::now();
        let mut watch = LoadWatch::default();
        watch.observe(true, start);
        assert_eq!(
            watch.observe(true, after(start, 20.0)),
            LoadStep::LookAgain(LOOK_AGAIN)
        );
        assert_eq!(
            watch.observe(false, after(start, 20.1)),
            LoadStep::LookAgain(LOOK_AGAIN)
        );
    }

    #[test]
    fn a_closed_view_gets_a_short_pause_before_the_next() {
        let closed = Instant::now();
        assert_eq!(
            LoadWatch::pause_after_close(closed, closed),
            Some(REOPEN_PAUSE)
        );
        assert_eq!(
            LoadWatch::pause_after_close(closed, after(closed, 0.3)),
            None
        );
    }
}
