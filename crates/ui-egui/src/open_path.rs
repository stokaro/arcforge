//! Present a path field owned by the archive window.

use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};

use super::{AlertParent, Appearance, ArchiveWorkspace, PickerRepaint};

/// The archive path draft and the lifetime of its native editor.
pub struct OpenPathRequest {
    pub draft: OsString,
    pub appearance: Appearance,
    pub close_requested: Arc<AtomicBool>,
}

/// The path field's value, including any edits made before Cancel.
pub struct OpenPathAnswer {
    pub draft: OsString,
    pub accepted: bool,
}

/// An unavailable presenter returns None before showing any window.
pub type OpenPathResult = Result<Option<OpenPathAnswer>, String>;
pub type OpenPathFuture = Pin<Box<dyn Future<Output = OpenPathResult>>>;
pub type OpenPathPresenter = fn(OpenPathRequest, AlertParent) -> OpenPathFuture;

#[derive(Default)]
pub(super) struct OpenPathDialog {
    pub(super) presenter: Option<OpenPathPresenter>,
    pub(super) fallback: bool,
    pending: Option<PendingDialog>,
}

struct PendingDialog {
    future: OpenPathFuture,
    close_requested: Arc<AtomicBool>,
}

impl Drop for PendingDialog {
    fn drop(&mut self) {
        self.close_requested.store(true, Ordering::Release);
    }
}

impl OpenPathDialog {
    pub(super) fn uses_presenter(&self) -> bool {
        self.presenter.is_some() && !self.fallback
    }

    fn poll(
        &mut self,
        draft: &OsStr,
        appearance: Appearance,
        parent: AlertParent,
        context: &egui::Context,
    ) -> Option<OpenPathResult> {
        let presenter = self.presenter.filter(|_| !self.fallback)?;
        let pending = self.pending.get_or_insert_with(|| {
            let close_requested = Arc::new(AtomicBool::new(false));
            let request = OpenPathRequest {
                draft: draft.to_os_string(),
                appearance,
                close_requested: close_requested.clone(),
            };
            PendingDialog {
                future: presenter(request, parent),
                close_requested,
            }
        });
        let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
        match pending
            .future
            .as_mut()
            .poll(&mut Context::from_waker(&waker))
        {
            Poll::Pending => None,
            Poll::Ready(answer) => {
                self.pending = None;
                Some(answer)
            }
        }
    }
}

impl ArchiveWorkspace {
    pub fn set_open_path_presenter(&mut self, presenter: OpenPathPresenter) {
        self.open_path_dialog.presenter = Some(presenter);
    }

    pub(super) fn service_open_path_dialog(
        &mut self,
        parent: AlertParent,
        context: &egui::Context,
    ) {
        if !self.show_open_path {
            self.open_path_dialog.pending = None;
            return;
        }
        let Some(answer) =
            self.open_path_dialog
                .poll(&self.path_input, self.appearance, parent, context)
        else {
            return;
        };
        match answer {
            Ok(Some(answer)) => {
                self.answer_native_open_path(answer.draft, answer.accepted, context)
            }
            Ok(None) => self.open_path_dialog.fallback = true,
            Err(reason) => self.fail_native_open_path(&reason),
        }
        context.request_repaint();
    }
}
