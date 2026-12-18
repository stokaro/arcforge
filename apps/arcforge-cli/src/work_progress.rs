//! Progress of user-started work over an opened archive (a filename
//! review, a UTF-8 conversion check, a listing export, a cleanup review, a
//! test, a hash or a save), and of a new archive, a split or a join, on
//! stderr when it is a terminal.

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use arcforge_core::archive::{WorkPhase, WorkProgress, WorkProgressSink};

use crate::cli::style;
use crate::open_progress::{erase, rewrite};

/// Work that ends within this time shows no progress line.
const QUIET_START: Duration = Duration::from_millis(300);

/// One progress line on stderr, rewritten in place like the open's line,
/// without escape sequences. Without a terminal on stderr, as in a script
/// or a pipe, nothing is shown.
pub(crate) struct WorkLine {
    sink: WorkProgressSink,
    /// How many characters the line shown has, 0 when none is.
    shown: Arc<AtomicUsize>,
}

impl WorkLine {
    /// A line for the work `action` names, as in "Exporting the listing".
    pub(crate) fn new(action: &'static str) -> Self {
        Self::counting(action, "entries")
    }

    /// A line for work that counts `unit`, as a split counts "parts".
    pub(crate) fn counting(action: &'static str, unit: &'static str) -> Self {
        let shown = Arc::new(AtomicUsize::new(0));
        if !style::shows_progress() {
            return Self {
                sink: WorkProgressSink::default(),
                shown,
            };
        }
        let started = Instant::now();
        let sink = {
            let shown = Arc::clone(&shown);
            WorkProgressSink::new(move |sample| {
                if started.elapsed() < QUIET_START {
                    return;
                }
                let (line, width) = rewrite(
                    shown.load(Ordering::Relaxed),
                    &status(action, unit, &sample),
                );
                let mut stderr = io::stderr().lock();
                let _ = stderr.write_all(line.as_bytes());
                let _ = stderr.flush();
                shown.store(width, Ordering::Relaxed);
            })
        };
        Self { sink, shown }
    }

    pub(crate) fn sink(&self) -> &WorkProgressSink {
        &self.sink
    }

    /// Erase the progress line, if one is shown.
    pub(crate) fn clear(&self) {
        let width = self.shown.swap(0, Ordering::Relaxed);
        if width != 0 {
            let mut stderr = io::stderr().lock();
            let _ = stderr.write_all(erase(width).as_bytes());
            let _ = stderr.flush();
        }
    }
}

impl Drop for WorkLine {
    fn drop(&mut self) {
        self.clear();
    }
}

/// The line shown for `sample` of the work `action` names.
#[cfg(test)]
pub(crate) fn status_line(action: &str, unit: &str, sample: &WorkProgress) -> String {
    status(action, unit, sample)
}

fn status(action: &str, unit: &str, sample: &WorkProgress) -> String {
    let (done, total) = (sample.done, sample.total);
    match sample.phase {
        WorkPhase::Verifying => format!("{action}… verifying entry headers"),
        WorkPhase::Entries if sample.bytes == 0 => format!("{action}… {done} of {total} {unit}"),
        WorkPhase::Entries => format!(
            "{action}… {done} of {total} {unit}, {:.1} MiB",
            sample.bytes as f64 / (1024.0 * 1024.0)
        ),
        WorkPhase::Checking => format!("{action}… checking {done} of {total} {unit}"),
        // A writer that reports its bytes only at the end shows none.
        WorkPhase::Writing if sample.bytes == 0 => {
            format!("{action}… writing {done} of {total} {unit}")
        }
        WorkPhase::Writing => format!(
            "{action}… writing {done} of {total} {unit}, {:.1} MiB",
            sample.bytes as f64 / (1024.0 * 1024.0)
        ),
        WorkPhase::CheckingWritten => {
            format!("{action}… verifying {done} of {total} written {unit}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_names_the_work_and_how_far_it_is() {
        assert_eq!(
            status(
                "Exporting the listing",
                "entries",
                &WorkProgress::entries(5, 10)
            ),
            "Exporting the listing… 5 of 10 entries"
        );
        assert_eq!(
            status(
                "Testing the archive",
                "entries",
                &WorkProgress::step(WorkPhase::Entries, 2, 10, 3 * 1024 * 1024)
            ),
            "Testing the archive… 2 of 10 entries, 3.0 MiB"
        );
        assert_eq!(
            status("Checking filenames", "entries", &WorkProgress::verifying()),
            "Checking filenames… verifying entry headers"
        );
        assert_eq!(
            status(
                "Saving the archive",
                "entries",
                &WorkProgress::step(WorkPhase::Writing, 3, 10, 5 * 1024 * 1024 / 2)
            ),
            "Saving the archive… writing 3 of 10 entries, 2.5 MiB"
        );
        assert_eq!(
            status(
                "Saving the archive",
                "entries",
                &WorkProgress::step(WorkPhase::Writing, 3, 10, 0)
            ),
            "Saving the archive… writing 3 of 10 entries"
        );
        assert_eq!(
            status(
                "Saving the archive",
                "entries",
                &WorkProgress::step(WorkPhase::CheckingWritten, 9, 10, 0)
            ),
            "Saving the archive… verifying 9 of 10 written entries"
        );
        // A split counts its parts.
        assert_eq!(
            status(
                "Splitting the file",
                "parts",
                &WorkProgress::step(WorkPhase::Writing, 2, 7, 3 * 1024 * 1024)
            ),
            "Splitting the file… writing 2 of 7 parts, 3.0 MiB"
        );
    }
}
