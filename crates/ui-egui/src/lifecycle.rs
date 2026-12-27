//! Document transitions: Open, Close Archive, Close Window (and Quit), and
//! Revert to Saved. A document with staged edits asks first in a native
//! alert. Save continues the transition only after the save succeeds; a
//! failed or cancelled save, or a cancelled Save panel, keeps the document.

use std::borrow::Cow;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{ArchiveCapability, FilenamePolicy};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawWindowHandle};
use rfd::{MessageButtons, MessageDialogResult, MessageLevel};

use super::jobs::{PreparedDocument, SaveDestination, Task, ViewRow};
use super::{ArchiveWorkspace, PickerRepaint, archive_label};

/// A replacement for the current document that must succeed before the
/// workspace can stop using its old snapshot.
pub(super) enum Reload {
    Revert(String),
    Source(super::open_failure::PickedSource),
}

/// A button of a [`NativeAlert`] with the letter a platform may underline as
/// its access key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AlertAction {
    /// Mostly a fixed label; owned where it names something, such as the
    /// interpretation an Open As button opens.
    pub label: Cow<'static, str>,
    pub access_key: char,
}

/// What an alert is, which decides its icon where the platform shows one
/// (#191). The Windows task dialog reserves its icons for warnings and
/// errors. AppKit keeps the application icon, and the Linux presenter can
/// choose the corresponding theme icon.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AlertKind {
    Question,
    /// A report the user can read and dismiss.
    Information,
    /// A choice that loses data, or a result that leaves something
    /// unchecked.
    Warning,
    /// Something went wrong: a file did not open, or entries are damaged.
    Error,
}

/// The button every alert ends with. Escape and the close button choose it
/// on Windows and in zenity. AppKit gives Escape only to a button named
/// Cancel, so on macOS a report's OK answers Return, as its default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dismiss {
    /// A question: Cancel keeps things as they are.
    Cancel,
    /// A report: OK closes it, and is the default.
    Ok,
    /// A report the user is done reading.
    Done,
    /// A question about work that goes on. Cancel could mean the work.
    KeepWriting,
}

impl Dismiss {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cancel => CANCEL,
            Self::Ok => "OK",
            Self::Done => "Done",
            Self::KeepWriting if cfg!(windows) => "Keep writing",
            Self::KeepWriting => "Keep Writing",
        }
    }
}

/// A document alert described without a toolkit, for a shell that shows it
/// with the platform's own dialog. The shell positions each alert's
/// dismissal button. See `Dismiss` for Escape.
#[derive(Clone, Debug)]
pub struct NativeAlert {
    /// The question, such as "Do you want to save the changes you made to
    /// “report.zip”?".
    pub question: String,
    /// What happens otherwise.
    pub detail: String,
    /// Technical text for a bug report, behind the platform's disclosure
    /// where it has one: the Windows task dialog's See details. AppKit's
    /// alert has none, so the macOS alert leaves it out.
    pub details: Option<String>,
    /// The buttons before Cancel or OK. The first is the default, unless
    /// the choice loses data: then Cancel is, so Return keeps the document.
    /// After a report OK is the default.
    pub actions: Vec<AlertAction>,
    /// The choice loses changes, so Return must not choose it.
    pub loses_data: bool,
    /// The action that discards the user's work, such as Don't Save, for a
    /// platform that marks it: GNOME draws it in the destructive style, and
    /// macOS in red, except in a document's close alert (#503).
    pub destructive: Option<usize>,
    /// A document's close alert: Save, Cancel, Don't Save. macOS leaves its
    /// Don't Save unmarked, as AppKit's own close alert does.
    pub document_close: bool,
    pub kind: AlertKind,
    pub dismiss: Dismiss,
    /// The View > Appearance choice. AppKit sheets follow the window by
    /// themselves; an app-modal `NSAlert` without a window, and a helper
    /// process such as zenity, need to be told.
    pub appearance: arcforge_core::settings::Appearance,
    /// Requests that the presenter dismiss this exact dialog as Cancel.
    pub close_requested: Option<Arc<AtomicBool>>,
}

/// What the user chose in a [`NativeAlert`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NativeAlertAnswer {
    /// The index in `NativeAlert::actions`.
    Action(usize),
    Cancel,
    /// The dialog could not be shown; the reason goes to the log.
    Unavailable(String),
}

pub type NativeAlertFuture = Pin<Box<dyn Future<Output = NativeAlertAnswer> + Send>>;

/// The window an alert belongs to. A Wayland surface can only be named to
/// another process with its display, so both handles travel together.
#[derive(Clone, Copy, Debug, Default)]
pub struct AlertParent {
    pub window: Option<RawWindowHandle>,
    pub display: Option<raw_window_handle::RawDisplayHandle>,
}

impl AlertParent {
    /// The handles of `window`, those it can give.
    pub fn of<W: HasWindowHandle + HasDisplayHandle + ?Sized>(window: &W) -> Self {
        Self {
            window: window.window_handle().ok().map(|handle| handle.as_raw()),
            display: window.display_handle().ok().map(|handle| handle.as_raw()),
        }
    }
}

/// Shows a [`NativeAlert`] attached to the window, if the handle is given.
pub type NativeAlertPresenter = Box<dyn FnMut(NativeAlert, AlertParent) -> NativeAlertFuture>;

struct AnswerSlot<T> {
    answer: Option<T>,
    waker: Option<Waker>,
}

impl<T> Default for AnswerSlot<T> {
    fn default() -> Self {
        Self {
            answer: None,
            waker: None,
        }
    }
}

/// Resolves when the dialog thread answers.
struct AnswerReply<T>(Arc<Mutex<AnswerSlot<T>>>);

impl<T> Future for AnswerReply<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<T> {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match slot.answer.take() {
            Some(answer) => Poll::Ready(answer),
            None => {
                slot.waker = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// Delivers the answer when dropped, so a dialog thread that panics reports
/// "unavailable" instead of leaving the document waiting.
struct Answering<T> {
    slot: Arc<Mutex<AnswerSlot<T>>>,
    answer: Option<T>,
}

impl<T> Answering<T> {
    fn finish(mut self, answer: T) {
        self.answer = Some(answer);
    }
}

impl<T> Drop for Answering<T> {
    fn drop(&mut self) {
        let waker = {
            let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
            slot.answer = self.answer.take();
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// Run a blocking dialog on its own thread without blocking the window.
pub(super) fn answer_on_dialog_thread<T: Send + 'static>(
    ask: impl FnOnce() -> T + Send + 'static,
    unavailable: impl Fn(String) -> T,
) -> Pin<Box<dyn Future<Output = T> + Send>> {
    let slot = Arc::new(Mutex::new(AnswerSlot::default()));
    let answering = Answering {
        slot: slot.clone(),
        answer: Some(unavailable("the dialog thread stopped".into())),
    };
    let spawned = std::thread::Builder::new()
        .name("arcforge-alert".into())
        .spawn(move || answering.finish(ask()));
    match spawned {
        Ok(_) => Box::pin(AnswerReply(slot)),
        Err(error) => Box::pin(std::future::ready(unavailable(format!(
            "could not start the dialog thread: {error}"
        )))),
    }
}

/// Adapt a main-thread dialog's completion callback, resolving with
/// `ended` if the callback is dropped without an answer.
fn from_callback<T: Send + 'static>(
    show: impl FnOnce(Box<dyn FnOnce(T)>) -> Result<(), String>,
    ended: T,
    failed: impl FnOnce(String) -> T,
) -> Pin<Box<dyn Future<Output = T> + Send>> {
    let slot = Arc::new(Mutex::new(AnswerSlot {
        answer: None,
        waker: None,
    }));
    let answering = Answering {
        slot: slot.clone(),
        answer: Some(ended),
    };
    match show(Box::new(move |answer| answering.finish(answer))) {
        Ok(()) => Box::pin(AnswerReply(slot)),
        Err(reason) => Box::pin(std::future::ready(failed(reason))),
    }
}

/// Run a blocking platform dialog on its own thread, as rfd does, so the
/// window's event loop keeps running, and resolve with its answer.
pub fn answer_on_thread(
    ask: impl FnOnce() -> NativeAlertAnswer + Send + 'static,
) -> NativeAlertFuture {
    answer_on_dialog_thread(ask, NativeAlertAnswer::Unavailable)
}

/// Adapt a main-thread system dialog's completion callback to the workspace.
pub fn answer_from_callback(
    show: impl FnOnce(Box<dyn FnOnce(NativeAlertAnswer)>) -> Result<(), String>,
) -> NativeAlertFuture {
    from_callback(
        show,
        NativeAlertAnswer::Unavailable("the dialog ended without an answer".into()),
        NativeAlertAnswer::Unavailable,
    )
}

/// Run a blocking password dialog on its own thread.
pub fn password_on_thread(
    ask: impl FnOnce() -> super::password_prompt::PasswordAnswer + Send + 'static,
) -> super::password_prompt::PasswordFuture {
    use super::password_prompt::PasswordAnswer;
    answer_on_dialog_thread(ask, PasswordAnswer::Unavailable)
}

/// Adapt a main-thread password sheet's completion callback.
pub fn password_from_callback(
    show: impl FnOnce(Box<dyn FnOnce(super::password_prompt::PasswordAnswer)>) -> Result<(), String>,
) -> super::password_prompt::PasswordFuture {
    use super::password_prompt::PasswordAnswer;
    from_callback(
        show,
        PasswordAnswer::Unavailable("the dialog ended without an answer".into()),
        PasswordAnswer::Unavailable,
    )
}

/// Run a blocking file panel on its own thread.
pub fn picked_on_thread(
    ask: impl FnOnce() -> Result<Option<super::Picked>, String> + Send + 'static,
) -> super::FilePickerFuture {
    answer_on_dialog_thread(ask, Err)
}

/// Adapt a main-thread file panel's completion callback; a panel that ends
/// without calling it was canceled.
pub fn picked_from_callback(
    show: impl FnOnce(Box<dyn FnOnce(Result<Option<super::Picked>, String>)>) -> Result<(), String>,
) -> super::FilePickerFuture {
    from_callback(show, Ok(None), Err)
}

/// What the user asked to do with the current document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Transition {
    NewArchive,
    Open(PathBuf),
    CloseArchive,
    CloseWindow,
    /// Reload the archive from disk. The document and its undo history stay
    /// until the reload succeeds.
    Revert,
    /// Move, rename or trash the archive file. The document and its edits
    /// stay until the file has moved.
    Move(super::relocation::Move),
    /// Turn Direct Mode on (`true`) or off (#102). Staged changes are saved
    /// or discarded first, never written by the mode itself.
    DirectMode(bool),
}

/// The answer to a transition's alert.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Decision {
    Save,
    /// Don't Save, Discard Changes, or Revert.
    Proceed,
    Cancel,
    /// The alert could not be shown, for example because zenity is missing
    /// on Linux. The document stays and the user is told why.
    Unavailable,
}

impl Transition {
    /// What ArcForge did instead of the transition, for status messages.
    pub(super) fn kept(&self) -> &'static str {
        match self {
            Self::NewArchive => "kept the archive open",
            Self::Open(_) => "did not open the other archive",
            Self::CloseArchive | Self::Revert => "kept the archive open",
            Self::CloseWindow => "kept the window open",
            Self::Move(_) => "did not move the archive",
            Self::DirectMode(true) => "left Direct Mode off",
            Self::DirectMode(false) => "left Direct Mode on",
        }
    }
}

/// The kind of alert a transition needs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Prompt {
    /// Save, Don't Save, Cancel.
    SaveChanges,
    /// Discard Changes, Cancel: the document cannot be saved right now.
    Discard { source_changed: bool },
    /// Revert, Cancel.
    Revert { source_changed: bool },
    /// Turn On, Cancel: what Direct Mode does, before it starts (#102).
    EnterDirectMode,
    /// Save, Don't Save, Cancel, before Direct Mode turns on or off with
    /// staged changes.
    SaveBeforeDirectMode { entering: bool },
}

pub(super) enum Stage {
    /// Waiting for the shell to present the native alert.
    Ask(Prompt),
    /// The native alert is on screen.
    Asking {
        prompt: Prompt,
        future: Pin<Box<dyn Future<Output = Decision> + Send>>,
        waker: Waker,
    },
    /// Save was chosen; the save, or the Save panel before it, runs first.
    Saving,
    /// The save succeeded; the transition runs on the next frame.
    Continue,
}

pub(super) struct PendingTransition {
    pub transition: Transition,
    pub stage: Stage,
}

impl PendingTransition {
    /// A transition whose save was chosen and has not returned yet.
    #[cfg(test)]
    pub(super) fn saving_for_test(transition: Transition) -> Self {
        Self {
            transition,
            stage: Stage::Saving,
        }
    }

    pub(super) fn prompt(&self) -> Option<Prompt> {
        match self.stage {
            Stage::Ask(prompt) | Stage::Asking { prompt, .. } => Some(prompt),
            Stage::Saving | Stage::Continue => None,
        }
    }

    pub(super) fn saving(&self) -> bool {
        matches!(self.stage, Stage::Saving)
    }
}

const SAVE: &str = "Save";
const DONT_SAVE: &str = "Don't Save";
const CANCEL: &str = "Cancel";
const DISCARD: &str = "Discard Changes";
const REVERT: &str = "Revert";
const TURN_ON: &str = "Turn On";

/// What Direct Mode does, in the alert before it turns on.
pub(super) const DIRECT_MODE_DETAIL: &str = "Each change you make is saved to the archive on disk at once, with the same checks as Save. Undo is not available while Direct Mode is on.";

/// The alert's question, its consequence, and its buttons.
pub(super) struct AlertText {
    pub question: String,
    pub detail: &'static str,
    pub buttons: MessageButtons,
}

impl Prompt {
    pub(super) fn text(self, name: &str) -> AlertText {
        let (question, detail) = match self {
            Self::SaveChanges => (
                format!("Do you want to save the changes you made to “{name}”?"),
                "Your changes will be lost if you don't save them.",
            ),
            Self::Discard { source_changed } => (
                format!("Do you want to discard the changes you made to “{name}”?"),
                if source_changed {
                    "The archive changed on disk after it was opened, so your changes cannot be saved to it."
                } else {
                    "This archive cannot be saved, so your changes will be lost."
                },
            ),
            Self::Revert { source_changed } => (
                format!("Do you want to revert “{name}” to the version on disk?"),
                if source_changed {
                    "The archive changed on disk after it was opened. Reverting opens the current version and discards your changes."
                } else {
                    "Your current changes will be lost."
                },
            ),
            Self::EnterDirectMode => (
                format!("Turn on Direct Mode for “{name}”?"),
                DIRECT_MODE_DETAIL,
            ),
            Self::SaveBeforeDirectMode { entering: true } => (
                format!(
                    "Do you want to save the changes you made to “{name}” before turning on Direct Mode?"
                ),
                "Direct Mode saves each change at once and has no Undo, so it starts without staged changes. Changes you don't save are lost.",
            ),
            Self::SaveBeforeDirectMode { entering: false } => (
                format!(
                    "Do you want to save the changes you made to “{name}” before turning off Direct Mode?"
                ),
                "Direct Mode did not save these changes. Changes you don't save are lost.",
            ),
        };
        AlertText {
            question,
            detail,
            buttons: self.buttons(),
        }
    }

    /// Save, Don't Save and Cancel, the standard document alert.
    pub(super) fn offers_save(self) -> bool {
        matches!(self, Self::SaveChanges | Self::SaveBeforeDirectMode { .. })
    }

    fn buttons(self) -> MessageButtons {
        let affirmative = match self {
            Self::SaveChanges | Self::SaveBeforeDirectMode { .. } => None,
            Self::Discard { .. } => Some(DISCARD),
            Self::Revert { .. } => Some(REVERT),
            Self::EnterDirectMode => Some(TURN_ON),
        };
        match affirmative {
            // AppKit lays out an alert's first button at the right as the
            // default, then the second; the third goes to the left. This gives
            // the standard Save, Cancel, Don't Save document alert, with
            // Escape on Cancel and Command-D on Don't Save.
            None if cfg!(target_os = "macos") => {
                MessageButtons::YesNoCancelCustom(SAVE.into(), CANCEL.into(), DONT_SAVE.into())
            }
            // Windows TaskDialog and zenity: affirmative, negative, Cancel.
            // The desktop executable embeds the Common Controls v6 manifest.
            None => MessageButtons::YesNoCancelCustom(SAVE.into(), DONT_SAVE.into(), CANCEL.into()),
            Some(label) => MessageButtons::OkCancelCustom(label.into(), CANCEL.into()),
        }
    }

    /// The alert for a platform dialog that the shell presents itself.
    pub(super) fn native_alert(self, name: &str) -> NativeAlert {
        let text = self.text(name);
        let actions = match self {
            Self::SaveChanges | Self::SaveBeforeDirectMode { .. } => vec![
                AlertAction {
                    label: SAVE.into(),
                    access_key: 'S',
                },
                AlertAction {
                    label: DONT_SAVE.into(),
                    access_key: 'n',
                },
            ],
            Self::Discard { .. } => vec![AlertAction {
                label: DISCARD.into(),
                access_key: 'D',
            }],
            Self::Revert { .. } => vec![AlertAction {
                label: REVERT.into(),
                access_key: 'R',
            }],
            Self::EnterDirectMode => vec![AlertAction {
                label: TURN_ON.into(),
                access_key: 'T',
            }],
        };
        // Turning Direct Mode on loses nothing: Return turns it on.
        let loses_data = matches!(self, Self::Discard { .. } | Self::Revert { .. });
        NativeAlert {
            question: text.question,
            detail: text.detail.to_owned(),
            details: None,
            actions,
            // Saving loses nothing; discarding and reverting do.
            close_requested: None,
            loses_data,
            // Don't Save, Discard and Revert each drop the staged edits.
            destructive: match self {
                Self::EnterDirectMode => None,
                prompt => Some(usize::from(prompt.offers_save())),
            },
            document_close: self == Self::SaveChanges,
            kind: if loses_data {
                AlertKind::Warning
            } else {
                AlertKind::Question
            },
            dismiss: Dismiss::Cancel,
            appearance: arcforge_core::settings::Appearance::System,
        }
    }

    /// Map a platform dialog's answer to a decision. Anything unexpected
    /// keeps the document.
    pub(super) fn decide_native(self, answer: &NativeAlertAnswer) -> Decision {
        match (self, answer) {
            (prompt, NativeAlertAnswer::Action(0)) if prompt.offers_save() => Decision::Save,
            (prompt, NativeAlertAnswer::Action(1)) if prompt.offers_save() => Decision::Proceed,
            (
                Self::Discard { .. } | Self::Revert { .. } | Self::EnterDirectMode,
                NativeAlertAnswer::Action(0),
            ) => Decision::Proceed,
            (_, NativeAlertAnswer::Unavailable(_)) => Decision::Unavailable,
            _ => Decision::Cancel,
        }
    }

    /// Map the dialog's result to a decision. Anything unexpected keeps the
    /// document.
    pub(super) fn decide(self, result: &MessageDialogResult) -> Decision {
        let label = match result {
            MessageDialogResult::Custom(label) => label.as_str(),
            // AppKit and zenity report buttons, Escape and closing by label.
            // TaskDialog reports Escape/close as a plain Cancel, which must
            // continue to preserve the document on Windows.
            MessageDialogResult::Cancel if !cfg!(windows) => return Decision::Unavailable,
            MessageDialogResult::Yes => {
                return if self.offers_save() {
                    Decision::Save
                } else {
                    Decision::Proceed
                };
            }
            MessageDialogResult::No if self.offers_save() => return Decision::Proceed,
            MessageDialogResult::Ok if !self.offers_save() => return Decision::Proceed,
            _ => return Decision::Cancel,
        };
        match (self, label) {
            (prompt, SAVE) if prompt.offers_save() => Decision::Save,
            (prompt, DONT_SAVE) if prompt.offers_save() => Decision::Proceed,
            (Self::Discard { .. }, DISCARD)
            | (Self::Revert { .. }, REVERT)
            | (Self::EnterDirectMode, TURN_ON) => Decision::Proceed,
            _ => Decision::Cancel,
        }
    }
}

impl ArchiveWorkspace {
    /// A transition waits for the user's answer.
    pub(super) fn alert_pending(&self) -> bool {
        self.transition
            .as_ref()
            .is_some_and(|pending| pending.prompt().is_some())
    }

    /// The native alert has been presented and has not closed yet.
    #[cfg(feature = "native-capture")]
    pub(super) fn alert_on_screen(&self) -> bool {
        matches!(
            self.transition,
            Some(PendingTransition {
                stage: Stage::Asking { .. },
                ..
            })
        )
    }

    /// Run a transition now on a clean document, or ask first. While one
    /// transition waits for its decision or save, further requests (repeated
    /// close events, a second Open) are ignored.
    pub(super) fn request_transition(&mut self, transition: Transition, context: &egui::Context) {
        if self.transition.is_some() || self.ask_before_closing(&transition) {
            return;
        }
        if self.has_unsaved_changes() {
            self.ask_transition(transition);
        } else {
            self.run_transition(transition, context);
        }
    }

    /// Ask the user about a transition away from staged edits.
    pub(super) fn ask_transition(&mut self, transition: Transition) {
        if self.transition.is_some() {
            return;
        }
        // The alert could not be shown for these edits, and the user repeated
        // the action after being told that it would discard them.
        if self.alert_unavailable.take() == Some(self.generation) {
            self.transition = Some(PendingTransition {
                transition,
                stage: Stage::Continue,
            });
            return;
        }
        let source_changed = self.source_changed;
        let prompt = match transition {
            Transition::Revert => Prompt::Revert { source_changed },
            Transition::DirectMode(entering) if self.can_save_for_transition() => {
                Prompt::SaveBeforeDirectMode { entering }
            }
            _ if self.can_save_for_transition() => Prompt::SaveChanges,
            _ => Prompt::Discard { source_changed },
        };
        self.transition = Some(PendingTransition {
            transition,
            stage: Stage::Ask(prompt),
        });
    }

    /// Save is offered when Save or Save As would be enabled once the alert
    /// closes.
    fn can_save_for_transition(&self) -> bool {
        (!self.source_changed || self.levels.is_nested())
            && self.document.as_ref().is_some_and(|document| {
                document
                    .snapshot
                    .capabilities()
                    .supports(ArchiveCapability::SaveCopy)
            })
    }

    fn run_transition(&mut self, transition: Transition, context: &egui::Context) {
        match transition {
            Transition::NewArchive => self.begin_new_archive(),
            Transition::Open(path) => self.open_document(path, context),
            Transition::CloseArchive => self.close_document(),
            Transition::CloseWindow => {
                self.close_document();
                context.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Transition::Revert => self.reload_document(None, context),
            Transition::Move(target) => self.start_move(target, context),
            Transition::DirectMode(on) => self.set_direct_mode(on, context),
        }
    }

    /// Apply the user's decision for the pending transition.
    pub(super) fn answer_transition(&mut self, decision: Decision, context: &egui::Context) {
        let Some(pending) = self.transition.take() else {
            return;
        };
        if pending.prompt().is_none() {
            // A decision for a transition that is already saving; keep it.
            self.transition = Some(pending);
            return;
        }
        match decision {
            Decision::Cancel => {
                if pending.transition == Transition::CloseWindow {
                    self.window_close_canceled = true;
                }
                if let Transition::Open(path) = &pending.transition {
                    self.forget_not_opened(Some(path));
                }
            }
            Decision::Unavailable => {
                if pending.transition == Transition::CloseWindow {
                    self.window_close_canceled = true;
                }
                // Without a way to ask, repeating the action is the explicit
                // choice; otherwise the window could not be closed at all.
                self.alert_unavailable = Some(self.generation);
                if pending.prompt() == Some(Prompt::EnterDirectMode) {
                    self.error = Some(format!(
                        "ArcForge could not show what Direct Mode does{}, so it left Direct Mode off. Choose Direct Mode again to turn it on: each change is then saved at once, without Undo.",
                        if cfg!(any(target_os = "linux", target_os = "freebsd")) {
                            " (the alert needs the zenity program)"
                        } else {
                            ""
                        }
                    ));
                    return;
                }
                self.error = Some(format!(
                    "ArcForge could not ask whether to save your changes{}, so it {}. Save the archive, or repeat the action to discard the changes.",
                    if cfg!(any(target_os = "linux", target_os = "freebsd")) {
                        " (the question needs the zenity program)"
                    } else {
                        ""
                    },
                    pending.transition.kept()
                ));
            }
            Decision::Proceed => self.run_transition(pending.transition, context),
            Decision::Save => {
                let state = self.toolbar_state();
                self.transition = Some(PendingTransition {
                    transition: pending.transition,
                    stage: Stage::Saving,
                });
                if state.can_save {
                    self.start_save(SaveDestination::ReplaceSource, context);
                } else if state.can_save_as {
                    self.native_picker_request = Some(super::NativePickerPurpose::SaveAs);
                }
                // Anything that did not start a save ends the transition on
                // the next frame; see `resume_transition`.
            }
        }
    }

    /// Called after a save reply was applied. Success lets the transition
    /// run on the next frame, where an egui context is available. A save
    /// with post-commit warnings stops so the user can read them; the
    /// document is clean, so the next attempt does not ask again.
    pub(super) fn transition_saved(&mut self) {
        let Some(pending) = &mut self.transition else {
            return;
        };
        if !pending.saving() {
            return;
        }
        if self.error.is_some() {
            if pending.transition == Transition::CloseWindow {
                self.window_close_canceled = true;
            }
            let kept = pending.transition.kept();
            self.transition = None;
            self.status = format!(
                "{} ArcForge {kept} so you can read the warning.",
                self.status
            );
        } else {
            pending.stage = Stage::Continue;
        }
    }

    /// End a transition whose save did not start, failed, was cancelled, or
    /// whose Save panel was cancelled. Called right after the native picker
    /// is polled, so a later Save from a menu is never taken as this one.
    pub(super) fn settle_transition_save(&mut self) {
        // A save that asked for the archive's password starts once it has
        // it, and one over the archive of an app after its alert.
        if self.saving.is_some()
            || self.pending_change.is_some()
            || self.password_pending()
            || self.resume_after_unlock.is_some()
            || self.native_picker_pending()
            || !self
                .transition
                .as_ref()
                .is_some_and(PendingTransition::saving)
        {
            return;
        }
        let pending = self.transition.take().expect("checked above");
        if pending.transition == Transition::CloseWindow {
            self.window_close_canceled = true;
        }
        // The save's own error, if any, stays in the error line.
        self.status = format!(
            "The changes were not saved. ArcForge {}.",
            pending.transition.kept()
        );
    }

    /// Run a transition whose save succeeded, or end one whose save did not
    /// start or did not succeed. Called once per frame.
    pub(super) fn resume_transition(&mut self, context: &egui::Context) {
        let Some(pending) = &self.transition else {
            return;
        };
        match pending.stage {
            Stage::Continue => {
                let pending = self.transition.take().expect("checked above");
                self.run_transition(pending.transition, context);
            }
            Stage::Saving => self.settle_transition_save(),
            _ => {}
        }
    }

    /// Reload the document's file. The current document, its staged edits and
    /// undo history stay until the reload succeeds.
    pub(super) fn reload_document(
        &mut self,
        source: Option<super::open_failure::PickedSource>,
        context: &egui::Context,
    ) {
        // Inside an archive inside another, the file it is in opens again.
        let Some(document) = self.file_document() else {
            return;
        };
        if !self.next_generation() {
            return;
        }
        self.submit(
            Task::Open {
                path: document.snapshot.path().to_path_buf(),
                policy: FilenamePolicy::default(),
                preferences: self.filename_preferences_path.clone(),
                how: super::jobs::OpenAs::Reload,
                mode: self.preferred_view,
                // Revert opens the same file, so it needs no prompt.
                password: document.snapshot.password_for_reopen(),
                // Only an archive that can be saved has changes to revert,
                // and such an archive opens by default, from one file.
                open_as: None,
                sidecars: match (&source, &self.sidecar_files) {
                    (Some(choice), _) => choice.files.clone(),
                    (None, Some((path, files))) if path == document.snapshot.path() => {
                        files.clone()
                    }
                    (None, _) => Vec::new(),
                },
                // The same file, with the memory agreed for it.
                memory: document.agreed_memory(),
            },
            true,
            if source.is_some() {
                "Reading the chosen file…"
            } else {
                "Reverting to the version on disk…"
            },
            context,
        );
        if let Some(ticket) = self.current {
            let reload = match source {
                Some(picked) => Reload::Source(picked),
                None => Reload::Revert(document.source.metadata_revision.clone()),
            };
            self.reloading = Some((ticket, reload));
        }
    }

    /// Install a reverted document and say whether the file had changed.
    pub(super) fn finish_revert(
        &mut self,
        document: Arc<PreparedDocument>,
        rows: Vec<ViewRow>,
        revision: &str,
    ) {
        let changed = document.snapshot.metadata_revision != revision;
        let name = archive_label(document.snapshot.path());
        self.leave_for_reopened_file();
        self.reset_document_view();
        let mode = self.view_mode;
        self.install_document(document, rows, String::new(), mode);
        self.status = if changed {
            format!(
                "Reverted to the current version of {name}, which changed on disk after it was opened."
            )
        } else {
            format!("Reverted to the saved version of {name}.")
        };
    }

    /// The alert the pending transition asks or is about to ask, if any.
    #[cfg(feature = "native-capture")]
    pub(super) fn transition_alert(&self) -> Option<NativeAlert> {
        let prompt = self.transition.as_ref()?.prompt()?;
        let name = self.document.as_ref().map_or_else(
            || "the archive".into(),
            |document| super::nested::level_label(&document.snapshot),
        );
        Some(prompt.native_alert(&name))
    }

    /// Present the pending transition's native alert, attached to the window
    /// where the platform supports it, and apply its answer when it closes.
    pub(super) fn service_transition_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if let Some(pending) = &mut self.transition
            && let Stage::Ask(prompt) = pending.stage
        {
            let name = self.document.as_ref().map_or_else(
                || "the archive".into(),
                |document| super::nested::level_label(&document.snapshot),
            );
            let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
            let alert = NativeAlert {
                appearance: self.appearance,
                ..prompt.native_alert(&name)
            };
            #[cfg(test)]
            super::alert_inventory::record(&alert);
            let future: Pin<Box<dyn Future<Output = Decision> + Send>> =
                if let Some(present) = &mut self.native_alerts {
                    let answer = present(alert, AlertParent::of(parent));
                    Box::pin(async move {
                        let answer = answer.await;
                        if let NativeAlertAnswer::Unavailable(reason) = &answer {
                            eprintln!("arcforge: the native alert could not be shown: {reason}");
                        }
                        prompt.decide_native(&answer)
                    })
                } else {
                    rfd_transition_alert(prompt, &name, parent)
                };
            pending.stage = Stage::Asking {
                prompt,
                future,
                waker,
            };
        }
        let answered = match &mut self.transition {
            Some(PendingTransition {
                stage: Stage::Asking { future, waker, .. },
                ..
            }) => {
                let mut task_context = TaskContext::from_waker(waker);
                match future.as_mut().poll(&mut task_context) {
                    Poll::Ready(decision) => Some(decision),
                    Poll::Pending => None,
                }
            }
            _ => None,
        };
        if let Some(decision) = answered {
            self.answer_transition(decision, context);
        }
    }
}

/// Ask `prompt` with rfd, for a shell without a presenter of its own.
fn rfd_transition_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
    prompt: Prompt,
    name: &str,
    parent: &W,
) -> Pin<Box<dyn Future<Output = Decision> + Send>> {
    let attached = has_window(parent);
    if let Some(reason) = rfd_alert_refusal(attached) {
        eprintln!("arcforge: the native alert could not be shown: {reason}");
        return Box::pin(std::future::ready(Decision::Unavailable));
    }
    // Never a real alert from a test; see `present_alert`.
    if cfg!(test) {
        return Box::pin(std::future::pending());
    }
    let text = prompt.text(name);
    let dialog = rfd::AsyncMessageDialog::new()
        .set_level(MessageLevel::Warning)
        .set_buttons(text.buttons);
    // AppKit shows the title in bold and the description below it. Windows
    // and zenity use the title for the caption.
    let dialog = if cfg!(target_os = "macos") {
        dialog.set_title(text.question).set_description(text.detail)
    } else {
        dialog
            .set_title("ArcForge")
            .set_description(format!("{}\n\n{}", text.question, text.detail))
    };
    let dialog = if attached {
        dialog.set_parent(parent)
    } else {
        dialog
    };
    let shown = dialog.show();
    Box::pin(async move { prompt.decide(&shown.await) })
}

impl NativeAlert {
    /// The action macOS draws in red: the destructive one, apart from
    /// Don't Save in a document's close alert, which AppKit's own close
    /// alert leaves as it is (#503).
    pub fn macos_destructive(&self) -> Option<usize> {
        self.destructive.filter(|_| !self.document_close)
    }

    /// The index of the first action Return chooses, or None when it
    /// chooses Cancel or OK.
    pub fn default_action(&self) -> Option<usize> {
        (!self.loses_data && self.dismiss == Dismiss::Cancel && !self.actions.is_empty())
            .then_some(0)
    }

    /// The label of the button Return chooses, as the Windows task dialog
    /// and the GNOME and KDE alerts mark it: Cancel when the choice loses
    /// data, OK after a report, the first action otherwise.
    pub fn default_label(&self) -> Cow<'static, str> {
        self.default_action().map_or_else(
            || self.dismiss.label().into(),
            |index| self.actions[index].label.clone(),
        )
    }
}

/// The rfd buttons for `alert`, for a shell without a presenter of its own.
/// AppKit puts the first button at the right as the default and the third
/// at the left, so Cancel goes second, next to the default; OK, the default
/// of a report, goes first.
pub(super) fn rfd_buttons(alert: &NativeAlert) -> Option<MessageButtons> {
    let dismiss = alert.dismiss.label().to_owned();
    let labels: Vec<String> = alert
        .actions
        .iter()
        .map(|action| action.label.to_string())
        .collect();
    match (alert.dismiss, labels.as_slice()) {
        (Dismiss::Cancel | Dismiss::KeepWriting, []) => None,
        (Dismiss::Ok | Dismiss::Done, []) => Some(MessageButtons::OkCustom(dismiss)),
        (Dismiss::Ok | Dismiss::Done, [only]) => {
            Some(MessageButtons::OkCancelCustom(dismiss, only.clone()))
        }
        (Dismiss::Cancel | Dismiss::KeepWriting, [only]) => {
            Some(MessageButtons::OkCancelCustom(only.clone(), dismiss))
        }
        (_, [first, second, ..]) if cfg!(target_os = "macos") => Some(
            MessageButtons::YesNoCancelCustom(first.clone(), dismiss, second.clone()),
        ),
        (_, [first, second, ..]) => Some(MessageButtons::YesNoCancelCustom(
            first.clone(),
            second.clone(),
            dismiss,
        )),
    }
}

/// The answer an rfd result stands for. Anything unexpected is Cancel.
pub(super) fn rfd_answer(alert: &NativeAlert, result: &MessageDialogResult) -> NativeAlertAnswer {
    match result {
        MessageDialogResult::Custom(label) => alert
            .actions
            .iter()
            .position(|action| action.label.as_ref() == label.as_str())
            .map_or(NativeAlertAnswer::Cancel, NativeAlertAnswer::Action),
        MessageDialogResult::Ok | MessageDialogResult::Yes
            if alert.dismiss == Dismiss::Cancel && !alert.actions.is_empty() =>
        {
            NativeAlertAnswer::Action(0)
        }
        _ => NativeAlertAnswer::Cancel,
    }
}

/// Whether `parent` gives rfd the window to attach an alert to.
fn has_window<W: HasWindowHandle + HasDisplayHandle + ?Sized>(parent: &W) -> bool {
    parent.window_handle().is_ok() && parent.display_handle().is_ok()
}

/// Why rfd must not show an alert, given whether it has the window to
/// attach it to, or None when it may. An alert belongs to ArcForge's
/// window or process. Without a parent window, rfd's macOS backend shows a
/// CoreFoundation user notification instead of an `NSAlert`: that alert
/// belongs to the system's notification service and stays on screen after
/// ArcForge exits. The macOS shell installs a presenter that never needs
/// rfd; without one, such an alert is unavailable.
pub(super) fn rfd_alert_refusal(has_window: bool) -> Option<&'static str> {
    (cfg!(target_os = "macos") && !has_window)
        .then_some("without a window the alert would belong to the system, not to ArcForge")
}

/// Show `alert` with the shell's presenter, attached to the window where
/// the platform supports it, or else with rfd. None when there is nothing
/// to ask. On macOS rfd only attaches a sheet to the window: without one
/// the answer is `Unavailable`; see [`rfd_alert_refusal`].
pub(super) fn present_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
    presenter: &mut Option<NativeAlertPresenter>,
    alert: NativeAlert,
    parent: &W,
) -> Option<NativeAlertFuture> {
    #[cfg(test)]
    super::alert_inventory::record(&alert);
    if let Some(present) = presenter {
        return Some(present(alert, AlertParent::of(parent)));
    }
    let attached = has_window(parent);
    if let Some(reason) = rfd_alert_refusal(attached) {
        return Some(Box::pin(std::future::ready(
            NativeAlertAnswer::Unavailable(reason.into()),
        )));
    }
    // A test that installs no presenter must never put a real alert on the
    // screen of the machine running it. The test gets an alert that nobody
    // answers instead.
    if cfg!(test) {
        return Some(Box::pin(std::future::pending()));
    }
    let buttons = rfd_buttons(&alert)?;
    // AppKit shows the title in bold and the description below; its alert
    // styles all show the application icon.
    let dialog = rfd::AsyncMessageDialog::new()
        .set_level(match alert.kind {
            AlertKind::Question | AlertKind::Information => MessageLevel::Info,
            AlertKind::Warning | AlertKind::Error => MessageLevel::Warning,
        })
        .set_buttons(buttons)
        .set_title(alert.question.clone())
        .set_description(alert.detail.clone());
    let dialog = if attached {
        dialog.set_parent(parent)
    } else {
        dialog
    };
    let shown = dialog.show();
    Some(Box::pin(async move { rfd_answer(&alert, &shown.await) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(labels: &[&'static str], dismiss: Dismiss) -> NativeAlert {
        NativeAlert {
            question: String::new(),
            detail: String::new(),
            details: None,
            actions: labels
                .iter()
                .map(|label| AlertAction {
                    label: (*label).into(),
                    access_key: 'x',
                })
                .collect(),
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Error,
            dismiss,
            appearance: arcforge_core::settings::Appearance::System,
        }
    }

    /// macOS draws Discard and Revert in red, and leaves Don't Save in the
    /// close alert as AppKit's own close alert does; GNOME marks all three
    /// (#503).
    #[test]
    fn macos_marks_discard_and_revert_but_not_dont_save() {
        let close = Prompt::SaveChanges.native_alert("report.zip");
        assert_eq!(close.destructive, Some(1));
        assert_eq!(close.macos_destructive(), None);
        for prompt in [
            Prompt::Discard {
                source_changed: false,
            },
            Prompt::Revert {
                source_changed: true,
            },
        ] {
            let alert = prompt.native_alert("report.zip");
            assert_eq!(alert.macos_destructive(), Some(0), "{prompt:?}");
            assert_eq!(alert.default_action(), None, "Return keeps the edits");
        }
    }

    #[test]
    fn rfd_buttons_put_cancel_or_ok_where_each_platform_expects_it() {
        let question = alert(&["Scan for Entries", "Show in Finder"], Dismiss::Cancel);
        let Some(MessageButtons::YesNoCancelCustom(first, second, third)) = rfd_buttons(&question)
        else {
            panic!("two actions and Cancel");
        };
        assert_eq!(first, "Scan for Entries");
        if cfg!(target_os = "macos") {
            assert_eq!(
                (second.as_str(), third.as_str()),
                (CANCEL, "Show in Finder")
            );
        } else {
            assert_eq!(
                (second.as_str(), third.as_str()),
                ("Show in Finder", CANCEL)
            );
        }
        assert!(rfd_buttons(&alert(&[], Dismiss::Cancel)).is_none());
        let custom = |label: &str| MessageDialogResult::Custom(label.into());
        assert_eq!(
            rfd_answer(&question, &custom("Show in Finder")),
            NativeAlertAnswer::Action(1)
        );
        assert_eq!(
            rfd_answer(&question, &custom(CANCEL)),
            NativeAlertAnswer::Cancel
        );
        assert_eq!(question.default_action(), Some(0));

        // A report: OK is the default, at the right in AppKit.
        let report = alert(&["Select Damaged Entries"], Dismiss::Ok);
        assert!(matches!(
            rfd_buttons(&report),
            Some(MessageButtons::OkCancelCustom(ok, select))
                if ok == "OK" && select == "Select Damaged Entries"
        ));
        assert_eq!(
            rfd_answer(&report, &MessageDialogResult::Ok),
            NativeAlertAnswer::Cancel
        );
        assert_eq!(
            rfd_answer(&report, &custom("OK")),
            NativeAlertAnswer::Cancel
        );
        assert_eq!(
            rfd_answer(&report, &custom("Select Damaged Entries")),
            NativeAlertAnswer::Action(0)
        );
        assert_eq!(report.default_action(), None);
        assert!(matches!(
            rfd_buttons(&alert(&[], Dismiss::Ok)),
            Some(MessageButtons::OkCustom(ok)) if ok == "OK"
        ));
        assert_eq!(question.default_label(), "Scan for Entries");
        assert_eq!(report.default_label(), "OK");
        // Replace File loses the existing file, so Return keeps it (#434).
        let replace = NativeAlert {
            loses_data: true,
            destructive: Some(0),
            document_close: false,
            ..alert(&["Replace File"], Dismiss::Cancel)
        };
        assert_eq!(replace.default_action(), None);
        assert_eq!(replace.default_label(), CANCEL);
    }

    /// A parent without window or display handles.
    struct NoWindow;

    impl HasWindowHandle for NoWindow {
        fn window_handle(
            &self,
        ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
            Err(raw_window_handle::HandleError::Unavailable)
        }
    }

    impl HasDisplayHandle for NoWindow {
        fn display_handle(
            &self,
        ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
            Err(raw_window_handle::HandleError::Unavailable)
        }
    }

    /// On macOS rfd would show an alert without a window as a system
    /// notification that outlives ArcForge, so it is unavailable instead.
    /// The answer is ready at once: it never reaches the test build's
    /// stand-in for rfd, which nobody answers, nor rfd itself.
    #[test]
    fn without_a_presenter_or_window_a_macos_alert_is_unavailable_and_skips_rfd() {
        assert_eq!(rfd_alert_refusal(true), None);
        assert_eq!(
            rfd_alert_refusal(false).is_some(),
            cfg!(target_os = "macos")
        );
        assert!(!has_window(&NoWindow));
        let mut answer = present_alert(
            &mut None,
            Prompt::SaveChanges.native_alert("report.zip"),
            &NoWindow,
        )
        .expect("an alert with a question");
        let polled = answer
            .as_mut()
            .poll(&mut TaskContext::from_waker(Waker::noop()));
        if cfg!(target_os = "macos") {
            assert!(
                matches!(&polled, Poll::Ready(NativeAlertAnswer::Unavailable(reason))
                    if reason.contains("would belong to the system")),
                "{polled:?}"
            );
        } else {
            assert!(polled.is_pending(), "{polled:?}");
        }
    }

    #[test]
    fn alert_results_map_to_decisions() {
        let save = Prompt::SaveChanges;
        let revert = Prompt::Revert {
            source_changed: false,
        };
        let discard = Prompt::Discard {
            source_changed: true,
        };
        let custom = |label: &str| MessageDialogResult::Custom(label.into());
        assert_eq!(save.decide(&custom(SAVE)), Decision::Save);
        assert_eq!(save.decide(&custom(DONT_SAVE)), Decision::Proceed);
        assert_eq!(save.decide(&custom(CANCEL)), Decision::Cancel);
        assert_eq!(save.decide(&MessageDialogResult::Yes), Decision::Save);
        assert_eq!(save.decide(&MessageDialogResult::No), Decision::Proceed);
        // Windows reports Escape/close plainly even with custom buttons;
        // elsewhere a plain Cancel means the dialog could not be shown.
        assert_eq!(
            save.decide(&MessageDialogResult::Cancel),
            if cfg!(windows) {
                Decision::Cancel
            } else {
                Decision::Unavailable
            }
        );
        assert_eq!(save.decide(&MessageDialogResult::Ok), Decision::Cancel);
        assert_eq!(revert.decide(&custom(REVERT)), Decision::Proceed);
        assert_eq!(revert.decide(&MessageDialogResult::Ok), Decision::Proceed);
        assert_eq!(revert.decide(&custom(CANCEL)), Decision::Cancel);
        assert_eq!(revert.decide(&custom(SAVE)), Decision::Cancel);
        assert_eq!(discard.decide(&custom(DISCARD)), Decision::Proceed);
        assert_eq!(discard.decide(&MessageDialogResult::No), Decision::Cancel);
    }

    #[test]
    fn every_platform_offers_a_cancel_button() {
        for prompt in [
            Prompt::SaveChanges,
            Prompt::Discard {
                source_changed: false,
            },
            Prompt::Revert {
                source_changed: true,
            },
        ] {
            let buttons = prompt.text("a.zip").buttons;
            let has_cancel = match buttons {
                MessageButtons::YesNoCancel | MessageButtons::OkCancel => true,
                MessageButtons::YesNoCancelCustom(a, b, c) => [a, b, c].contains(&CANCEL.into()),
                MessageButtons::OkCancelCustom(_, cancel) => cancel == CANCEL,
                _ => false,
            };
            assert!(has_cancel, "{prompt:?}");
        }
    }

    #[test]
    fn save_alert_labels_name_the_actions_instead_of_yes_and_no() {
        let MessageButtons::YesNoCancelCustom(first, second, third) = Prompt::SaveChanges.buttons()
        else {
            panic!("save alert must label its three actions");
        };
        assert_eq!(first, SAVE);
        assert_eq!(
            (second.as_str(), third.as_str()),
            if cfg!(target_os = "macos") {
                (CANCEL, DONT_SAVE)
            } else {
                (DONT_SAVE, CANCEL)
            }
        );
    }
}
