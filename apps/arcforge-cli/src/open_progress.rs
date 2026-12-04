//! Progress of opening an archive, on stderr when it is a terminal.

use std::io::{self, IsTerminal, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use arcforge_core::archive::{OpenPhase, OpenProgress, OpenProgressSink};

/// An open that ends within this time shows no progress line.
const QUIET_START: Duration = Duration::from_millis(300);

/// One progress line on stderr, rewritten in place, while an archive opens.
/// Without a terminal on stderr, as in a script or a pipe, nothing is shown.
pub(crate) struct TerminalProgress {
    sink: OpenProgressSink,
    shown: Arc<AtomicBool>,
}

impl TerminalProgress {
    pub(crate) fn new() -> Self {
        let shown = Arc::new(AtomicBool::new(false));
        if !io::stderr().is_terminal() {
            return Self {
                sink: OpenProgressSink::default(),
                shown,
            };
        }
        let started = Instant::now();
        let sink = {
            let shown = Arc::clone(&shown);
            OpenProgressSink::new(move |sample| {
                if started.elapsed() < QUIET_START {
                    return;
                }
                let mut stderr = io::stderr().lock();
                // Return to the start of the line and erase it.
                let _ = write!(stderr, "\r\x1b[2K{}", status(&sample));
                let _ = stderr.flush();
                shown.store(true, Ordering::Relaxed);
            })
        };
        Self { sink, shown }
    }

    pub(crate) fn sink(&self) -> &OpenProgressSink {
        &self.sink
    }

    /// Erase the progress line, if one is shown, so that what follows
    /// starts on a clean line.
    pub(crate) fn clear(&self) {
        if self.shown.swap(false, Ordering::Relaxed) {
            let mut stderr = io::stderr().lock();
            let _ = write!(stderr, "\r\x1b[2K");
            let _ = stderr.flush();
        }
    }
}

impl Drop for TerminalProgress {
    fn drop(&mut self) {
        self.clear();
    }
}

fn status(sample: &OpenProgress) -> String {
    let entries = match sample.total_entries {
        Some(total) => format!("{} of {total} entries", sample.entries),
        None => format!("{} entries", sample.entries),
    };
    let mib = |bytes: u64| format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0));
    let bytes = match sample.total_bytes {
        Some(total) if total != 0 && sample.bytes <= total => {
            format!("{} of {}", mib(sample.bytes), mib(total))
        }
        _ => mib(sample.bytes),
    };
    match sample.phase {
        OpenPhase::Reading => match (sample.total_entries, sample.entries) {
            (Some(_), _) => format!("Reading archive metadata… {entries}"),
            (None, 0) => format!("Reading archive metadata… {bytes}"),
            (None, _) => format!("Reading archive metadata… {entries} · {bytes}"),
        },
        OpenPhase::Checking => format!("Checking entry headers… {entries}"),
        OpenPhase::Verifying => format!("Verifying entry headers… {entries}"),
        OpenPhase::Listing => format!("Reading names… {entries}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_names_the_phase_and_how_far_it_is() {
        assert_eq!(
            status(&OpenProgress::bytes(
                OpenPhase::Reading,
                1024 * 1024,
                Some(4 * 1024 * 1024)
            )),
            "Reading archive metadata… 1.0 MiB of 4.0 MiB"
        );
        assert_eq!(
            status(&OpenProgress {
                bytes: 512,
                total_bytes: Some(4096),
                ..OpenProgress::entries(OpenPhase::Reading, 0, Some(10))
            }),
            "Reading archive metadata… 0 of 10 entries"
        );
        assert_eq!(
            status(&OpenProgress::entries(OpenPhase::Checking, 5, Some(10))),
            "Checking entry headers… 5 of 10 entries"
        );
        assert_eq!(
            status(&OpenProgress {
                entries: 3,
                ..OpenProgress::bytes(OpenPhase::Reading, 0, Some(1024 * 1024))
            }),
            "Reading archive metadata… 3 entries · 0.0 MiB of 1.0 MiB"
        );
    }
}
