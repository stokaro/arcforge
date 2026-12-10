//! A platform shell that could not attach to the window (#664).
//!
//! On macOS the AppKit shell supplies the menu bar, the toolbar and the
//! native sheets. When it cannot attach, the window keeps working: it draws
//! the same menu bar and toolbar that Windows and Linux use, and the dialogs
//! fall back to their drawn forms. ArcForge says so once in an alert, which
//! the user may answer by quitting, and Copy Diagnostics names the reason.
//! An app started from Finder has no visible stderr, so the line the shell
//! prints there is not enough on its own.

use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::{ArchiveWorkspace, PickerRepaint, WorkspaceCommand};

pub(super) struct ShellFailure {
    /// Why the shell did not attach, as the platform layer reports it. It
    /// names no path, file or user.
    pub(super) reason: String,
    /// How far the native title bar reaches over the window's content, in
    /// AppKit points. The window keeps its full-size content view, so the
    /// drawn menu bar starts below this.
    title_bar_overlap: f32,
    alert: Alert,
}

enum Alert {
    Pending,
    Shown(NativeAlertFuture, Waker),
    Answered,
}

impl ShellFailure {
    fn alert(&self, appearance: arcforge_core::settings::Appearance) -> NativeAlert {
        NativeAlert {
            question: "ArcForge couldn’t set up its macOS menus and toolbar".into(),
            detail: "The menus and toolbar appear inside the window instead, and some \
                     dialogs are drawn by ArcForge. Copy Diagnostics in the Help menu \
                     includes the reason for a bug report."
                .into(),
            details: Some(format!("Reason: {}.", self.reason)),
            actions: vec![AlertAction {
                label: "Quit ArcForge".into(),
                access_key: 'Q',
            }],
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Warning,
            dismiss: Dismiss::Ok,
            appearance,
            close_requested: None,
        }
    }
}

fn failed_id() -> egui::Id {
    egui::Id::unique("native-shell-failed")
}

/// Record for this context that the shell failed, so the side panes stop
/// leaving room for AppKit's materials.
pub(super) fn mark_shell_failed(context: &egui::Context) {
    context.data_mut(|data| data.insert_temp(failed_id(), true));
}

pub(super) fn shell_failed(context: &egui::Context) -> bool {
    context.data(|data| data.get_temp::<bool>(failed_id()).unwrap_or(false))
}

impl ArchiveWorkspace {
    /// The platform shell could not attach: keep the drawn menus and
    /// toolbar, tell the user once, and keep `reason` for Copy Diagnostics.
    /// `title_bar_overlap` is the height in points of the native title bar
    /// that covers the top of the content.
    pub fn report_native_shell_failure(&mut self, reason: &str, title_bar_overlap: f32) {
        self.native_shell_failure = Some(ShellFailure {
            reason: reason.to_owned(),
            title_bar_overlap: title_bar_overlap.max(0.0),
            alert: Alert::Pending,
        });
    }

    /// The space the drawn menu bar leaves for the native title bar, in
    /// egui points.
    pub(super) fn title_bar_overlap(&self, context: &egui::Context) -> f32 {
        self.native_shell_failure.as_ref().map_or(0.0, |failure| {
            failure.title_bar_overlap / context.zoom_factor().max(0.01)
        })
    }

    /// The reason the platform shell did not attach, if it failed.
    pub fn native_shell_failure(&self) -> Option<&str> {
        self.native_shell_failure
            .as_ref()
            .map(|failure| failure.reason.as_str())
    }

    pub(super) fn service_shell_failure<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let appearance = self.appearance;
        let Some(failure) = &mut self.native_shell_failure else {
            return;
        };
        if matches!(failure.alert, Alert::Pending) {
            let alert = failure.alert(appearance);
            failure.alert = match present_alert(&mut self.native_alerts, alert, parent) {
                Some(future) => Alert::Shown(
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                ),
                None => Alert::Answered,
            };
        }
        let Alert::Shown(future, waker) = &mut failure.alert else {
            return;
        };
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        failure.alert = Alert::Answered;
        match answer {
            NativeAlertAnswer::Action(0) => {
                // The ordinary close path asks about unsaved changes first.
                self.dispatch_command(WorkspaceCommand::CloseWindow, context);
            }
            NativeAlertAnswer::Unavailable(reason) => {
                eprintln!("arcforge: could not report the native shell failure: {reason}");
            }
            NativeAlertAnswer::Action(_) | NativeAlertAnswer::Cancel => {}
        }
        context.request_repaint();
    }
}
