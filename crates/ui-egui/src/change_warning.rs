//! The alert before a save over an archive that another program relies on, as
//! an app relies on its ASAR archive (#1039). It is shown once for an open
//! archive: Save, Save in the alert of a closing window, and Direct Mode all
//! come through here. The review of the first Save As has the same note.

use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};
use std::time::Duration;

use arcforge_core::archive::ChangeWarning;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::jobs::SaveDestination;
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture, Transition,
    present_alert,
};
use super::{Appearance, ArchiveWorkspace, NativePickerPurpose, PickerRepaint};

/// The status after a change that Direct Mode did not save, because the user
/// did not want to change the archive.
pub(super) const DIRECT_MODE_OFF: &str = "Direct Mode is off. The archive on disk is unchanged, and the change is still staged: Undo to take it back, or Save to write it.";

/// A save that waits for the answer.
pub(super) struct PendingSave {
    warning: ChangeWarning,
    destination: SaveDestination,
    review_timeout: Option<Duration>,
    alert: Option<(NativeAlertFuture, Waker)>,
}

impl PendingSave {
    fn native_alert(&self, appearance: Appearance) -> NativeAlert {
        NativeAlert {
            question: self.warning.question.clone(),
            detail: self.warning.detail.clone(),
            details: None,
            actions: vec![
                AlertAction {
                    label: "Save".into(),
                    access_key: 'S',
                },
                AlertAction {
                    label: super::new_archive::platform_case("Save As…").into(),
                    access_key: 'A',
                },
            ],
            // Return keeps the file that the app opens with.
            loses_data: true,
            destructive: Some(0),
            document_close: false,
            kind: AlertKind::Warning,
            dismiss: Dismiss::Cancel,
            appearance,
            close_requested: None,
        }
    }
}

impl ArchiveWorkspace {
    /// Whether the user has not been told yet what a change of the open
    /// archive can do. Later saves in the window, also of the copy that Save
    /// As made, belong to the same document.
    pub(super) fn change_warning_due(&self) -> bool {
        self.change_warned != Some(self.document_token)
    }

    pub(super) fn change_warning_shown(&mut self) {
        self.change_warned = Some(self.document_token);
    }

    /// Hold a save over the opened file until the user has answered. False if
    /// it can start now.
    pub(super) fn ask_before_change(
        &mut self,
        destination: &SaveDestination,
        review_timeout: Option<Duration>,
        context: &egui::Context,
    ) -> bool {
        let Some(document) = &self.document else {
            return false;
        };
        let over_source = match destination {
            SaveDestination::ReplaceSource => true,
            // The worker finds out whether another path leads to the same
            // file, and its review has the note then.
            SaveDestination::Chosen(path) | SaveDestination::NewFile(path) => {
                path == document.source.path()
            }
        };
        if !over_source || !self.change_warning_due() {
            return false;
        }
        let Some(warning) = document.source.change_warning() else {
            return false;
        };
        self.pending_change = Some(PendingSave {
            warning,
            destination: destination.clone(),
            review_timeout,
            alert: None,
        });
        context.request_repaint();
        true
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_change_alert(&self) -> Option<NativeAlert> {
        let pending = self.pending_change.as_ref()?;
        pending.alert.as_ref()?;
        Some(pending.native_alert(self.appearance))
    }

    pub(super) fn service_change_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(pending) = &mut self.pending_change else {
            return;
        };
        if pending.alert.is_none() {
            let alert = pending.native_alert(self.appearance);
            pending.alert = present_alert(&mut self.native_alerts, alert, parent).map(|future| {
                (
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                )
            });
        }
        let answer = match &mut pending.alert {
            Some((future, waker)) => {
                match future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
                    Poll::Ready(answer) => answer,
                    Poll::Pending => return,
                }
            }
            None => NativeAlertAnswer::Unavailable("there is no alert to show".into()),
        };
        self.answer_change_alert(answer, context);
        context.request_repaint();
    }

    pub(super) fn answer_change_alert(
        &mut self,
        answer: NativeAlertAnswer,
        context: &egui::Context,
    ) {
        let Some(pending) = self.pending_change.take() else {
            return;
        };
        match answer {
            NativeAlertAnswer::Action(0) => {
                self.change_warning_shown();
                self.start_allowed_save(pending.destination, context, pending.review_timeout);
            }
            NativeAlertAnswer::Action(1) => {
                self.change_warning_shown();
                self.keep_unsaved_change();
                self.native_picker_request = Some(NativePickerPurpose::SaveAs);
            }
            NativeAlertAnswer::Unavailable(reason) => {
                eprintln!("arcforge: the native alert could not be shown: {reason}");
                self.keep_unsaved_change();
                // The message has the text of the alert, so choosing Save
                // again is the answer to it.
                self.change_warning_shown();
                self.error = Some(format!(
                    "{} ArcForge could not ask about this in an alert{}, so it did not save. Choose Save again to save the archive.",
                    pending.warning.detail,
                    if cfg!(any(target_os = "linux", target_os = "freebsd")) {
                        " (the alert needs the zenity program)"
                    } else {
                        ""
                    }
                ));
            }
            _ => self.keep_unsaved_change(),
        }
    }

    /// The archive was not saved over: the change stays staged. Direct Mode
    /// ends, because it would save the next change without asking, and Undo
    /// works again.
    fn keep_unsaved_change(&mut self) {
        if !self.direct_mode {
            self.status = "Save canceled. Your changes are still staged.".into();
            return;
        }
        self.end_direct_mode();
        self.status = DIRECT_MODE_OFF.into();
        // The change that Direct Mode should have saved before it ended.
        self.transition
            .take_if(|pending| pending.transition == Transition::DirectMode(false));
    }
}
