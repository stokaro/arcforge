//! What an archive window asks before it closes: whether the answers of New
//! Archive may go, and whether an archive that is being written stops.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context as TaskContext, Poll, Waker};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::super::lifecycle::{
    AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture, NativeAlertPresenter,
    present_alert,
};
use crate::{ArchiveWorkspace, PickerRepaint};

/// One alert, from the moment it is due until it is answered.
#[derive(Default)]
pub(crate) struct Question {
    shown: Option<(NativeAlertFuture, Waker)>,
    withdrawn: Arc<AtomicBool>,
}

impl Question {
    fn answer<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        presenter: &mut Option<NativeAlertPresenter>,
        alert: impl FnOnce() -> NativeAlert,
        parent: &W,
        context: &egui::Context,
    ) -> Option<NativeAlertAnswer> {
        let (future, waker) = match &mut self.shown {
            Some(shown) => shown,
            shown => {
                let alert = NativeAlert {
                    close_requested: Some(self.withdrawn.clone()),
                    ..alert()
                };
                let Some(future) = present_alert(presenter, alert, parent) else {
                    let reason = "the system shows no alert".to_owned();
                    return Some(NativeAlertAnswer::Unavailable(reason));
                };
                shown.insert((
                    future,
                    Waker::from(Arc::new(PickerRepaint(context.clone()))),
                ))
            }
        };
        match future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            Poll::Ready(answer) => Some(answer),
            Poll::Pending => None,
        }
    }
}

/// An archive is written while its window closes.
pub(crate) enum StopWriting {
    Ask(Question),
    /// The user agreed, and the window waits until the work has ended.
    Agreed,
}

/// What an answer means for the window.
enum Closing {
    GoesOn,
    Canceled,
}

impl ArchiveWorkspace {
    /// The system ends the session. It does not wait for a question, so
    /// ArcForge stops its work without one and removes what is unfinished.
    pub fn set_session_ending(&mut self, ending: bool) {
        self.session_ending = ending;
    }

    /// The archive window closes while New Archive is open beside it. True
    /// when the window has to stay for the question about the answers.
    pub(crate) fn hold_for_new_archive(&mut self) -> bool {
        let apart = self.new_archive_window_open() && !self.new_archive_is_alone();
        let Some(creation) = self.new_archive.as_mut().filter(|_| apart) else {
            return false;
        };
        if self.session_ending {
            creation.closing = None;
            return false;
        }
        // The prompt for the password comes to an end first.
        if creation.prompting.is_some() {
            return true;
        }
        // Whoever pressed Create wants the archive.
        if (creation.touched || creation.locked()) && creation.closing.is_none() {
            creation.closing = Some(Question::default());
        }
        creation.closing.is_some()
    }

    pub(super) fn ask_about_the_answers<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let appearance = self.appearance;
        let alert = || NativeAlert {
            loses_data: true,
            destructive: Some(0),
            ..super::alert(
                "Discard the new archive?".into(),
                "It is not created yet. Your answers are lost when the window closes.".into(),
                None,
                vec![("Discard".into(), 'D')],
                AlertKind::Question,
                Dismiss::Cancel,
                appearance,
            )
        };
        let creation = self.new_archive.as_mut();
        let Some(question) = creation.and_then(|creation| creation.closing.as_mut()) else {
            return;
        };
        let answer = question.answer(&mut self.native_alerts, alert, parent, context);
        let Some(answer) = answer else {
            return;
        };
        if let Some(creation) = &mut self.new_archive {
            creation.closing = None;
        }
        match self.closing_after(&answer, "your answers for the new archive") {
            Closing::GoesOn => {
                self.cancel_new_archive();
                self.close_again(context);
            }
            Closing::Canceled => self.window_close_canceled = true,
        }
        context.request_repaint();
    }

    /// The window closes. True when it has to stay for the question about an
    /// archive that is being written.
    pub(crate) fn hold_for_writing(&mut self) -> bool {
        if self.session_ending || self.operations.creating().is_none() {
            self.stop_writing = None;
            return false;
        }
        self.stop_writing
            .get_or_insert_with(|| StopWriting::Ask(Question::default()));
        self.asks_to_stop_writing()
    }

    pub(crate) fn asks_to_stop_writing(&self) -> bool {
        matches!(self.stop_writing, Some(StopWriting::Ask(_)))
    }

    pub(crate) fn service_stop_writing<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(StopWriting::Ask(question)) = &mut self.stop_writing else {
            return;
        };
        // The archive is there, or the session ends: there is nothing left to
        // ask, and the window goes on closing.
        let label = self.operations.creating().filter(|_| !self.session_ending);
        let over = label.is_none();
        if over && question.shown.is_none() {
            self.stop_writing = None;
            self.close_again(context);
            return;
        }
        question.withdrawn.store(over, Ordering::Release);
        let order = self.new_archive.as_ref().and_then(|it| it.order.as_ref());
        let detail = if order.is_some_and(|order| !order.is_one()) {
            "The archives that are finished stay. The others are not made."
        } else {
            "The archive is not finished. If you stop now, there is no archive."
        };
        let (appearance, label) = (self.appearance, label.unwrap_or_default());
        let alert = || NativeAlert {
            loses_data: true,
            destructive: Some(0),
            ..super::alert(
                format!("Stop writing “{label}”?"),
                detail.into(),
                None,
                vec![(super::platform_case("Stop Writing"), 'S')],
                AlertKind::Question,
                Dismiss::KeepWriting,
                appearance,
            )
        };
        let answer = question.answer(&mut self.native_alerts, alert, parent, context);
        let Some(answer) = answer else {
            return;
        };
        self.stop_writing = None;
        match self.closing_after(&answer, "the archive that is being written") {
            _ if over => self.close_again(context),
            Closing::GoesOn => {
                self.stop_writing = Some(StopWriting::Agreed);
                self.close_again(context);
            }
            Closing::Canceled => self.window_close_canceled = true,
        }
        context.request_repaint();
    }

    /// Without a way to ask, the window stays once and says why. To close it
    /// again is the explicit choice then: it must be possible to close it.
    fn closing_after(&mut self, answer: &NativeAlertAnswer, lost: &str) -> Closing {
        match answer {
            NativeAlertAnswer::Action(_) => Closing::GoesOn,
            NativeAlertAnswer::Cancel => Closing::Canceled,
            NativeAlertAnswer::Unavailable(_)
                if self.alert_unavailable.take() == Some(self.generation) =>
            {
                Closing::GoesOn
            }
            NativeAlertAnswer::Unavailable(reason) => {
                eprintln!("arcforge: {}", super::escape_display(reason));
                self.alert_unavailable = Some(self.generation);
                self.error = Some(format!(
                    "ArcForge could not ask before it closes, so it kept {lost}. Close the window again to lose it."
                ));
                Closing::Canceled
            }
        }
    }

    /// The window that asked to close goes on with it. On Linux the question
    /// can come from New Archive, which has a window of its own.
    fn close_again(&self, context: &egui::Context) {
        let window = self.archive_viewport(context);
        context.send_viewport_cmd_to(window, egui::ViewportCommand::Close);
        context.request_repaint_of(window);
    }
}
