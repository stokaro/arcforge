//! The limits a script may set on a write that has none by default: a RAR
//! or TAR create or save. Without them such a write runs until it is done
//! or canceled. With them it stops, keeping the source and leaving no
//! stage, once its entries, its time or the archive bytes it reads go past
//! what was set.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::source::ReadMeter;
use super::{ArchiveError, CancellationToken, StreamLimits};

/// How often a limited write looks at its clock, its reads and Cancel.
const POLL: Duration = Duration::from_millis(10);

/// Whether `limits` bound the entries of a write: their count, a size or
/// the total.
pub(in crate::archive) fn bounds_entries(limits: &StreamLimits) -> bool {
    limits.max_entries != u64::MAX
        || limits.max_entry_bytes != u64::MAX
        || limits.max_total_bytes != u64::MAX
}

/// Check the entries a write will hold, given their sizes, against the
/// entry count, entry size and total size of `limits`. `what` names the
/// work in the error, such as "RAR save".
pub(in crate::archive) fn check_entries(
    limits: &StreamLimits,
    what: &str,
    sizes: impl IntoIterator<Item = u64>,
) -> Result<(), ArchiveError> {
    let mut count = 0_u64;
    let mut total = 0_u64;
    for size in sizes {
        count += 1;
        total = total.saturating_add(size);
        if size > limits.max_entry_bytes {
            return Err(ArchiveError::LimitExceeded(format!("{what} entry size")));
        }
    }
    if count > limits.max_entries {
        return Err(ArchiveError::LimitExceeded(format!("{what} entry count")));
    }
    if total > limits.max_total_bytes {
        return Err(ArchiveError::LimitExceeded(format!("{what} total size")));
    }
    Ok(())
}

/// The time and read limits of one write. The write adds the archive bytes
/// it reads, the source it copies from and the stage it reads back, to
/// [`WriteBudget::meter`], or to a counter it already keeps, given with
/// [`WriteBudget::counting`].
pub(in crate::archive) struct WriteBudget {
    what: &'static str,
    deadline: Option<Instant>,
    max_read: u64,
    meter: ReadMeter,
    /// Another counter of the write's archive reads, such as the read count
    /// of the RAR session it copies from, with its value at the start.
    other: Option<(Arc<AtomicU64>, u64)>,
    /// What a decoder of the source may take.
    memory: super::DecoderMemory,
}

impl WriteBudget {
    /// The budget of `limits` for work starting now.
    pub(in crate::archive) fn new(what: &'static str, limits: &StreamLimits) -> Self {
        Self {
            what,
            deadline: limits.deadline(Instant::now()),
            max_read: limits.max_read_bytes,
            meter: ReadMeter::default(),
            other: None,
            memory: limits.decoder_memory,
        }
    }

    /// What a decoder of the source, or of the stage read back, may take.
    pub(in crate::archive) fn memory(&self) -> super::DecoderMemory {
        self.memory
    }

    /// Count what `counter` grows by from now on as reads of this write.
    pub(in crate::archive) fn counting(mut self, counter: &Arc<AtomicU64>) -> Self {
        self.other = Some((Arc::clone(counter), counter.load(Ordering::Relaxed)));
        self
    }

    /// Where the write adds the archive bytes it reads.
    pub(in crate::archive) fn meter(&self) -> &ReadMeter {
        &self.meter
    }

    /// The archive bytes the write has read so far.
    pub(in crate::archive) fn reads(&self) -> u64 {
        let other = self.other.as_ref().map_or(0, |(counter, start)| {
            counter.load(Ordering::Relaxed).saturating_sub(*start)
        });
        self.meter.total().saturating_add(other)
    }

    fn limited(&self) -> bool {
        self.deadline.is_some() || self.max_read != u64::MAX
    }

    /// Fail once the time is up or the reads went past their limit. The
    /// write calls this last before it publishes.
    pub(in crate::archive) fn check(&self) -> Result<(), ArchiveError> {
        if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return Err(ArchiveError::LimitExceeded(format!("{} time", self.what)));
        }
        if self.reads() > self.max_read {
            return Err(ArchiveError::LimitExceeded(format!(
                "{} archive bytes read",
                self.what
            )));
        }
        Ok(())
    }

    /// Run `work` with a cancellation that also fires within [`POLL`] of
    /// the time or the reads going past their limit; the limit is then the
    /// error in place of `Cancelled`. Without a time or read limit `work`
    /// gets `cancel` itself. Any other result stays as it is, since it may
    /// follow publication.
    pub(in crate::archive) fn run<T>(
        &self,
        cancel: &CancellationToken,
        work: impl FnOnce(&CancellationToken) -> Result<T, ArchiveError>,
    ) -> Result<T, ArchiveError> {
        if !self.limited() {
            return work(cancel);
        }
        self.check()?;
        // The work sees the caller's Cancel at once through the child; the
        // watch sets the child's own flag, the one rars sees, for a limit
        // and for that Cancel alike.
        let stop = cancel.child();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let watch = scope.spawn(|| {
                while !done.load(Ordering::Acquire) {
                    if cancel.is_cancelled() || self.check().is_err() {
                        stop.cancel();
                        break;
                    }
                    std::thread::park_timeout(POLL);
                }
            });
            let result = {
                // Tells the watch the work is over also while a panic in it
                // unwinds; the scope waits for the watch before it passes
                // the panic on.
                let _over = WorkOver {
                    done: &done,
                    watch: watch.thread(),
                };
                work(&stop)
            };
            let _ = watch.join();
            match result {
                // A limit stopped the work, not the caller: say which.
                Err(ArchiveError::Cancelled) if !cancel.is_cancelled() => {
                    Err(self.check().err().unwrap_or(ArchiveError::Cancelled))
                }
                result => result,
            }
        })
    }
}

/// Ends the watch of [`WriteBudget::run`] when dropped, however the work
/// ended.
struct WorkOver<'a> {
    done: &'a AtomicBool,
    watch: &'a std::thread::Thread,
}

impl Drop for WorkOver<'_> {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        self.watch.unpark();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(change: impl FnOnce(&mut StreamLimits)) -> StreamLimits {
        let mut limits = StreamLimits::user_started();
        change(&mut limits);
        limits
    }

    #[test]
    fn entries_within_the_explicit_limits_pass_and_others_name_the_limit() {
        let none = StreamLimits::user_started();
        assert_eq!(check_entries(&none, "RAR save", [u64::MAX, 1, 2]), Ok(()));
        let refused =
            |limits: &StreamLimits| check_entries(limits, "RAR save", [10, 20, 30]).unwrap_err();
        assert_eq!(
            refused(&limits(|limits| limits.max_entries = 2)),
            ArchiveError::LimitExceeded("RAR save entry count".into())
        );
        assert_eq!(
            refused(&limits(|limits| limits.max_entry_bytes = 25)),
            ArchiveError::LimitExceeded("RAR save entry size".into())
        );
        assert_eq!(
            refused(&limits(|limits| limits.max_total_bytes = 59)),
            ArchiveError::LimitExceeded("RAR save total size".into())
        );
        assert_eq!(
            check_entries(
                &limits(|limits| {
                    limits.max_entries = 3;
                    limits.max_entry_bytes = 30;
                    limits.max_total_bytes = 60;
                }),
                "RAR save",
                [10, 20, 30]
            ),
            Ok(())
        );
    }

    #[test]
    fn an_unlimited_budget_runs_the_work_with_the_callers_cancel() {
        let cancel = CancellationToken::new();
        let budget = WriteBudget::new("TAR save", &StreamLimits::user_started());
        budget.meter().add(u64::MAX);
        let same = budget.run(&cancel, |given| {
            cancel.cancel();
            Ok(given.is_cancelled())
        });
        assert_eq!(same, Ok(true));
        assert_eq!(budget.check(), Ok(()));
    }

    #[test]
    fn the_deadline_stops_work_that_waits_for_cancel_and_names_the_time() {
        let budget = WriteBudget::new(
            "TAR save",
            &limits(|limits| limits.operation_timeout = Duration::from_millis(50)),
        );
        let started = Instant::now();
        let stopped = budget.run(&CancellationToken::new(), |cancel| {
            while !cancel.is_cancelled() {
                assert!(started.elapsed() < Duration::from_secs(30), "never stopped");
                std::thread::sleep(Duration::from_millis(1));
            }
            cancel.check()
        });
        assert_eq!(
            stopped,
            Err(ArchiveError::LimitExceeded("TAR save time".into()))
        );
    }

    #[test]
    fn reads_past_the_limit_stop_the_work_counting_both_counters() {
        let session = Arc::new(AtomicU64::new(1_000));
        let budget = WriteBudget::new("RAR save", &limits(|limits| limits.max_read_bytes = 100))
            .counting(&session);
        budget.meter().add(60);
        assert_eq!(budget.reads(), 60);
        assert_eq!(budget.check(), Ok(()));
        let stopped = budget.run(&CancellationToken::new(), |cancel| {
            session.fetch_add(41, Ordering::Relaxed);
            let started = Instant::now();
            while !cancel.is_cancelled() {
                assert!(started.elapsed() < Duration::from_secs(30), "never stopped");
                std::thread::sleep(Duration::from_millis(1));
            }
            cancel.check()
        });
        assert_eq!(
            stopped,
            Err(ArchiveError::LimitExceeded(
                "RAR save archive bytes read".into()
            ))
        );
    }

    /// Work that panics under a read limit, with no deadline to end the
    /// watch, passes the panic on at once: the watch learns that the work is
    /// over while it unwinds, so the scope that waits for it ends.
    #[test]
    fn a_panic_in_limited_work_ends_the_watch_and_passes_on() {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let budget =
                WriteBudget::new("RAR save", &limits(|limits| limits.max_read_bytes = 100));
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                budget.run(&CancellationToken::new(), |_| -> Result<(), ArchiveError> {
                    std::panic::resume_unwind(Box::new("the work failed"))
                })
            }));
            let payload = outcome
                .err()
                .map(|payload| payload.downcast::<&str>().map(|text| *text));
            let _ = sender.send(payload);
        });
        let payload = receiver
            .recv_timeout(Duration::from_secs(10))
            .expect("the run still waits for its watch");
        assert!(
            matches!(payload, Some(Ok("the work failed"))),
            "{payload:?}"
        );
    }

    #[test]
    fn the_callers_cancel_stays_a_cancel_under_a_limit() {
        let cancel = CancellationToken::new();
        let budget = WriteBudget::new(
            "RAR creation",
            &limits(|limits| limits.operation_timeout = Duration::from_secs(3_600)),
        );
        let stopped = budget.run(&cancel, |given| {
            cancel.cancel();
            let started = Instant::now();
            while !given.is_cancelled() {
                assert!(started.elapsed() < Duration::from_secs(30), "never stopped");
                std::thread::sleep(Duration::from_millis(1));
            }
            given.check()
        });
        assert_eq!(stopped, Err(ArchiveError::Cancelled));
    }
}
