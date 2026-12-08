//! The worker that reads the host's stream through the shared core.
//!
//! `DoPreview` hands the worker an agile reference to the `IStream`. The
//! worker joins the multithreaded apartment, resolves its own proxy, wraps
//! it as a [`HostReader`] and runs `load_preview`, which drops the stream
//! before it returns. The outcome goes into the view's mailbox only while
//! its ticket is current, and a posted message tells the view's thread,
//! which checks the ticket again before showing it. The worker never waits
//! on the host's thread, and teardown never waits on the worker.

use std::ffi::c_void;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use arcforge_core::archive::{
    ArchivePreviewModel, HostReader, HostStamp, HostStream, PreviewFailure, PreviewLimits,
    PreviewOutcome, PreviewSource, PreviewTicket, load_preview,
};
use windows_api::Win32::Foundation::{FILETIME, HWND, LPARAM, RPC_E_CHANGED_MODE, WPARAM};
use windows_api::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize, IStream, STATFLAG_DEFAULT,
    STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows_api::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::AgileReference;

use super::view::WM_PREVIEW_LOADED;
use crate::read_ahead::ReadAhead;

/// The latest accepted outcome, waiting for the view's thread.
pub(super) type Mailbox = Arc<Mutex<Option<PreviewOutcome>>>;

/// Start reading `stream` for `ticket` and post the outcome to `window`.
pub(super) fn start(
    stream: AgileReference<IStream>,
    ticket: PreviewTicket,
    mailbox: Mailbox,
    window: HWND,
) {
    // Window handles are plain values; the worker only posts to it.
    let target = window.0 as isize;
    let worker_ticket = ticket.clone();
    let worker_mailbox = Arc::clone(&mailbox);
    let spawned = std::thread::Builder::new()
        .name("ArcForge preview".into())
        .spawn(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                read(stream, &worker_ticket)
            }))
            .unwrap_or_else(|_| {
                let detail = super::take_panic().unwrap_or_default();
                failed(
                    &worker_ticket,
                    PreviewFailure::Unreadable,
                    format!("the preview stopped on an internal error: {detail}"),
                )
            });
            deliver(&worker_ticket, outcome, &worker_mailbox, target);
        });
    if let Err(error) = spawned {
        let outcome = failed(
            &ticket,
            PreviewFailure::Unreadable,
            format!("the preview could not start reading: {error}"),
        );
        deliver(&ticket, outcome, &mailbox, target);
    }
}

fn deliver(ticket: &PreviewTicket, outcome: PreviewOutcome, mailbox: &Mailbox, target: isize) {
    let Some(outcome) = ticket.accept(outcome) else {
        return;
    };
    *mailbox.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
    // SAFETY: PostMessageW only queues the message. A window that is gone
    // makes it fail, and nothing else depends on it.
    let _ = unsafe {
        PostMessageW(
            Some(HWND(target as *mut c_void)),
            WM_PREVIEW_LOADED,
            WPARAM(0),
            LPARAM(0),
        )
    };
}

fn failed(ticket: &PreviewTicket, failure: PreviewFailure, diagnostic: String) -> PreviewOutcome {
    PreviewOutcome {
        generation: ticket.generation(),
        model: ArchivePreviewModel::unavailable(failure),
        diagnostic: Some(diagnostic),
    }
}

/// COM for the worker, in the multithreaded apartment.
struct Apartment(bool);

impl Apartment {
    fn enter() -> Self {
        // SAFETY: The reserved pointer is None; Drop balances a successful
        // call on this thread after every interface was released.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(result.is_ok() && result != RPC_E_CHANGED_MODE)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Balances the CoInitializeEx above on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn read(stream: AgileReference<IStream>, ticket: &PreviewTicket) -> PreviewOutcome {
    // Declared first, dropped last: every interface below is released
    // while the apartment is still joined.
    let _apartment = Apartment::enter();
    let resolved = stream.resolve();
    drop(stream);
    let stream = match resolved {
        Ok(stream) => stream,
        Err(error) => {
            return failed(
                ticket,
                PreviewFailure::Unreadable,
                format!("the preview host's stream could not be opened: {error}"),
            );
        }
    };
    let name = stream_name(&stream);
    let reader = ReadAhead::new(StreamReader {
        stream,
        position: None,
    });
    let source = match HostStream::new(Box::new(reader), &name) {
        Ok(source) => source,
        Err(error) => {
            return PreviewOutcome {
                generation: ticket.generation(),
                model: ArchivePreviewModel::unavailable(PreviewFailure::from_archive_error(&error)),
                diagnostic: Some(error.to_string()),
            };
        }
    };
    // A format read only from a file is copied first.
    super::temporary::prepare();
    load_preview(
        PreviewSource::Lent(source),
        ticket,
        &PreviewLimits::default(),
    )
}

/// The host's name for the stream, without folders. It is shown, never
/// opened.
fn stream_name(stream: &IStream) -> String {
    let mut stat = STATSTG::default();
    // SAFETY: `stat` is writable; with STATFLAG_DEFAULT the stream may
    // allocate `pwcsName` with CoTaskMemAlloc, which is freed below.
    if unsafe { stream.Stat(&mut stat, STATFLAG_DEFAULT) }.is_err() || stat.pwcsName.is_null() {
        return "archive".to_owned();
    }
    // SAFETY: The stream returned a NUL-terminated name.
    let name = String::from_utf16_lossy(unsafe { stat.pwcsName.as_wide() });
    // SAFETY: The name came from CoTaskMemAlloc and is not used again.
    unsafe { CoTaskMemFree(Some(stat.pwcsName.0 as *const c_void)) };
    name.rsplit(['\\', '/'])
        .next()
        .filter(|base| !base.is_empty())
        .unwrap_or("archive")
        .to_owned()
}

/// The host's stream as the core reads it: seek, then read. The seek is
/// left out when the stream is already there, which saves a call into
/// Explorer for each sequential read.
struct StreamReader {
    stream: IStream,
    /// Where the stream stands after the last read, when known.
    position: Option<u64>,
}

// SAFETY: The stream is the proxy the worker resolved in the
// multithreaded apartment. A proxy in that apartment may be called from any
// of its threads; the reader is created, used and dropped on the worker,
// which is one of them.
unsafe impl Send for StreamReader {}

fn io_error(error: windows_core::Error) -> io::Error {
    io::Error::other(error)
}

fn filetime(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

impl HostReader for StreamReader {
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        if self.position != Some(offset) {
            self.position = None;
            let target = i64::try_from(offset).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "offset beyond the stream")
            })?;
            // SAFETY: Seek takes a plain offset and no out pointer here.
            unsafe { self.stream.Seek(target, STREAM_SEEK_SET, None) }.map_err(io_error)?;
        }
        self.position = None;
        let wanted = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        let mut read = 0_u32;
        // SAFETY: The buffer is writable for `wanted` bytes and `read` is a
        // valid out pointer; the stream writes at most `wanted` bytes.
        let result = unsafe {
            self.stream
                .Read(buffer.as_mut_ptr().cast(), wanted, Some(&mut read))
        };
        result.ok().map_err(io_error)?;
        let read = (read as usize).min(buffer.len());
        self.position = offset.checked_add(read as u64);
        Ok(read)
    }

    fn stamp(&mut self) -> io::Result<HostStamp> {
        let mut stat = STATSTG::default();
        // SAFETY: `stat` is writable; STATFLAG_NONAME allocates no name.
        unsafe { self.stream.Stat(&mut stat, STATFLAG_NONAME) }.map_err(io_error)?;
        Ok(HostStamp {
            len: stat.cbSize,
            modified: Some(filetime(stat.mtime)),
        })
    }
}
