//! A protected member may be inspected inside ArcForge. Sending it to an
//! external application requires a separate decision for this exact open.

use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::open_file::Handoff;
use super::{ArchiveWorkspace, EntryId, PickerRepaint, PreparedDocument, bounded_display};

pub(super) const DISCLOSURE: &str = "The other app will receive an unencrypted working copy. It can keep its own copy or add the file to recent items. Continue only if you trust that app.";

pub(super) fn protected(document: &PreparedDocument, entry: EntryId) -> bool {
    let source = &document.snapshot;
    source.inside_encrypted_layer()
        || source.names_encrypted()
        || source.entry(entry).is_some_and(|record| record.encrypted)
}

pub(super) struct Review {
    generation: u64,
    document: u64,
    entry: EntryId,
    target: Arc<Handoff>,
    alert: Option<(NativeAlertFuture, Waker)>,
}

impl ArchiveWorkspace {
    pub(super) fn ask_external_copy(&mut self, entry: EntryId, target: Handoff) {
        self.external_copy = Some(Review {
            generation: self.generation,
            document: self.document_token,
            entry,
            target: Arc::new(target),
            alert: None,
        });
        self.status = "Waiting for permission to open a decrypted copy.".into();
    }

    pub(super) fn service_external_copy<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(review) = &mut self.external_copy else {
            return;
        };
        if review.alert.is_none() {
            if review.generation != self.generation
                || review.document != self.document_token
                || self.source_changed
            {
                self.external_copy = None;
                self.status = "File open canceled.".into();
                return;
            }
            let name = match review.target.as_ref() {
                Handoff::Application(_, app) => bounded_display(&app.name),
                Handoff::PreferredEditor(..) => "the Preferred Editor".into(),
                _ => "the Default App".into(),
            };
            let alert = NativeAlert {
                question: format!("Open a Decrypted Copy in {name}?"),
                detail: DISCLOSURE.into(),
                details: None,
                actions: vec![AlertAction {
                    label: "Open Copy".into(),
                    access_key: 'O',
                }],
                // Cancel is the default. Return must never disclose a file.
                loses_data: true,
                destructive: None,
                document_close: false,
                kind: AlertKind::Warning,
                dismiss: Dismiss::Cancel,
                appearance: self.appearance,
                close_requested: None,
            };
            let Some(future) = present_alert(&mut self.native_alerts, alert, parent) else {
                self.external_copy = None;
                self.status = "File open canceled.".into();
                self.error = Some("Could not ask for permission to open a decrypted copy.".into());
                return;
            };
            review.alert = Some((
                future,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let Some((future, waker)) = &mut review.alert else {
            return;
        };
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        let Some(review) = self.external_copy.take() else {
            return;
        };
        context.request_repaint();
        self.status = "File open canceled.".into();
        if matches!(answer, NativeAlertAnswer::Unavailable(_)) {
            self.error = Some("Could not ask for permission to open a decrypted copy.".into());
        }
        if answer != NativeAlertAnswer::Action(0)
            || self.source_changed
            || review.generation != self.generation
            || review.document != self.document_token
            || !self.workspace_idle()
        {
            return;
        }
        if let Some(document) = self.document.clone()
            && protected(&document, review.entry)
        {
            self.submit_open_file(
                document,
                review.entry,
                review.target,
                "Preparing a decrypted working copy…",
                context,
            );
        }
    }
}
