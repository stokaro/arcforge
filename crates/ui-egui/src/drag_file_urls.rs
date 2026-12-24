//! Give a small, active drag a chance to use a single AppKit item per
//! file. Selection alone does no work. The native session never waits.
use std::path::PathBuf;
use std::sync::{OnceLock, Weak, mpsc};
use std::thread::{self, JoinHandle};

use super::*;

// Keep speculative work small even if the pointer stays inside the window.
// Larger selections use the normal on-demand route.
const MAX_FILES: usize = 32;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct DragFileUrls {
    gesture: Weak<MovePayload>,
    pending: Option<Pending>,
    worker: Option<JoinHandle<()>>,
}

pub(super) struct ReadyUrls {
    pub(super) paths: Vec<PathBuf>,
    pub(super) accepted: mpsc::Sender<Arc<Mutex<Progress>>>,
}

struct Pending {
    origin: CopyOrigin,
    cancel: CancellationToken,
    paths: Arc<OnceLock<Vec<PathBuf>>>,
    accepted: mpsc::Sender<Arc<Mutex<Progress>>>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.cancel();
        // Disconnecting the sender releases the worker if it already
        // finished writing and is waiting to learn who took the drop.
    }
}

impl DragFileUrls {
    /// Discard this gesture's copy and report whether its worker still
    /// owns files. Never wait for disk I/O on the AppKit thread.
    pub(crate) fn withdraw(&mut self) -> bool {
        self.pending = None;
        self.worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
    }

    #[cfg(test)]
    pub(crate) fn started(&self) -> bool {
        self.worker.is_some()
    }

    pub(crate) fn paths(&self) -> Option<&[PathBuf]> {
        self.pending.as_ref()?.paths.get().map(Vec::as_slice)
    }

    pub(super) fn take(
        &mut self,
        context: &egui::Context,
        origin: CopyOrigin,
        count: usize,
    ) -> Option<ReadyUrls> {
        let ready = self.paths().is_some_and(|paths| paths.len() == count);
        let pending = self.pending.take()?;
        if !ready || pending.origin != origin {
            return None;
        }
        let gesture = egui::DragAndDrop::payload::<MovePayload>(context)?;
        if !self.gesture.ptr_eq(&Arc::downgrade(&gesture)) {
            return None;
        }
        Some(ReadyUrls {
            paths: pending.paths.get()?.clone(),
            accepted: pending.accepted.clone(),
        })
    }
}

impl ArchiveWorkspace {
    /// Called while the pointer is inside the window, including the frame
    /// that ends an internal move. An external session consumes the same
    /// immutable payload or falls back to on-demand file URLs.
    pub fn prepare_drag_file_urls(&mut self, context: &egui::Context) {
        let gesture = egui::DragAndDrop::payload::<MovePayload>(context).filter(|payload| {
            payload.belongs_to(self)
                && payload.keys.len() <= MAX_FILES
                && self.can_begin_archive_drag()
        });
        let Some(gesture) = gesture else {
            self.drag_file_urls.pending = None;
            self.drag_file_urls.gesture = Weak::new();
            return;
        };
        let current = Arc::downgrade(&gesture);
        let urls = &mut self.drag_file_urls;
        if urls.gesture.ptr_eq(&current) {
            return;
        }
        urls.pending = None;
        urls.gesture = current;
        if urls
            .worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
        {
            return;
        }
        let Some(selections) = self.drag_selection(context) else {
            return;
        };
        let Some(document) = self.document.as_ref() else {
            return;
        };
        if !can_prepare(document, &selections) {
            return;
        }
        let Ok(session) = self.temporary.session() else {
            return;
        };
        let origin = CopyOrigin {
            document: self.document_token,
            generation: self.generation,
        };
        let cancel = CancellationToken::new();
        let plan = AppCopyPlan {
            document: document.clone(),
            selections,
            session,
            copy_options: CopyOptions {
                origin,
                prepare_until: Some(std::time::Instant::now() + std::time::Duration::from_secs(2)),
                ..CopyOptions::default()
            },
            cancel: cancel.clone(),
            progress: Arc::default(),
            repaint: context.clone(),
        };
        let (accepted, receiver) = mpsc::channel();
        let paths = Arc::new(OnceLock::new());
        let published = paths.clone();
        let Ok(worker) = thread::Builder::new()
            .name("archive drag files".into())
            .spawn(move || {
                let Ok(mut copies) = plan.write() else { return };
                let _ = published.set(copies.paths.clone());
                // Until AppKit confirms an app drop, only this worker owns
                // the files. Cancellation and a Finder claim both disconnect.
                let Ok(state) = receiver.recv() else {
                    copies.withdraw();
                    return;
                };
                let new_names = copies.progress.lock().map_or(0, |before| before.new_names);
                copies.progress = Arc::clone(&state);
                let repaint = copies.repaint.clone();
                let delivery = copies.hand_off_published();
                if let Ok(mut progress) = state.lock() {
                    progress.registering = false;
                    let warnings = std::mem::take(&mut progress.handoff_warnings);
                    progress.results.push(PromiseOutcome {
                        delivery,
                        warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
                        new_names: 0,
                    });
                    progress.new_names += new_names;
                }
                repaint.request_repaint();
            })
        else {
            return;
        };
        self.drag_file_urls.worker = Some(worker);
        self.drag_file_urls.pending = Some(Pending {
            origin,
            cancel,
            paths,
            accepted,
        });
    }
}

fn can_prepare(document: &PreparedDocument, selections: &[(String, Selection)]) -> bool {
    if document.snapshot.names_encrypted()
        || document.snapshot.inside_encrypted_layer()
        || !offers_apps(document, selections)
    {
        return false;
    }
    let mut budget = MAX_BYTES;
    let mut packed_budget = MAX_BYTES;
    let limits = ArchiveLimits {
        max_preview_bytes: MAX_BYTES,
        ..ArchiveLimits::default()
    };
    selections.iter().all(|(_, selection)| {
        let Some(id) = selection.entry else {
            return false;
        };
        let Some(entry) = document.entry(id) else {
            return false;
        };
        if entry.encrypted
            || document.snapshot.in_solid_stream(id)
            || !document.snapshot.preview_within(id, &limits)
        {
            return false;
        }
        let (Some(size), Some(packed)) = (entry.recorded_size(), entry.recorded_packed_size())
        else {
            return false;
        };
        let (Some(output), Some(input)) =
            (budget.checked_sub(size), packed_budget.checked_sub(packed))
        else {
            return false;
        };
        budget = output;
        packed_budget = input;
        true
    })
}
