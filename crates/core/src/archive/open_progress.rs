//! How far an open has come, for the progress the user watches while an
//! archive they chose is read.

use std::collections::VecDeque;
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
    /// Reading the directory of a split ZIP across its volumes, to present
    /// them as one file: bytes of the directory. The joined file is then
    /// read as any ZIP.
    Joining,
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

    /// The share of this phase that is done, as a whole percentage, where
    /// the phase's total is known. It stays below 100 until the next phase.
    ///
    /// A phase that counts entries of a known number is measured by them,
    /// otherwise by its bytes. A decoded counter alone gives no share: how
    /// much is decoded to find the entries is not known before the end.
    pub fn percent(&self) -> Option<u64> {
        let (done, total) = match (self.total_steps, self.total_entries) {
            (Some(total), _) => (self.steps, total),
            (None, Some(total)) => (self.entries, total),
            (None, None) => self.byte_share()?,
        };
        if total == 0 {
            return None;
        }
        let percent = u128::from(done.min(total)) * 100 / u128::from(total);
        Some((percent as u64).min(99))
    }

    /// The bytes done and the bytes in all of this phase, where it counts
    /// bytes toward a known end.
    ///
    /// The bytes of a volume set are of one volume, not of the phase. A copy
    /// that first decodes what comes before its entry has both to do, so it
    /// has an end only where the archive records the size of both, or once
    /// the entry itself is being written.
    fn byte_share(&self) -> Option<(u64, u64)> {
        let total = self.total_bytes.filter(|&total| total != 0)?;
        if self.volume != 0 || self.bytes > total {
            return None;
        }
        if self.phase != OpenPhase::Copying || self.decoded_bytes == 0 {
            return Some((self.bytes, total));
        }
        let before = match self.total_decoded_bytes {
            Some(before) => before.max(self.decoded_bytes),
            None if self.bytes != 0 => self.decoded_bytes,
            None => return None,
        };
        Some((
            self.bytes.saturating_add(self.decoded_bytes),
            total.saturating_add(before),
        ))
    }
}

/// The time a phase has to run before an estimate, and the time the recent
/// throughput is measured over.
const ESTIMATE_AFTER: Duration = Duration::from_secs(2);

/// How long an estimate is shown before the next one replaces it.
const ESTIMATE_INTERVAL: Duration = Duration::from_secs(1);

/// The time left of the phase an open is in, from the reports it makes.
///
/// There is an estimate only for a phase that counts bytes toward a known
/// end, after it has run for 2 seconds at a steady throughput: the last 2
/// seconds went between half and twice as fast as the phase so far. Entries
/// take too different times to foretell the rest from, and no estimate
/// covers the phases that follow.
#[derive(Debug, Default)]
pub struct OpenEstimate {
    phase: Option<(OpenPhase, u64)>,
    /// When each report came and the bytes it counted: the first of the
    /// phase, then those since the recent time began.
    first: Option<(Instant, u64)>,
    recent: VecDeque<(Instant, u64)>,
    shown: Option<(Instant, Option<TimeLeft>)>,
}

impl OpenEstimate {
    /// The time left after `sample`, which came at `now`.
    pub fn update(&mut self, sample: &OpenProgress, now: Instant) -> Option<TimeLeft> {
        let Some((done, total)) = sample.byte_share() else {
            *self = Self::default();
            return None;
        };
        let went_back = self.recent.back().is_some_and(|&(_, before)| done < before);
        if self.phase != Some((sample.phase, total)) || went_back {
            *self = Self {
                phase: Some((sample.phase, total)),
                ..Self::default()
            };
        }
        let (started, start) = *self.first.get_or_insert((now, done));
        self.recent.push_back((now, done));
        // Keep the last report from before the recent time, which the
        // throughput is measured from.
        while self
            .recent
            .get(1)
            .is_some_and(|&(at, _)| now.duration_since(at) >= ESTIMATE_AFTER)
        {
            self.recent.pop_front();
        }
        if let Some((at, shown)) = self.shown
            && now.duration_since(at) < ESTIMATE_INTERVAL
        {
            return shown;
        }
        let elapsed = now.duration_since(started);
        if elapsed < ESTIMATE_AFTER {
            return None;
        }
        let (since, from) = self.recent[0];
        let whole = throughput(done - start, elapsed);
        let recent = throughput(done - from, now.duration_since(since));
        let steady = recent > 0.0 && recent >= whole / 2.0 && recent <= whole * 2.0;
        let left = steady.then(|| TimeLeft::after((total - done) as f64 / recent));
        self.shown = Some((now, left));
        left
    }
}

fn throughput(bytes: u64, time: Duration) -> f64 {
    let seconds = time.as_secs_f64();
    if seconds == 0.0 {
        return 0.0;
    }
    bytes as f64 / seconds
}

/// An estimate of the time left, as precise as an estimate can be: to 5
/// seconds within a minute, then to whole minutes, then to whole hours.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimeLeft {
    /// The estimate, rounded up to whole seconds.
    seconds: u64,
}

impl TimeLeft {
    fn after(seconds: f64) -> Self {
        Self {
            // A cast of a value over the range gives the largest number.
            seconds: seconds.ceil() as u64,
        }
    }
}

impl fmt::Display for TimeLeft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        const MINUTE: u64 = 60;
        const HOUR: u64 = 60 * MINUTE;
        match self.seconds {
            0..=5 => formatter.write_str("a few seconds left"),
            seconds @ 6..=55 => write!(formatter, "about {} seconds left", seconds.div_ceil(5) * 5),
            56..90 => formatter.write_str("about a minute left"),
            seconds if seconds < HOUR - MINUTE / 2 => write!(
                formatter,
                "about {} minutes left",
                (seconds + MINUTE / 2) / MINUTE
            ),
            seconds if seconds < HOUR + HOUR / 2 => formatter.write_str("about an hour left"),
            seconds => write!(
                formatter,
                "about {} hours left",
                seconds.saturating_add(HOUR / 2) / HOUR
            ),
        }
    }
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

    const MIB: u64 = 1 << 20;

    #[test]
    fn a_percentage_needs_a_known_total_and_stays_below_100() {
        let bytes = |done, total| OpenProgress::bytes(OpenPhase::Reading, done, total);
        assert_eq!(bytes(3 * MIB, Some(10 * MIB)).percent(), Some(30));
        assert_eq!(bytes(10 * MIB, Some(10 * MIB)).percent(), Some(99));
        assert_eq!(bytes(0, Some(10 * MIB)).percent(), Some(0));
        assert_eq!(bytes(3 * MIB, None).percent(), None);
        assert_eq!(bytes(0, Some(0)).percent(), None);
        // A file that grew has more than it was said to have.
        assert_eq!(bytes(11 * MIB, Some(10 * MIB)).percent(), None);
        assert_eq!(bytes(u64::MAX - 1, Some(u64::MAX)).percent(), Some(99));

        let entries = |done, total| OpenProgress::entries(OpenPhase::Checking, done, total);
        assert_eq!(entries(5, Some(10)).percent(), Some(50));
        assert_eq!(entries(5, None).percent(), None);
        assert_eq!(entries(0, Some(0)).percent(), None);
        // Entries of a known number measure the phase, not the bytes.
        let both = OpenProgress {
            entries: 1,
            total_entries: Some(4),
            ..bytes(3 * MIB, Some(10 * MIB))
        };
        assert_eq!(both.percent(), Some(25));
        assert_eq!(
            OpenProgress::steps(OpenPhase::Password, 9, Some(9)).percent(),
            Some(99)
        );
        // The bytes of one volume are no share of the set.
        let volume = OpenProgress {
            volume: 2,
            total_volumes: Some(5),
            ..bytes(3 * MIB, Some(10 * MIB))
        };
        assert_eq!(volume.percent(), None);
    }

    #[test]
    fn a_copy_counts_what_it_decodes_first_only_where_that_total_is_known() {
        let copying = OpenProgress::bytes(OpenPhase::Copying, 0, Some(100 * MIB));
        assert_eq!(copying.percent(), Some(0));
        assert_eq!(copying.decoded(150 * MIB, None).percent(), None);
        assert_eq!(
            copying.decoded(150 * MIB, Some(300 * MIB)).percent(),
            Some(37)
        );
        // The entry is being written, so what comes before it is done.
        let writing = OpenProgress::bytes(OpenPhase::Copying, 50 * MIB, Some(100 * MIB));
        assert_eq!(writing.decoded(100 * MIB, None).percent(), Some(75));
        assert_eq!(
            writing.decoded(100 * MIB, Some(100 * MIB)).percent(),
            Some(75)
        );
        // A listing is measured by the file's bytes, whatever they decode to.
        let listing = OpenProgress::bytes(OpenPhase::Reading, 3 * MIB, Some(10 * MIB));
        assert_eq!(listing.decoded(45 * MIB, None).percent(), Some(30));
    }

    /// The estimates of reports every 100 ms, each of which is `step(index)`
    /// bytes further.
    fn estimates(
        estimate: &mut OpenEstimate,
        start: Instant,
        total: u64,
        step: impl Fn(u64) -> u64,
        reports: std::ops::Range<u64>,
    ) -> Vec<Option<String>> {
        let mut done = (0..reports.start).map(&step).sum::<u64>();
        reports
            .map(|index| {
                let sample = OpenProgress::bytes(OpenPhase::Reading, done, Some(total));
                done += step(index);
                estimate
                    .update(&sample, start + Duration::from_millis(index * 100))
                    .map(|left| left.to_string())
            })
            .collect()
    }

    #[test]
    fn an_estimate_waits_for_two_seconds_of_steady_throughput() {
        let start = Instant::now();
        let mut estimate = OpenEstimate::default();
        // 1 MiB every 100 ms of 620 MiB: 60 seconds are left after 2.
        let seen = estimates(&mut estimate, start, 620 * MIB, |_| MIB, 0..40);
        assert!(seen[..20].iter().all(Option::is_none), "{seen:?}");
        assert_eq!(seen[20].as_deref(), Some("about a minute left"));
        // It stays for a second, however many reports come.
        assert!(
            seen[20..30].iter().all(|left| *left == seen[20]),
            "{seen:?}"
        );

        // The throughput falls to a tenth: the recent seconds no longer say
        // what the phase so far says, so there is no estimate until they
        // agree.
        let slower = |index: u64| if index < 40 { MIB } else { MIB / 10 };
        let seen = estimates(&mut estimate, start, 620 * MIB, slower, 40..70);
        assert_eq!(seen[29], None, "{seen:?}");

        // The next phase starts over.
        let next = OpenProgress::bytes(OpenPhase::Verifying, 0, Some(620 * MIB));
        assert_eq!(
            estimate.update(&next, start + Duration::from_secs(30)),
            None
        );
        // So does a count that went back, as in another open.
        let seen = estimates(&mut estimate, start, 620 * MIB, |_| MIB, 0..25);
        assert!(seen[..20].iter().all(Option::is_none), "{seen:?}");
        assert!(seen[20].is_some());
    }

    #[test]
    fn there_is_no_estimate_without_bytes_toward_a_known_end() {
        let start = Instant::now();
        let without = |sample: &dyn Fn(u64) -> OpenProgress| {
            let mut estimate = OpenEstimate::default();
            (0..100).all(|index| {
                estimate
                    .update(&sample(index), start + Duration::from_millis(index * 100))
                    .is_none()
            })
        };
        assert!(without(&|index| OpenProgress::entries(
            OpenPhase::Checking,
            index,
            Some(1000)
        )));
        assert!(without(&|index| OpenProgress::bytes(
            OpenPhase::Reading,
            index * MIB,
            None
        )));
        // What a copy decodes first has no known end here.
        assert!(without(&|index| {
            OpenProgress::bytes(OpenPhase::Copying, 0, Some(1000 * MIB))
                .decoded((index + 1) * MIB, None)
        }));
        // A read that stands still.
        assert!(without(&|_| OpenProgress::bytes(
            OpenPhase::Reading,
            MIB,
            Some(1000 * MIB)
        )));
    }

    #[test]
    fn the_time_left_is_as_coarse_as_an_estimate() {
        let text = |seconds: f64| TimeLeft::after(seconds).to_string();
        for (seconds, expected) in [
            (0.0, "a few seconds left"),
            (4.2, "a few seconds left"),
            (5.1, "about 10 seconds left"),
            (41.0, "about 45 seconds left"),
            (55.0, "about 55 seconds left"),
            (56.0, "about a minute left"),
            (89.0, "about a minute left"),
            (90.0, "about 2 minutes left"),
            (149.0, "about 2 minutes left"),
            (150.0, "about 3 minutes left"),
            (3_569.0, "about 59 minutes left"),
            (3_570.0, "about an hour left"),
            (5_399.0, "about an hour left"),
            (5_400.0, "about 2 hours left"),
            (36_000.0, "about 10 hours left"),
        ] {
            assert_eq!(text(seconds), expected, "{seconds}");
        }
        assert!(text(f64::INFINITY).ends_with(" hours left"));
    }
}
