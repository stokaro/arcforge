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
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use arcforge_core::archive::{
    ArchivePreviewModel, HostReader, HostStamp, HostStream, PreviewFailure, PreviewLimits,
    PreviewOutcome, PreviewSource, PreviewTicket, excluded_native_preview, load_preview,
};
use arcforge_core::settings::{self, Settings};
use windows_api::Win32::Foundation::{FILETIME, HWND, RPC_E_CHANGED_MODE};
use windows_api::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize, IStream, STATFLAG_DEFAULT,
    STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows_api::Win32::UI::Shell::FOLDERID_RoamingAppData;
use windows_core::AgileReference;

use super::{shell::known_folder_path, view::post_loaded};
use crate::read_ahead::ReadAhead;
use crate::text::Source;

/// An accepted outcome and what the worker learned about the file.
pub(super) struct Delivered {
    pub outcome: PreviewOutcome,
    pub source: Source,
}

/// The latest accepted outcome, waiting for the view's thread.
pub(super) type Mailbox = Arc<Mutex<Option<Delivered>>>;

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
            let mut source = unknown_source();
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                read(stream, &worker_ticket, &mut source)
            }))
            .unwrap_or_else(|_| {
                let detail = super::take_panic().unwrap_or_default();
                failed(
                    &worker_ticket,
                    PreviewFailure::Unreadable,
                    format!("the preview stopped on an internal error: {detail}"),
                )
            });
            deliver(&worker_ticket, outcome, source, &worker_mailbox, target);
        });
    if let Err(error) = spawned {
        let outcome = failed(
            &ticket,
            PreviewFailure::Unreadable,
            format!("the preview could not start reading: {error}"),
        );
        deliver(&ticket, outcome, unknown_source(), &mailbox, target);
    }
}

/// The source before the stream says anything about itself.
fn unknown_source() -> Source {
    Source {
        length: None,
        copy_limit: PreviewLimits::default().lent_copy_bytes,
        in_place: false,
    }
}

fn deliver(
    ticket: &PreviewTicket,
    outcome: PreviewOutcome,
    source: Source,
    mailbox: &Mailbox,
    target: isize,
) {
    let Some(outcome) = ticket.accept(outcome) else {
        return;
    };
    *mailbox.lock().unwrap_or_else(PoisonError::into_inner) = Some(Delivered { outcome, source });
    post_loaded(HWND(target as *mut c_void));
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

fn read(
    stream: AgileReference<IStream>,
    ticket: &PreviewTicket,
    source: &mut Source,
) -> PreviewOutcome {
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
    let (name, length) = stream_facts(&stream);
    // Only ZIP is read in place; the core copies other formats first.
    source.length = length;
    source.in_place = name
        .rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("zip"));
    let path = Path::new(&name);
    if path.extension().is_some()
        && let Some(outcome) = excluded_native_preview(path, ticket, &not_archives())
    {
        return outcome;
    }
    let reader = ReadAhead::new(StreamReader { stream });
    let lent = match HostStream::new(Box::new(reader), &name) {
        Ok(lent) => lent,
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
        PreviewSource::Lent(lent),
        ticket,
        &PreviewLimits {
            lent_copy_bytes: source.copy_limit,
            ..PreviewLimits::default()
        },
    )
}

/// Explorer starts the installed handler outside any portable ArcForge
/// session. Read the normal per-user settings for each named request.
fn not_archives() -> Vec<String> {
    let path = settings::location(known_folder_path(&FOLDERID_RoamingAppData), None)
        .ok()
        .flatten();
    path.and_then(|path| Settings::load(&path).ok())
        .unwrap_or_default()
        .not_archives()
}

/// The host's name for the stream, without folders, and its length. The
/// name is shown and its extension read, never opened.
fn stream_facts(stream: &IStream) -> (String, Option<u64>) {
    let mut stat = STATSTG::default();
    // SAFETY: `stat` is writable; with STATFLAG_DEFAULT the stream may
    // allocate `pwcsName` with CoTaskMemAlloc, which is freed below.
    if unsafe { stream.Stat(&mut stat, STATFLAG_DEFAULT) }.is_err() {
        return ("archive".to_owned(), None);
    }
    let length = Some(stat.cbSize);
    if stat.pwcsName.is_null() {
        return ("archive".to_owned(), length);
    }
    // SAFETY: The stream returned a NUL-terminated name.
    let name = String::from_utf16_lossy(unsafe { stat.pwcsName.as_wide() });
    // SAFETY: The name came from CoTaskMemAlloc and is not used again.
    unsafe { CoTaskMemFree(Some(stat.pwcsName.0 as *const c_void)) };
    let base = name
        .rsplit(['\\', '/'])
        .next()
        .filter(|base| !base.is_empty())
        .unwrap_or("archive")
        .to_owned();
    (base, length)
}

/// The host's stream as the core reads it: seek, then read. The seek
/// pointer belongs to the stream object, so every read seeks first rather
/// than trust where an earlier read left it.
struct StreamReader {
    stream: IStream,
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
        let target = i64::try_from(offset)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "offset beyond the stream"))?;
        // SAFETY: Seek takes a plain offset and no out pointer here.
        unsafe { self.stream.Seek(target, STREAM_SEEK_SET, None) }.map_err(io_error)?;
        let wanted = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        let mut read = 0_u32;
        // SAFETY: The buffer is writable for `wanted` bytes and `read` is a
        // valid out pointer; the stream writes at most `wanted` bytes.
        let result = unsafe {
            self.stream
                .Read(buffer.as_mut_ptr().cast(), wanted, Some(&mut read))
        };
        result.ok().map_err(io_error)?;
        Ok((read as usize).min(buffer.len()))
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
