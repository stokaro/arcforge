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

/// Quick Look shows its spinner half a second after it starts to load.
const SETTLED: Duration = Duration::from_secs(3);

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
#[derive(Debug)]
pub struct LoadWatch {
    shown: Instant,
    spinning: Option<Instant>,
    replaced: usize,
}

impl LoadWatch {
    pub fn new(now: Instant) -> Self {
        Self {
            shown: now,
            spinning: None,
            replaced: 0,
        }
    }

    /// The view was attached again, or is visible again after another tab.
    pub fn shown(&mut self, now: Instant) {
        self.shown = now;
        self.spinning = None;
    }

    pub fn observe(&mut self, spinning: bool, now: Instant) -> LoadStep {
        if !spinning {
            self.spinning = None;
            if now.duration_since(self.shown) < SETTLED {
                return LoadStep::LookAgain(LOOK_AGAIN);
            }
            self.replaced = 0;
            return LoadStep::Rest;
        }
        let since = *self.spinning.get_or_insert(now);
        let Some(patience) = PATIENCE.get(self.replaced) else {
            return LoadStep::Rest;
        };
        let left = patience.saturating_sub(now.duration_since(since));
        if left.is_zero() {
            self.replaced += 1;
            self.spinning = None;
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

    #[test]
    fn a_page_that_arrives_ends_the_watch() {
        let start = Instant::now();
        let mut watch = LoadWatch::new(start);
        assert_eq!(watch.observe(false, start), LoadStep::LookAgain(LOOK_AGAIN));
        assert_eq!(
            watch.observe(true, after(start, 0.6)),
            LoadStep::LookAgain(LOOK_AGAIN)
        );
        assert_eq!(
            watch.observe(true, after(start, 5.5)),
            LoadStep::LookAgain(Duration::from_secs_f64(0.1))
        );
        assert_eq!(watch.observe(false, after(start, 5.55)), LoadStep::Rest);
    }

    #[test]
    fn a_spinner_that_stays_gets_two_new_views_and_then_rests() {
        let start = Instant::now();
        let mut watch = LoadWatch::new(start);
        watch.observe(true, start);
        assert_eq!(watch.observe(true, after(start, 5.0)), LoadStep::Replace);

        watch.shown(after(start, 5.3));
        assert_eq!(
            watch.observe(false, after(start, 5.3)),
            LoadStep::LookAgain(LOOK_AGAIN)
        );
        watch.observe(true, after(start, 6.0));
        assert_eq!(
            watch.observe(true, after(start, 11.5)),
            LoadStep::LookAgain(LOOK_AGAIN)
        );
        assert_eq!(watch.observe(true, after(start, 21.0)), LoadStep::Replace);

        watch.shown(after(start, 21.3));
        watch.observe(true, after(start, 22.0));
        assert_eq!(watch.observe(true, after(start, 90.0)), LoadStep::Rest);
    }

    #[test]
    fn a_page_that_arrived_restores_both_attempts() {
        let start = Instant::now();
        let mut watch = LoadWatch::new(start);
        watch.observe(true, start);
        assert_eq!(watch.observe(true, after(start, 5.0)), LoadStep::Replace);
        watch.shown(after(start, 5.3));
        assert_eq!(watch.observe(false, after(start, 9.0)), LoadStep::Rest);

        // The stall can also appear on return from the Hex tab.
        watch.shown(after(start, 60.0));
        watch.observe(true, after(start, 60.0));
        assert_eq!(watch.observe(true, after(start, 65.0)), LoadStep::Replace);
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
