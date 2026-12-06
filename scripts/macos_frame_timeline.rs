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
        let clock = Instant::now();
        let unix_ns = u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_nanos()).ok()?;
        Some(Self { directory, clock, unix_ns, entries: Vec::with_capacity(LIMIT), discarded: 0 })
    }

    fn timestamp(&self) -> u64 {
        self.unix_ns + self.clock.elapsed().as_nanos() as u64
    }

    fn record(&mut self, label: &'static str, start_ns: u64, widths: Option<[f32; 2]>) {
        if self.entries.len() >= LIMIT {
            self.discarded += 1;
            return;
        }
        self.entries.push(Entry { label, start_ns, end_ns: self.timestamp(), widths });
    }

    fn write(&self, component: &str) -> std::io::Result<()> {
        let mut file = BufWriter::new(std::fs::File::create(self.directory.join(format!("{component}.tsv")))?);
        writeln!(file, "phase\tstart_unix_ns\tend_unix_ns\tfiles_points\tinspector_points")?;
        for entry in &self.entries {
            write!(file, "{}\t{}\t{}\t", entry.label, entry.start_ns, entry.end_ns)?;
            if let Some([files, inspector]) = entry.widths {
                writeln!(file, "{files:.3}\t{inspector:.3}")?;
            } else {
                writeln!(file, "\t")?;
            }
        }
        if self.discarded > 0 {
            return Err(std::io::Error::other(format!("{} events exceeded the trace budget", self.discarded)));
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
    TRACE.with_borrow(|trace| trace.as_ref().map(|trace| Scope { label, start_ns: trace.timestamp() }))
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
        if let Some(trace) = trace.take()
            && let Err(error) = trace.write(component)
        {
            eprintln!("ArcForge timeline {component}: {error}");
        }
    });
}
