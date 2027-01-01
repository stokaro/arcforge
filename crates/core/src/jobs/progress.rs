//! Progress that says only what was measured.
//!
//! A job reports how many bytes it has done, the total when it is known,
//! the entry it works on and whether it reads one solid stream. The meter
//! turns that into a view: the fraction only with a known total, the
//! throughput only over a measured window, and a time left only when the
//! total is known, the job is not inside a solid stream, it has run long
//! enough, and its speed has held steady. A solid stream gives no estimate,
//! because the bytes of its entries do not come at an even rate: a short
//! entry may wait behind a long one that the stream decodes first.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Most characters of the current entry's name that a view keeps.
const MAX_ENTRY_CHARS: usize = 512;
/// The window of the throughput.
const WINDOW: Duration = Duration::from_secs(5);
/// The shortest span that gives a throughput.
const MIN_SPAN: Duration = Duration::from_secs(1);
/// How long a job runs before it gets a time left.
const SETTLE: Duration = Duration::from_secs(5);
/// Most samples the window keeps.
const MAX_SAMPLES: usize = 128;
/// How far the speeds of the parts of the window may lie apart, as a share
/// of their mean, for an estimate.
const STEADY: f64 = 0.5;

/// One report of a job.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProgressSample {
    /// What the job is doing, such as "Extracting" or "Checking".
    pub phase: String,
    pub done: u64,
    pub total: Option<u64>,
    pub entry: Option<String>,
    /// Whether the job reads one solid stream.
    pub solid: bool,
}

/// What the window shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressView {
    pub phase: String,
    pub done: u64,
    pub total: Option<u64>,
    /// `done / total`, with a known total only.
    pub fraction: Option<f64>,
    pub entry: Option<String>,
    /// Bytes a second, over the last few seconds.
    pub throughput: Option<u64>,
    pub remaining: Option<Duration>,
    pub elapsed: Duration,
}

/// The samples of one job.
#[derive(Clone, Debug)]
pub struct ProgressMeter {
    started: Instant,
    /// When the current phase began.
    phase_started: Instant,
    last: ProgressSample,
    window: VecDeque<(Instant, u64)>,
}

impl ProgressMeter {
    pub fn new(now: Instant) -> Self {
        Self {
            started: now,
            phase_started: now,
            last: ProgressSample::default(),
            window: VecDeque::new(),
        }
    }

    pub fn record(&mut self, now: Instant, mut sample: ProgressSample) {
        // Another phase, or a count that went back, measures something else.
        if sample.phase != self.last.phase || sample.done < self.last.done {
            self.window.clear();
            self.phase_started = now;
        }
        if let Some(entry) = &mut sample.entry
            && let Some((end, _)) = entry.char_indices().nth(MAX_ENTRY_CHARS)
        {
            entry.truncate(end);
            entry.push('…');
        }
        // While Activity is visible on the Mac we can poll faster than
        // 128 times a second. Keep the first point and the newest one per
        // tenth of a second so a burst cannot evict the measured interval.
        #[cfg(target_os = "macos")]
        if self.window.len() > 1
            && let Some(&(last, _)) = self.window.back()
            && last.duration_since(self.phase_started).as_millis() / 100
                == now.duration_since(self.phase_started).as_millis() / 100
        {
            self.window.pop_back();
        }
        self.window.push_back((now, sample.done));
        while self.window.len() > MAX_SAMPLES
            || self
                .window
                .front()
                .is_some_and(|(at, _)| now.duration_since(*at) > WINDOW && self.window.len() > 2)
        {
            self.window.pop_front();
        }
        self.last = sample;
    }

    pub fn view(&self, now: Instant) -> ProgressView {
        let sample = &self.last;
        let fraction = sample
            .total
            .filter(|total| *total > 0)
            .map(|total| (sample.done.min(total) as f64) / total as f64);
        let throughput = self.throughput();
        let remaining = self.remaining(now, throughput);
        ProgressView {
            phase: sample.phase.clone(),
            done: sample.done,
            total: sample.total,
            fraction,
            entry: sample.entry.clone(),
            throughput: throughput.map(|rate| rate.round() as u64),
            remaining,
            elapsed: now.duration_since(self.started),
        }
    }

    fn throughput(&self) -> Option<f64> {
        let (first, last) = (self.window.front()?, self.window.back()?);
        let span = last.0.duration_since(first.0);
        (span >= MIN_SPAN).then(|| (last.1 - first.1) as f64 / span.as_secs_f64())
    }

    fn remaining(&self, now: Instant, throughput: Option<f64>) -> Option<Duration> {
        let sample = &self.last;
        let total = sample.total?;
        let rate = throughput.filter(|rate| *rate > 0.0)?;
        if sample.solid
            || sample.done >= total
            || now.duration_since(self.phase_started) < SETTLE
            || !self.steady()
        {
            return None;
        }
        Some(Duration::from_secs_f64((total - sample.done) as f64 / rate))
    }

    /// Whether the speeds of the window's halves are close.
    fn steady(&self) -> bool {
        let samples: Vec<_> = self.window.iter().collect();
        if samples.len() < 3 {
            return false;
        }
        let middle = samples.len() / 2;
        let rate = |from: &(Instant, u64), to: &(Instant, u64)| {
            let span = to.0.duration_since(from.0).as_secs_f64();
            (span > 0.0).then(|| (to.1 - from.1) as f64 / span)
        };
        let (Some(first), Some(second)) = (
            rate(samples[0], samples[middle]),
            rate(samples[middle], samples[samples.len() - 1]),
        ) else {
            return false;
        };
        let mean = (first + second) / 2.0;
        mean > 0.0 && (first - second).abs() / mean <= STEADY
    }
}
