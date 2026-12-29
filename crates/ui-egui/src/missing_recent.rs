//! A missing recent file is a question about a path. Ask before
//! committing a document transition, including a possible discard.

use std::path::PathBuf;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::{
    Appearance, ArchiveWorkspace, PickerRepaint, RecentArchiveChange, archive_label, native_path,
};

pub(super) struct MissingRecent {
    path: PathBuf,
    generation: u64,
    alert: Option<(NativeAlertFuture, Waker)>,
}

impl MissingRecent {
    pub(super) fn alert(&self, appearance: Appearance) -> NativeAlert {
        NativeAlert {
            question: format!("Where is “{}”?", archive_label(&self.path)),
            detail: format!(
                "ArcForge couldn’t find the archive at {}. Locate it or remove this path from Open Recent.",
                native_path::bounded(&self.path)
            ),
            details: None,
            actions: vec![
                AlertAction {
                    label: "Locate…".into(),
                    access_key: 'L',
                },
                AlertAction {
                    label: "Remove from Recents".into(),
                    access_key: 'R',
                },
            ],
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Question,
            dismiss: Dismiss::Cancel,
            appearance,
            close_requested: None,
        }
    }
}

impl ArchiveWorkspace {
    pub(super) fn check_recent(&mut self, path: PathBuf, context: &egui::Context) {
        if !self.can_open_archive()
            || self.inline_rename.is_some()
            || !self.recent_archives.contains(&path)
        {
            return;
        }
        self.repaint = Some(context.clone());
        // A path check must never supersede a preview or a prepared list.
        if let Some(ticket) = self.current {
            self.recent_after_job = Some((ticket, path));
            return;
        }
        self.submit(
            super::Task::CheckRecent(path),
            true,
            "Checking the recent archive…",
            context,
        );
    }

    pub(super) fn recent_checked(&mut self, path: PathBuf, missing: bool) {
        self.status.clear();
        if !self.recent_archives.contains(&path) || !self.can_open_archive() {
            return;
        }
        if missing {
            self.missing_recent = Some(MissingRecent {
                path,
                generation: self.generation,
                alert: None,
            });
        } else if let Some(context) = self.repaint.clone() {
            self.open_routed_archive(path, &context);
        }
    }

    pub(super) fn service_missing_recent<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(choice) = &mut self.missing_recent else {
            return;
        };
        if choice.generation != self.generation && choice.alert.is_none() {
            self.missing_recent = None;
            return;
        }
        if choice.alert.is_none() {
            choice.alert = present_alert(
                &mut self.native_alerts,
                choice.alert(self.appearance),
                parent,
            )
            .map(|future| {
                (
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                )
            });
        }
        let answer = match &mut choice.alert {
            Some((future, waker)) => {
                match future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
                    Poll::Pending => return,
                    Poll::Ready(answer) => answer,
                }
            }
            None => NativeAlertAnswer::Unavailable("The archive could not be located.".into()),
        };
        self.answer_missing_recent(answer, context);
        context.request_repaint();
    }

    pub(super) fn answer_missing_recent(
        &mut self,
        answer: NativeAlertAnswer,
        context: &egui::Context,
    ) {
        let Some(choice) = self.missing_recent.take() else {
            return;
        };
        if choice.generation != self.generation || !self.recent_archives.contains(&choice.path) {
            return;
        }
        match answer {
            NativeAlertAnswer::Action(0) => self.request_open_archive(),
            NativeAlertAnswer::Action(1) => {
                self.change_recent_archives(RecentArchiveChange::Removed(choice.path), context);
            }
            NativeAlertAnswer::Unavailable(_) => {
                self.error = Some(choice.alert(self.appearance).detail)
            }
            NativeAlertAnswer::Cancel | NativeAlertAnswer::Action(_) => {}
        }
    }
}
