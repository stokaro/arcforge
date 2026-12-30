//! A conflicting move refuses the whole selection. The sheet only
//! acknowledges that result. It never schedules a second edit.

use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::{
    AlertKind, ArchiveWorkspace, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    PickerRepaint, Ticket, bounded_display, lifecycle::present_alert,
};

pub(super) struct Conflict {
    ticket: Ticket,
    question: String,
    pub(super) detail: String,
    shown: Option<(NativeAlertFuture, Waker)>,
}

impl Conflict {
    pub(super) fn new(ticket: Ticket, destination: &str, path: &str) -> Self {
        let question = match destination.trim_end_matches('/') {
            "" => "Can’t move the selection to the archive root.".to_owned(),
            folder => format!("Can’t move the selection to “{}”.", bounded_display(folder)),
        };
        let detail = format!(
            "“{}” is already in use. Nothing was moved. Rename the item or choose another folder.",
            bounded_display(path)
        );
        Self {
            ticket,
            question,
            detail,
            shown: None,
        }
    }
}

impl ArchiveWorkspace {
    pub(super) fn service_move_conflict<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(conflict) = &mut self.move_conflict else {
            return;
        };
        if conflict.shown.is_none() {
            if conflict.ticket.generation != self.generation
                || conflict.ticket.request != self.request
            {
                self.move_conflict = None;
                return;
            }
            let alert = NativeAlert {
                question: conflict.question.clone(),
                detail: conflict.detail.clone(),
                details: None,
                actions: Vec::new(),
                loses_data: false,
                destructive: None,
                document_close: false,
                kind: AlertKind::Error,
                dismiss: Dismiss::Ok,
                appearance: self.appearance,
                close_requested: None,
            };
            let Some(answer) = present_alert(&mut self.native_alerts, alert, parent) else {
                self.move_conflict = None;
                return;
            };
            conflict.shown = Some((
                answer,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let Some((answer, waker)) = &mut conflict.shown else {
            return;
        };
        let Poll::Ready(result) = answer.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        if !matches!(result, NativeAlertAnswer::Unavailable(_))
            && conflict.ticket.generation == self.generation
            && conflict.ticket.request == self.request
            // A background job can report a different error under the sheet
            // without changing the foreground ticket.
            && self.error.as_deref() == Some(conflict.detail.as_str())
        {
            self.error = None;
        }
        self.move_conflict = None;
        context.request_repaint();
    }
}
