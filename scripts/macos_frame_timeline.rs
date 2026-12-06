// Compiled only in an isolated diagnostic build. Record timings in memory
// during the gesture and write them after AppKit exits normally.
use std::cell::RefCell;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
// The ScreenCaptureKit observer uses Core Media's host clock. Both it and
// Core Animation take their time from mach_absolute_time().
fn timestamp() -> u64 {
    (objc2_quartz_core::CACurrentMediaTime() * 1_000_000_000.0).round() as u64
}

const LIMIT: usize = 32_768;

struct Entry {
    label: &'static str,
    start_ns: u64,
    end_ns: u64,
    widths: Option<[f32; 2]>,
    frame_id: Option<u16>,
}

struct Trace {
    directory: PathBuf,
    entries: Vec<Entry>,
    discarded: usize,
    frame_id: u16,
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
        Some(Self {
            directory,
            entries: Vec::with_capacity(LIMIT),
            discarded: 0,
            frame_id: 0,
        })
    }

    fn record(
        &mut self,
        label: &'static str,
        start_ns: u64,
        widths: Option<[f32; 2]>,
        frame_id: Option<u16>,
    ) {
        if self.entries.len() >= LIMIT {
            self.discarded += 1;
            return;
        }
        self.entries.push(Entry {
            label,
            start_ns,
            end_ns: timestamp(),
            widths,
            frame_id,
        });
    }

    fn write(&self, component: &str) -> std::io::Result<()> {
        let mut file = BufWriter::new(std::fs::File::create(
            self.directory.join(format!("{component}.tsv")),
        )?);
        writeln!(file, "clock=macos-host")?;
        writeln!(
            file,
            "phase\tstart_host_ns\tend_host_ns\tfiles_points\tinspector_points\tframe_id"
        )?;
        for entry in &self.entries {
            write!(
                file,
                "{}\t{}\t{}\t",
                entry.label, entry.start_ns, entry.end_ns
            )?;
            if let Some([files, inspector]) = entry.widths {
                write!(file, "{files:.3}\t{inspector:.3}")?;
            } else {
                write!(file, "\t")?;
            }
            match entry.frame_id {
                Some(id) => writeln!(file, "\t{id}")?,
                None => writeln!(file, "\t")?,
            }
        }
        if self.discarded > 0 {
            writeln!(file, "discarded_events\t0\t{}\t\t\t", self.discarded)?;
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
        trace.as_ref().map(|_| Scope {
            label,
            start_ns: timestamp(),
        })
    })
}

impl Drop for Scope {
    fn drop(&mut self) {
        TRACE.with_borrow_mut(|trace| {
            if let Some(trace) = trace.as_mut() {
                trace.record(self.label, self.start_ns, None, None);
            }
        });
    }
}

pub(super) fn mark(label: &'static str, widths: Option<[f32; 2]>) {
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace.as_mut() {
            trace.record(label, timestamp(), widths, None);
        }
    });
}

pub(super) fn laid_out_frame(widths: [f32; 2]) -> Option<u16> {
    TRACE.with_borrow_mut(|trace| {
        let trace = trace.as_mut()?;
        // The encoded value has 12 bits. Never recycle an ID in a replay.
        trace.frame_id = trace.frame_id.saturating_add(1);
        let id = (trace.frame_id <= 0x0fff).then_some(trace.frame_id);
        trace.record("laid_out_widths", timestamp(), Some(widths), id);
        id
    })
}

pub(super) fn host_timestamp() -> Option<u64> {
    TRACE.with_borrow(|trace| trace.as_ref().map(|_| timestamp()))
}

pub(super) fn direct_redraw_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("ARCFORGE_PROBE_DIRECT_REDRAW").is_some())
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
