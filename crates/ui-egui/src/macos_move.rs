//! A move report never schedules a second edit. A conflicting member
//! move belongs to a request. A published copy outlives the source tab.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::{
    AlertAction, AlertKind, ArchiveWorkspace, Dismiss, NativeAlert, NativeAlertAnswer,
    NativeAlertFuture, PickerRepaint, Ticket, bounded_display, lifecycle::present_alert,
    native_path,
};

enum Report {
    Conflict(Ticket),
    OriginalKept(PathBuf),
}

pub(super) struct Notice {
    report: Report,
    question: String,
    pub(super) detail: String,
    shown: Option<(NativeAlertFuture, Waker)>,
}

impl Notice {
    pub(super) fn conflict(ticket: Ticket, destination: &str, path: &str) -> Self {
        let question = match destination.trim_end_matches('/') {
            "" => "Can’t move the selection to the archive root.".to_owned(),
            folder => format!("Can’t move the selection to “{}”.", bounded_display(folder)),
        };
        let detail = format!(
            "“{}” is already in use. Nothing was moved. Rename the item or choose another folder.",
            bounded_display(path)
        );
        Self {
            report: Report::Conflict(ticket),
            question,
            detail,
            shown: None,
        }
    }

    pub(super) fn original_kept(source: PathBuf, destination: &Path, reason: &str) -> Self {
        let detail = format!(
            "ArcForge verified the new copy but could not complete the move. Check the original location before deleting any files.\n\nNew location\n{}\n\nOriginal location\n{}\n\n{}",
            native_path::display(destination),
            native_path::display(&source),
            bounded_display(reason)
        );
        Self {
            report: Report::OriginalKept(source),
            question: "The original archive could not be removed.".into(),
            detail,
            shown: None,
        }
    }
}

impl ArchiveWorkspace {
    pub(super) fn service_move_notice<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(notice) = &mut self.move_notice else {
            return;
        };
        let current = Ticket {
            generation: self.generation,
            request: self.request,
        };
        if notice.shown.is_none() {
            if let Report::Conflict(ticket) = notice.report
                && ticket != current
            {
                self.move_notice = None;
                return;
            }
            let retained = matches!(notice.report, Report::OriginalKept(_));
            let actions = if retained && self.help.desktop.is_some() {
                vec![AlertAction {
                    label: "Show in Finder".into(),
                    access_key: 'S',
                }]
            } else {
                Vec::new()
            };
            let alert = NativeAlert {
                question: notice.question.clone(),
                detail: notice.detail.clone(),
                details: None,
                actions,
                loses_data: false,
                destructive: None,
                document_close: false,
                kind: if retained {
                    AlertKind::Warning
                } else {
                    AlertKind::Error
                },
                dismiss: Dismiss::Ok,
                appearance: self.appearance,
                close_requested: None,
            };
            let Some(answer) = present_alert(&mut self.native_alerts, alert, parent) else {
                self.move_notice = None;
                return;
            };
            notice.shown = Some((
                answer,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let Some((answer, waker)) = &mut notice.shown else {
            return;
        };
        let Poll::Ready(result) = answer.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        if let Report::Conflict(ticket) = notice.report
            && ticket == current
            && !matches!(result, NativeAlertAnswer::Unavailable(_))
            // A background job can report a different error under the sheet
            // without changing the foreground ticket.
            && self.error.as_deref() == Some(notice.detail.as_str())
        {
            self.error = None;
        }
        if let Some(Notice {
            report: Report::OriginalKept(path),
            ..
        }) = self.move_notice.take()
            && result == NativeAlertAnswer::Action(0)
        {
            self.reveal_path(path, "The original archive", context);
        }
        context.request_repaint();
    }
}
