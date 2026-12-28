//! Requests of a native preview host (#94).
//!
//! Quick Look and Explorer ask for a preview, replace it with another
//! file's, and close it, at any time. [`PreviewRequests`] gives each request
//! a generation and a cancellation token: starting a request or closing the
//! preview cancels the one before, and a result whose generation is no
//! longer current is dropped by [`PreviewTicket::accept`]. [`load_preview`]
//! runs on a worker thread, never on the host's UI thread; it opens the
//! source under the short background [`ArchiveLimits`], builds the bounded
//! model, and drops the source before it returns, so a lent stream is
//! released as soon as its request ends.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use super::preview_model::bounded_diagnostic;
use super::{
    ArchiveError, ArchiveLimits, ArchivePreviewModel, CancellationToken, FilenamePolicy,
    HostStream, OpenDiagnosis, OpenFailure, PreviewFailure, PreviewModelLimits,
    build_archive_preview, builtin_registry, diagnose_open, diagnose_source, open_lent_archive,
};

/// Where a preview's bytes come from.
#[derive(Debug)]
pub enum PreviewSource {
    /// A file the host names by path, such as the URL Quick Look hands an
    /// extension, which the host's sandbox lets it read.
    Path(PathBuf),
    /// A stream the host lends for this request, such as Explorer's
    /// `IStream`. It has no path and is read in place.
    Lent(HostStream),
}

/// The limits of one preview: the short background budget of an open the
/// user is not waiting on, the model's own bounds, and the largest private
/// copy of a lent stream.
#[derive(Clone, Debug)]
pub struct PreviewLimits {
    pub archive: ArchiveLimits,
    pub model: PreviewModelLimits,
    /// The level of the app that shows the preview (#1161). A file above it is
    /// refused.
    pub level: crate::Level,
    /// The most a private copy of a lent stream may hold, for a format
    /// whose provider reads only files, such as 7z, RAR or TAR from
    /// Explorer's `IStream`. 0 refuses those formats; a larger stream is
    /// refused at this limit. ZIP and LHA are read in place.
    pub lent_copy_bytes: u64,
}

/// The default copy limit of a lent stream: 256 MiB, the background
/// budget's read limit.
pub const LENT_COPY_BYTES: u64 = 256 * 1024 * 1024;

impl Default for PreviewLimits {
    fn default() -> Self {
        Self {
            archive: ArchiveLimits::default(),
            model: PreviewModelLimits::default(),
            level: crate::Level::Ultimate,
            lent_copy_bytes: LENT_COPY_BYTES,
        }
    }
}

/// What a request produced.
#[derive(Debug)]
pub struct PreviewOutcome {
    pub generation: u64,
    pub model: ArchivePreviewModel,
    /// Why the archive could not be opened, at most 1024 UTF-8 bytes, for
    /// a host to show beside the model's typed state.
    pub diagnostic: Option<String>,
}

#[derive(Debug)]
struct RequestState {
    generation: u64,
    cancel: CancellationToken,
}

/// The requests of one preview surface: a Quick Look view controller, an
/// Explorer preview handler.
#[derive(Debug)]
pub struct PreviewRequests {
    state: Mutex<RequestState>,
}

impl PreviewRequests {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(RequestState {
                generation: 0,
                cancel: CancellationToken::new(),
            }),
        })
    }

    /// Start a request, canceling the one before it.
    pub fn begin(self: &Arc<Self>) -> PreviewTicket {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.cancel.cancel();
        state.generation = state.generation.wrapping_add(1);
        state.cancel = CancellationToken::new();
        PreviewTicket {
            generation: state.generation,
            cancel: state.cancel.clone(),
            requests: Arc::downgrade(self),
        }
    }

    /// Close or unload the preview: cancel the current request, whose
    /// result is then stale.
    pub fn close(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.cancel.cancel();
        state.generation = state.generation.wrapping_add(1);
    }

    /// The current generation.
    pub fn generation(&self) -> u64 {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .generation
    }
}

impl Drop for PreviewRequests {
    fn drop(&mut self) {
        self.state
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .cancel
            .cancel();
    }
}

/// One request: its generation and cancellation. A ticket outliving its
/// surface keeps nothing of it alive.
#[derive(Clone, Debug)]
pub struct PreviewTicket {
    generation: u64,
    cancel: CancellationToken,
    requests: Weak<PreviewRequests>,
}

impl PreviewTicket {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn cancellation(&self) -> &CancellationToken {
        &self.cancel
    }

    /// Whether this is still the surface's current request: not replaced,
    /// closed, or left by a surface that was dropped.
    pub fn is_current(&self) -> bool {
        !self.cancel.is_cancelled()
            && self
                .requests
                .upgrade()
                .is_some_and(|requests| requests.generation() == self.generation)
    }

    /// `result` while this request is current, and `None`, dropping it,
    /// once it is stale. Check again on the host's UI thread right before
    /// applying it: a request can be replaced while the result travels.
    pub fn accept<T>(&self, result: T) -> Option<T> {
        self.is_current().then_some(result)
    }
}

/// The diagnostic of a request whose reader panicked. The panic's own
/// message may hold a path or an entry name, and a host may log the
/// diagnostic.
pub const PANIC_DIAGNOSTIC: &str = "the archive reader stopped unexpectedly";

/// Open `source` and build its model, for `ticket`. Run it on a worker
/// thread. The source, and any private copy of it, is dropped before this
/// returns. A path is never copied: a split's parts are not joined. A lent
/// stream is read in place (ZIP and LHA) or copied within `lent_copy_bytes`.
///
/// A panic in a provider or the host's reader is contained here: the
/// request ends `Unavailable(Unreadable)` with [`PANIC_DIAGNOSTIC`], and a
/// host never waits on a worker that is gone.
pub fn load_preview(
    source: PreviewSource,
    ticket: &PreviewTicket,
    limits: &PreviewLimits,
) -> PreviewOutcome {
    let generation = ticket.generation();
    // Nothing the closure touches is used after a panic: the source is
    // moved in and dropped while unwinding, and the ticket and limits are
    // only read.
    catch_unwind(AssertUnwindSafe(|| open_and_build(source, ticket, limits))).unwrap_or_else(|_| {
        PreviewOutcome {
            generation,
            model: ArchivePreviewModel::unavailable(PreviewFailure::Unreadable),
            diagnostic: Some(PANIC_DIAGNOSTIC.to_owned()),
        }
    })
}

/// Load a native preview using the user's list of document extensions.
pub fn load_preview_with_exclusions(
    source: PreviewSource,
    ticket: &PreviewTicket,
    limits: &PreviewLimits,
    not_archives: &[String],
) -> PreviewOutcome {
    let name = match &source {
        PreviewSource::Path(path) => path.as_path(),
        PreviewSource::Lent(stream) => Path::new(stream.name()),
    };
    if let Some(outcome) = excluded_native_preview(name, ticket, not_archives) {
        return outcome;
    }
    load_preview(source, ticket, limits)
}

/// Apply the user's opening policy before a native host reads archive bytes.
/// A stream with no filename extension keeps the ordinary detection path.
pub fn excluded_native_preview(
    name: &Path,
    ticket: &PreviewTicket,
    not_archives: &[String],
) -> Option<PreviewOutcome> {
    if ticket.cancellation().is_cancelled() {
        return None;
    }
    crate::settings::is_not_archive(not_archives, name).then(|| PreviewOutcome {
        generation: ticket.generation(),
        model: ArchivePreviewModel::unavailable(PreviewFailure::ExcludedBySettings),
        diagnostic: None,
    })
}

fn open_and_build(
    source: PreviewSource,
    ticket: &PreviewTicket,
    limits: &PreviewLimits,
) -> PreviewOutcome {
    let policy = FilenamePolicy::default();
    let cancel = ticket.cancellation();
    let diagnose: Box<dyn Fn(&ArchiveError) -> OpenDiagnosis>;
    let opened = match source {
        PreviewSource::Path(path) => {
            let opened = builtin_registry().open_for_preview(
                limits.level,
                &path,
                &policy,
                &limits.archive,
                cancel,
            );
            diagnose = Box::new(move |error| diagnose_open(&path, error));
            opened
        }
        PreviewSource::Lent(stream) => {
            let stream = Arc::new(stream);
            let opened = open_lent_archive(
                Arc::clone(&stream),
                &policy,
                &limits.archive,
                limits.lent_copy_bytes,
                cancel,
            );
            diagnose = Box::new(move |error| diagnose_source(stream.as_ref(), error));
            opened
        }
    };
    match opened {
        Ok(snapshot) => PreviewOutcome {
            generation: ticket.generation(),
            model: build_archive_preview(&snapshot, ticket.generation(), &limits.model, cancel),
            diagnostic: None,
        },
        Err(error) => {
            let (failure, diagnostic) = failed_open(&error, &diagnose);
            PreviewOutcome {
                generation: ticket.generation(),
                model: ArchivePreviewModel::unavailable(failure),
                diagnostic: Some(diagnostic),
            }
        }
    }
}

/// The state and reason of a failed open. A provider refuses a ZIP whose
/// end is missing as a layout it does not read; the first and last bytes of
/// the source, which the application's open alert reads too, show that it
/// is damaged. `diagnose` reads them.
fn failed_open(
    error: &ArchiveError,
    diagnose: &dyn Fn(&ArchiveError) -> OpenDiagnosis,
) -> (PreviewFailure, String) {
    let failure = PreviewFailure::from_archive_error(error);
    if !matches!(
        failure,
        PreviewFailure::Unsupported | PreviewFailure::Unreadable
    ) {
        return (failure, bounded_diagnostic(error));
    }
    match diagnose(error).failure {
        OpenFailure::Incomplete => (
            PreviewFailure::Corrupt,
            "the end of the ZIP archive is missing".to_owned(),
        ),
        OpenFailure::Damaged { problem } | OpenFailure::BrokenArchive { problem, .. } => {
            (PreviewFailure::Corrupt, bounded_diagnostic(&problem))
        }
        _ => (failure, bounded_diagnostic(error)),
    }
}
