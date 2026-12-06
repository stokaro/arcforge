//! How far an open has come, for the progress the user watches while an
//! archive they chose is read.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;

/// How often a sink passes reports on at most, apart from phase changes.
const REPORT_INTERVAL: Duration = Duration::from_millis(100);

/// What an open is doing.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenPhase {
    /// Looking for where the archive starts before it is read, such as a
    /// RAR archive after the program of a self-extracting file: bytes
    /// scanned of those the search reads. Reported only for a search that
    /// reads more than 1 MiB.
    Detecting,
    /// Reading the archive's directory or headers from the file.
    Reading,
    /// Reading each entry's own header and comparing it with the directory.
    Checking,
    /// Reading the entries' headers once more, to notice a change made
    /// while the archive was being read: the directory's bytes hashed
    /// again, then entries.
    Verifying,
    /// Reading the names and building the listing.
    Listing,
    /// Preparing the opened listing for display after the archive is read.
    Preparing,
    /// Copying an archive into a private file before it is opened, such
    /// as an entry opened as an archive of its own: bytes of the copy.
    Copying,
    /// Deriving the key of the password the archive was opened with, to
    /// check it or to read encrypted headers: the derivation's iterations
    /// as steps. It reads nothing.
    Password,
}

/// One progress report of an open. Counts start again at each phase.
///
/// Serialized with these field names; `decoded_bytes` and
/// `total_decoded_bytes` count decoded data apart from the source bytes in
/// `bytes`, and a decoded counter without a total has no percentage.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct OpenProgress {
    pub phase: OpenPhase,
    /// Entries done in this phase.
    pub entries: u64,
    /// The entries the archive records, where it says so before they are read.
    pub total_entries: Option<u64>,
    /// Bytes done in this phase: of the directory read, or how far into the
    /// file the reading has come (compressed bytes of a compressed TAR); in
    /// Copying, the bytes written.
    pub bytes: u64,
    /// The bytes this phase reads in all, where known.
    pub total_bytes: Option<u64>,
    /// Bytes decoded in this phase, never counted in `bytes`: the TAR a
    /// compressed TAR's listing decodes from the source, or in Copying the
    /// data decoded only to reach the entry, such as the members before it
    /// in a solid block or a compressed TAR. 0 where nothing is decoded.
    pub decoded_bytes: u64,
    /// The decoded bytes in all, only where the archive records them before
    /// they are decoded. A gzip stream's decoded size is not known.
    pub total_decoded_bytes: Option<u64>,
    /// Steps done of work that reads nothing, such as the iterations of a
    /// password's key derivation.
    pub steps: u64,
    /// The steps in all, where known.
    pub total_steps: Option<u64>,
    /// The volume of a set being read, from 1; 0 outside a volume set.
    /// `bytes` and `total_bytes` are then of that volume.
    pub volume: u64,
    /// The volumes of the set, where known: those found by name beside the
    /// first volume, while the set has not been read to its end.
    pub total_volumes: Option<u64>,
}

impl OpenProgress {
    /// A report of `entries` done of `total_entries`.
    pub fn entries(phase: OpenPhase, entries: u64, total_entries: Option<u64>) -> Self {
        Self {
            entries,
            total_entries,
            ..Self::new(phase)
        }
    }

    /// A report of `bytes` done of `total_bytes`.
    pub fn bytes(phase: OpenPhase, bytes: u64, total_bytes: Option<u64>) -> Self {
        Self {
            bytes,
            total_bytes,
            ..Self::new(phase)
        }
    }

    /// A report of `steps` done of `total_steps`.
    pub fn steps(phase: OpenPhase, steps: u64, total_steps: Option<u64>) -> Self {
        Self {
            steps,
            total_steps,
            ..Self::new(phase)
        }
    }

    /// This report with `decoded_bytes` decoded of `total_decoded_bytes`.
    pub const fn decoded(self, decoded_bytes: u64, total_decoded_bytes: Option<u64>) -> Self {
        Self {
            decoded_bytes,
            total_decoded_bytes,
            ..self
        }
    }

    /// A report of `phase` with nothing counted yet.
    pub const fn new(phase: OpenPhase) -> Self {
        Self {
            phase,
            entries: 0,
            total_entries: None,
            bytes: 0,
            total_bytes: None,
            decoded_bytes: 0,
            total_decoded_bytes: None,
            steps: 0,
            total_steps: None,
            volume: 0,
            total_volumes: None,
        }
    }

    /// The share of this phase that is done, as a whole percentage below
    /// 100, where the phase counts steps with a known total.
    pub fn steps_percent(&self) -> Option<u64> {
        phase_percent(self.steps, self.total_steps)
    }

    /// The share of the phase's known entry count below 100 percent.
    pub fn entries_percent(&self) -> Option<u64> {
        phase_percent(self.entries, self.total_entries)
    }
}

fn phase_percent(done: u64, total: Option<u64>) -> Option<u64> {
    let total = total.filter(|&total| total != 0)?;
    let percent = u128::from(done.min(total)) * 100 / u128::from(total);
    Some((percent as u64).min(99))
}

type Receiver = dyn Fn(OpenProgress) + Send + Sync;

struct Shared {
    receive: Box<Receiver>,
    last: Mutex<Option<(Instant, OpenPhase)>>,
    /// Every report passes, for tests that must see each one.
    #[cfg(test)]
    every: bool,
}

/// Where an open reports how far it has come. Clones share one receiver,
/// and the default has none. A provider may report after every record: the
/// sink passes a report on at once when the phase changes and otherwise at
/// most every 100 ms. The receiver runs on the thread that reports, which
/// may be a reader a library holds, so it must be quick.
#[derive(Clone, Default)]
pub struct OpenProgressSink(Option<Arc<Shared>>);

impl OpenProgressSink {
    pub fn new(receive: impl Fn(OpenProgress) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(Shared {
            receive: Box::new(receive),
            last: Mutex::new(None),
            #[cfg(test)]
            every: false,
        })))
    }

    /// A sink that passes every report on, so a test sees each one however
    /// quickly they come.
    #[cfg(test)]
    pub(crate) fn every_report(receive: impl Fn(OpenProgress) + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(Shared {
            receive: Box::new(receive),
            last: Mutex::new(None),
            every: true,
        })))
    }

    /// Whether anything receives the reports, so a provider can skip
    /// work that only a report needs.
    pub fn is_active(&self) -> bool {
        self.0.is_some()
    }

    pub fn report(&self, progress: OpenProgress) {
        let Some(shared) = &self.0 else {
            return;
        };
        #[cfg(test)]
        if shared.every {
            (shared.receive)(progress);
            return;
        }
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

    /// Pass `progress` on whatever the interval, for the last report of a
    /// phase.
    pub fn finish(&self, progress: OpenProgress) {
        self.report_now(progress);
    }

    /// Pass `progress` on whatever the interval, before work that reports
    /// nothing for a while, so the counters shown are those it starts from.
    pub fn report_now(&self, progress: OpenProgress) {
        let Some(shared) = &self.0 else {
            return;
        };
        *shared.last.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((Instant::now(), progress.phase));
        (shared.receive)(progress);
    }
}

impl fmt::Debug for OpenProgressSink {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("OpenProgressSink")
            .field(&self.is_active())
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
            OpenProgressSink::new(move |progress| seen.lock().unwrap().push(progress))
        };
        for entries in 0..1000 {
            sink.report(OpenProgress::entries(OpenPhase::Reading, entries, None));
        }
        sink.report(OpenProgress::entries(OpenPhase::Checking, 0, None));
        sink.finish(OpenProgress::entries(OpenPhase::Checking, 7, None));
        let seen = seen.lock().unwrap();
        let reading = seen
            .iter()
            .filter(|progress| progress.phase == OpenPhase::Reading)
            .count();
        // A thousand quick reports arrive as the first one, not each one.
        assert!(reading < 10, "{reading} reports passed on");
        assert_eq!(seen[0].entries, 0);
        assert_eq!(
            seen[seen.len() - 2],
            OpenProgress::entries(OpenPhase::Checking, 0, None)
        );
        assert_eq!(
            seen[seen.len() - 1],
            OpenProgress::entries(OpenPhase::Checking, 7, None)
        );
        assert!(!OpenProgressSink::default().is_active());
    }

    #[test]
    fn decoded_bytes_serialize_apart_from_the_source_bytes() {
        let sample = OpenProgress::bytes(OpenPhase::Reading, 3 << 20, Some(10 << 20))
            .decoded(45 << 20, None);
        let json = serde_json::to_value(sample).unwrap();
        assert_eq!(json["phase"], "reading");
        assert_eq!(json["bytes"], 3 << 20);
        assert_eq!(json["total_bytes"], 10 << 20);
        assert_eq!(json["decoded_bytes"], 45 << 20);
        assert!(json["total_decoded_bytes"].is_null());
        assert_eq!(OpenProgress::new(OpenPhase::Copying).decoded_bytes, 0);
    }
}
