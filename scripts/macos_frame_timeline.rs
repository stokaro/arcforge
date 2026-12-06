// Compiled only in an isolated diagnostic build. Record timings in memory
// during the gesture and write them after AppKit exits normally.
use std::cell::RefCell;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const LIMIT: usize = 32_768;

struct Entry {
    label: &'static str,
    start_ns: u64,
    end_ns: u64,
    widths: Option<[f32; 2]>,
}

struct Trace {
    directory: PathBuf,
    clock: Instant,
    unix_ns: u64,
    clock_bracket_ns: u64,
    entries: Vec<Entry>,
    discarded: usize,
}

thread_local! {
    static TRACE: RefCell<Option<Trace>> = RefCell::new(Trace::open());
}

impl Trace {
    fn open() -> Option<Self> {
        let directory = PathBuf::from(std::env::var_os("ARCFORGE_PROBE_FRAME_DIRECTORY")?);
        if !directory.is_dir() {
            return None;
        }
        let (clock, unix_ns, clock_bracket_ns) = Self::clock_sample()?;
        Some(Self {
            directory,
            clock,
            unix_ns,
            clock_bracket_ns,
            entries: Vec::with_capacity(LIMIT),
            discarded: 0,
        })
    }

    fn clock_sample() -> Option<(Instant, u64, u64)> {
        (0..12)
            .filter_map(|_| {
                let before = Instant::now();
                let unix_ns = u64::try_from(
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .ok()?
                        .as_nanos(),
                )
                .ok()?;
                let elapsed = before.elapsed();
                Some((
                    before + elapsed / 2,
                    unix_ns,
                    u64::try_from(elapsed.as_nanos()).ok()?,
                ))
            })
            .min_by_key(|sample| sample.2)
    }

    fn timestamp(&self) -> u64 {
        self.unix_ns + self.clock.elapsed().as_nanos() as u64
    }

    fn record(&mut self, label: &'static str, start_ns: u64, widths: Option<[f32; 2]>) {
        if self.entries.len() >= LIMIT {
            self.discarded += 1;
            return;
        }
        self.entries.push(Entry {
            label,
            start_ns,
            end_ns: self.timestamp(),
            widths,
        });
    }

    fn write(&self, component: &str) -> std::io::Result<()> {
        let mut file = BufWriter::new(std::fs::File::create(
            self.directory.join(format!("{component}.tsv")),
        )?);
        let (last_clock, last_unix_ns, last_bracket_ns) = Self::clock_sample()
            .ok_or_else(|| std::io::Error::other("could not calibrate the frame clock"))?;
        let extrapolated =
            i128::from(self.unix_ns) + last_clock.duration_since(self.clock).as_nanos() as i128;
        writeln!(file, "clock_start_bracket_ns={}", self.clock_bracket_ns)?;
        writeln!(file, "clock_end_bracket_ns={last_bracket_ns}")?;
        writeln!(
            file,
            "clock_wall_drift_ns={}",
            i128::from(last_unix_ns) - extrapolated
        )?;
        writeln!(
            file,
            "phase\tstart_unix_ns\tend_unix_ns\tfiles_points\tinspector_points"
        )?;
        for entry in &self.entries {
            write!(
                file,
                "{}\t{}\t{}\t",
                entry.label, entry.start_ns, entry.end_ns
            )?;
            if let Some([files, inspector]) = entry.widths {
                writeln!(file, "{files:.3}\t{inspector:.3}")?;
            } else {
                writeln!(file, "\t")?;
            }
        }
        if self.discarded > 0 {
            writeln!(file, "discarded_events\t0\t{}\t\t", self.discarded)?;
            return Err(std::io::Error::other(format!(
                "{} events exceeded the trace budget",
                self.discarded
            )));
        }
        file.flush()
    }
}

pub(super) struct Scope {
    label: &'static str,
    start_ns: u64,
}

pub(super) fn span(root: bool, label: &'static str) -> Option<Scope> {
    if !root {
        return None;
    }
    TRACE.with_borrow(|trace| {
        trace.as_ref().map(|trace| Scope {
            label,
            start_ns: trace.timestamp(),
        })
    })
}

impl Drop for Scope {
    fn drop(&mut self) {
        TRACE.with_borrow_mut(|trace| {
            if let Some(trace) = trace.as_mut() {
                trace.record(self.label, self.start_ns, None);
            }
        });
    }
}

pub(super) fn mark(label: &'static str, widths: Option<[f32; 2]>) {
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace.as_mut() {
            trace.record(label, trace.timestamp(), widths);
        }
    });
}

pub(super) fn flush(component: &str) {
    TRACE.with_borrow_mut(|trace| {
        let Some(trace) = trace.take() else {
            return;
        };
        if let Err(error) = trace.write(component) {
            eprintln!("ArcForge timeline {component}: {error}");
        }
    });
}
