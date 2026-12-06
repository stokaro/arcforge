// Included only in the disposable Metal backend used for pane replay.
use core::{cell::Cell, ptr::NonNull};
use std::{
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    vec::Vec,
};

use objc2::runtime::ProtocolObject;
use objc2_metal::MTLDrawable;

const LIMIT: usize = 32_768;

struct Presentation {
    registered_host_ns: u64,
    presented_host_seconds: Option<f64>,
}

struct Presentations {
    directory: PathBuf,
    rows: Vec<Presentation>,
    discarded: usize,
}

static PRESENTATIONS: LazyLock<Mutex<Option<Presentations>>> = LazyLock::new(|| {
    Mutex::new(
        std::env::var_os("ARCFORGE_PROBE_FRAME_DIRECTORY")
            .map(PathBuf::from)
            .filter(|directory| directory.is_dir())
            .map(|directory| Presentations {
                directory,
                rows: Vec::with_capacity(LIMIT),
                discarded: 0,
            }),
    )
});

std::thread_local! {
    static ROOT: Cell<bool> = const { Cell::new(false) };
}

#[doc(hidden)]
#[derive(Debug)]
pub struct RootPresentScope {
    previous: bool,
    // The marker must be restored on the same thread.
    _thread_local: core::marker::PhantomData<*mut ()>,
}

#[doc(hidden)]
pub fn root_present() -> RootPresentScope {
    let previous = ROOT.with(|root| root.replace(true));
    RootPresentScope {
        previous,
        _thread_local: core::marker::PhantomData,
    }
}

impl Drop for RootPresentScope {
    fn drop(&mut self) {
        ROOT.with(|root| root.set(self.previous));
    }
}

pub(super) fn record_drawable(drawable: &ProtocolObject<dyn MTLDrawable>) {
    if !ROOT.with(Cell::get) {
        return;
    }
    let Some(registered_host_ns) = super::frame_timeline::host_timestamp() else {
        return;
    };
    let slot = {
        let Ok(mut ledger) = PRESENTATIONS.lock() else {
            return;
        };
        let Some(ledger) = ledger.as_mut() else {
            return;
        };
        if ledger.rows.len() == LIMIT {
            ledger.discarded += 1;
            return;
        }
        let slot = ledger.rows.len();
        ledger.rows.push(Presentation {
            registered_host_ns,
            presented_host_seconds: None,
        });
        slot
    };

    let callback =
        block2::RcBlock::new(move |finished: NonNull<ProtocolObject<dyn MTLDrawable>>| {
            // SAFETY: Metal passes a live MTLDrawable to the callback. Its
            // presentedTime property returns a CFTimeInterval (double).
            let presented: f64 = unsafe { objc2::msg_send![finished.as_ref(), presentedTime] };
            if let Ok(mut ledger) = PRESENTATIONS.lock() {
                if let Some(row) = ledger.as_mut().and_then(|ledger| ledger.rows.get_mut(slot)) {
                    row.presented_host_seconds = Some(presented);
                }
            }
        });
    // SAFETY: The block is valid for this call and Metal retains the handler.
    unsafe { drawable.addPresentedHandler(block2::RcBlock::as_ptr(&callback)) };
}

pub(super) fn flush() -> std::io::Result<()> {
    let ledger = PRESENTATIONS
        .lock()
        .map_err(|_| std::io::Error::other("drawable presentation recorder was poisoned"))?
        .take();
    let Some(ledger) = ledger else { return Ok(()) };
    let path = ledger.directory.join("drawable-presentations.tsv");
    write_report(&path, &ledger)
}

fn write_report(path: &Path, ledger: &Presentations) -> std::io::Result<()> {
    let mut out = BufWriter::new(std::fs::File::create(path)?);
    writeln!(out, "discarded={}", ledger.discarded)?;
    writeln!(out, "registered_host_ns\tpresented_host_seconds")?;
    for row in &ledger.rows {
        write!(out, "{}\t", row.registered_host_ns)?;
        if let Some(presented) = row.presented_host_seconds {
            write!(out, "{presented:.9}")?;
        }
        writeln!(out)?;
    }
    out.flush()
}
