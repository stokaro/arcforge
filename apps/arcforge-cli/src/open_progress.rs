//! Progress of opening an archive, on stderr when it is a terminal.

use std::io::{self, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use arcforge_core::archive::{OpenEstimate, OpenPhase, OpenProgress, OpenProgressSink};

use crate::cli::style;

/// An open that ends within this time shows no progress line.
const QUIET_START: Duration = Duration::from_millis(300);

/// One progress line on stderr, rewritten in place, while an archive opens.
/// Without a terminal on stderr, as in a script or a pipe, nothing is shown.
pub(crate) struct TerminalProgress {
    sink: OpenProgressSink,
    /// How many characters the line shown has, 0 when none is.
    shown: Arc<AtomicUsize>,
}

impl TerminalProgress {
    pub(crate) fn new() -> Self {
        let shown = Arc::new(AtomicUsize::new(0));
        if !style::shows_progress() {
            return Self {
                sink: OpenProgressSink::default(),
                shown,
            };
        }
        let started = Instant::now();
        let sink = {
            let shown = Arc::clone(&shown);
            let estimate = Mutex::new(OpenEstimate::default());
            OpenProgressSink::new(move |sample| {
                let left = estimate
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .update(&sample, Instant::now());
                if started.elapsed() < QUIET_START {
                    return;
                }
                let mut line = status(&sample);
                if let Some(left) = left {
                    line = format!("{line} · {left}");
                }
                let (line, width) = rewrite(shown.load(Ordering::Relaxed), &line);
                let mut stderr = io::stderr().lock();
                let _ = stderr.write_all(line.as_bytes());
                let _ = stderr.flush();
                shown.store(width, Ordering::Relaxed);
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
        let width = self.shown.swap(0, Ordering::Relaxed);
        if width != 0 {
            let mut stderr = io::stderr().lock();
            let _ = stderr.write_all(erase(width).as_bytes());
            let _ = stderr.flush();
        }
    }
}

/// What rewrites a line of `previous` characters with `text`, and the new
/// line's width. Only a carriage return and spaces: a Windows console
/// that does not process escape sequences prints them as text, and turning
/// that processing on would take a Win32 call in a crate without unsafe
/// code.
pub(crate) fn rewrite(previous: usize, text: &str) -> (String, usize) {
    let width = text.chars().count();
    let padding = previous.saturating_sub(width);
    (format!("\r{text}{:padding$}", ""), width)
}

/// What blanks a line of `width` characters and returns to its start.
pub(crate) fn erase(width: usize) -> String {
    format!("\r{:width$}\r", "")
}

impl Drop for TerminalProgress {
    fn drop(&mut self) {
        self.clear();
    }
}

fn status(sample: &OpenProgress) -> String {
    let line = phase_status(sample);
    if sample.decoded_bytes == 0 {
        return line;
    }
    // Decoded bytes are shown apart from the file's bytes, which a
    // percentage is of: their total is rarely known before the end.
    let decoded = of_total(sample.decoded_bytes, sample.total_decoded_bytes);
    match sample.phase {
        OpenPhase::Copying => format!("{line} · {decoded} decoded to reach it"),
        _ => format!("{line} · {decoded} decoded"),
    }
}

fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

/// `done` of `total`, or `done` alone when the total is not known.
fn of_total(done: u64, total: Option<u64>) -> String {
    match total {
        Some(total) if total != 0 && done <= total => format!("{} of {}", mib(done), mib(total)),
        _ => mib(done),
    }
}

/// The phase and its counters, with the share of the phase that is done
/// where its total is known.
fn phase_status(sample: &OpenProgress) -> String {
    let percent = sample
        .percent()
        .map(|percent| format!(" ({percent}%)"))
        .unwrap_or_default();
    let entries = match sample.total_entries {
        Some(total) => format!("{} of {total} entries{percent}", sample.entries),
        None => format!("{} entries", sample.entries),
    };
    let bytes = format!("{}{percent}", of_total(sample.bytes, sample.total_bytes));
    match sample.phase {
        OpenPhase::Detecting => format!("Looking for the archive… {bytes}"),
        OpenPhase::Joining => format!("Joining the volumes… {bytes}"),
        OpenPhase::Reading if sample.volume != 0 => match sample.total_volumes {
            Some(total) => format!(
                "Reading archive metadata… volume {} of {total} · {bytes}",
                sample.volume
            ),
            None => format!(
                "Reading archive metadata… volume {} · {bytes}",
                sample.volume
            ),
        },
        OpenPhase::Reading => match (sample.total_entries, sample.entries) {
            (Some(_), _) => format!("Reading entries… {entries}"),
            (None, 0) => format!("Reading archive metadata… {bytes}"),
            (None, _) => format!("Reading archive metadata… {entries} · {bytes}"),
        },
        OpenPhase::Checking => format!("Checking entry headers… {entries}"),
        OpenPhase::Verifying if sample.total_entries.is_none() => {
            format!("Verifying archive metadata… {bytes}")
        }
        OpenPhase::Verifying => format!("Verifying entry headers… {entries}"),
        OpenPhase::Listing => format!("Reading names… {entries}"),
        OpenPhase::Preparing if sample.total_entries == Some(sample.entries) => {
            match sample.total_steps.and(sample.percent()) {
                Some(percent) => format!("Finalizing the list… {percent}%"),
                None => "Finalizing the list…".into(),
            }
        }
        OpenPhase::Preparing => format!("Preparing the list… {entries}"),
        OpenPhase::Copying => format!("Copying the archive to a private file… {bytes}"),
        OpenPhase::Password => match sample.percent() {
            Some(percent) => format!("Checking the password… {percent}%"),
            None => "Checking the password…".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_rewritten_without_escape_sequences() {
        let (first, width) = rewrite(0, "Reading names… 10 of 20 entries");
        assert_eq!(first, "\rReading names… 10 of 20 entries");
        assert_eq!(width, 31);
        // A shorter line pads over what is left of the longer one.
        let (second, width) = rewrite(width, "Reading names… 9");
        assert_eq!(second, format!("\rReading names… 9{}", " ".repeat(15)));
        assert_eq!(width, 16);
        assert_eq!(erase(width), format!("\r{}\r", " ".repeat(16)));
        assert!(!first.contains('\x1b') && !second.contains('\x1b') && !erase(3).contains('\x1b'));
    }

    #[test]
    fn status_names_the_phase_and_how_far_it_is() {
        assert_eq!(
            status(&OpenProgress::bytes(
                OpenPhase::Reading,
                1024 * 1024,
                Some(4 * 1024 * 1024)
            )),
            "Reading archive metadata… 1.0 MiB of 4.0 MiB (25%)"
        );
        assert_eq!(
            status(&OpenProgress {
                bytes: 512,
                total_bytes: Some(4096),
                ..OpenProgress::entries(OpenPhase::Reading, 0, Some(10))
            }),
            "Reading entries… 0 of 10 entries (0%)"
        );
        assert_eq!(
            status(&OpenProgress::entries(OpenPhase::Checking, 5, Some(10))),
            "Checking entry headers… 5 of 10 entries (50%)"
        );
        assert_eq!(
            status(&OpenProgress {
                entries: 3,
                ..OpenProgress::bytes(OpenPhase::Reading, 0, Some(1024 * 1024))
            }),
            "Reading archive metadata… 3 entries · 0.0 MiB of 1.0 MiB (0%)"
        );
        let copying = status(&OpenProgress::bytes(
            OpenPhase::Copying,
            2 * 1024 * 1024,
            Some(8 * 1024 * 1024),
        ));
        assert_eq!(
            copying,
            "Copying the archive to a private file… 2.0 MiB of 8.0 MiB (25%)"
        );
        // The copy's line is rewritten like the others: the inner archive's
        // shorter listing line that follows pads over it, without escapes.
        let (line, width) = rewrite(0, &copying);
        let (next, _) = rewrite(width, "Reading names… 1");
        assert!(!line.contains('\x1b') && !next.contains('\x1b'));
        assert_eq!(next.chars().count(), 1 + width);
        // A key derivation counts steps; its percentage stays below 100
        // until the next phase.
        assert_eq!(
            status(&OpenProgress::steps(
                OpenPhase::Password,
                1 << 17,
                Some(1 << 18)
            )),
            "Checking the password… 50%"
        );
        assert_eq!(
            status(&OpenProgress::steps(
                OpenPhase::Password,
                1 << 18,
                Some(1 << 18)
            )),
            "Checking the password… 99%"
        );
    }

    #[test]
    fn preparation_shows_a_percentage_only_while_a_known_count_advances() {
        let preparing =
            |done, total| status(&OpenProgress::entries(OpenPhase::Preparing, done, total));
        assert_eq!(
            preparing(5, Some(10)),
            "Preparing the list… 5 of 10 entries (50%)"
        );
        assert_eq!(preparing(5, None), "Preparing the list… 5 entries");
        assert_eq!(preparing(10, Some(10)), "Finalizing the list…");
    }

    #[test]
    fn status_names_the_search_the_volume_and_the_second_hash() {
        assert_eq!(
            status(&OpenProgress::bytes(
                OpenPhase::Detecting,
                2 * 1024 * 1024,
                Some(8 * 1024 * 1024)
            )),
            "Looking for the archive… 2.0 MiB of 8.0 MiB (25%)"
        );
        let volume = OpenProgress {
            volume: 3,
            total_volumes: Some(80),
            ..OpenProgress::bytes(OpenPhase::Reading, 512 * 1024, Some(1024 * 1024))
        };
        assert_eq!(
            status(&volume),
            "Reading archive metadata… volume 3 of 80 · 0.5 MiB of 1.0 MiB"
        );
        assert_eq!(
            status(&OpenProgress {
                total_volumes: None,
                ..volume
            }),
            "Reading archive metadata… volume 3 · 0.5 MiB of 1.0 MiB"
        );
        assert_eq!(
            status(&OpenProgress::bytes(
                OpenPhase::Verifying,
                1024 * 1024,
                Some(4 * 1024 * 1024)
            )),
            "Verifying archive metadata… 1.0 MiB of 4.0 MiB (25%)"
        );
        assert_eq!(
            status(&OpenProgress::entries(OpenPhase::Verifying, 5, Some(10))),
            "Verifying entry headers… 5 of 10 entries (50%)"
        );
    }

    #[test]
    fn status_shows_decoded_bytes_apart_from_the_files_bytes() {
        // A compressed TAR's listing: the file's compressed bytes against
        // its length, and the TAR decoded from them, whose size is not
        // known.
        let listing = OpenProgress {
            entries: 1200,
            ..OpenProgress::bytes(OpenPhase::Reading, 3 * 1024 * 1024, Some(10 * 1024 * 1024))
        }
        .decoded(45 * 1024 * 1024, None);
        assert_eq!(
            status(&listing),
            "Reading archive metadata… 1200 entries · 3.0 MiB of 10.0 MiB (30%) · 45.0 MiB decoded"
        );
        // An entry of a solid archive opened as an archive: nothing of it
        // is written yet while the members before it are decoded.
        let copying = OpenProgress::bytes(OpenPhase::Copying, 0, Some(12 * 1024 * 1024))
            .decoded(180 * 1024 * 1024, None);
        assert_eq!(
            status(&copying),
            "Copying the archive to a private file… 0.0 MiB of 12.0 MiB · 180.0 MiB decoded to reach it"
        );
        // With a total the archive records, the decoded bytes are of it, and
        // the share is of what is decoded and what is written.
        let known = copying.decoded(180 * 1024 * 1024, Some(256 * 1024 * 1024));
        let line = status(&known);
        assert_eq!(
            line,
            "Copying the archive to a private file… 0.0 MiB of 12.0 MiB (67%) · 180.0 MiB of 256.0 MiB decoded to reach it"
        );
        // Nothing decoded, nothing said.
        assert_eq!(
            status(&OpenProgress::bytes(
                OpenPhase::Copying,
                0,
                Some(1024 * 1024)
            )),
            "Copying the archive to a private file… 0.0 MiB of 1.0 MiB (0%)"
        );
    }
}
