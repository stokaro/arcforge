//! Document transitions: Open, Close Archive, Close Window (and Quit), and
//! Revert to Saved. A document with staged edits asks first in a native
//! alert. Save continues the transition only after the save succeeds; a
//! failed or cancelled save, or a cancelled Save panel, keeps the document.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{ArchiveCapability, FilenamePolicy};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use rfd::{MessageButtons, MessageDialogResult, MessageLevel};

use super::jobs::{PreparedDocument, SaveDestination, Task, ViewMode, ViewRow};
use super::{ArchiveWorkspace, PickerRepaint, archive_label};

/// What the user asked to do with the current document.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Transition {
    Open(PathBuf),
    CloseArchive,
    CloseWindow,
    /// Reload the archive from disk. The document and its undo history stay
    /// until the reload succeeds.
    Revert,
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
    fn kept(&self) -> &'static str {
        match self {
            Self::Open(_) => "did not open the other archive",
            Self::CloseArchive | Self::Revert => "kept the archive open",
            Self::CloseWindow => "kept the window open",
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
}

pub(super) enum Stage {
    /// Waiting for the shell to present the native alert.
    Ask(Prompt),
    /// The native alert is on screen.
    Asking {
        prompt: Prompt,
        future: Pin<Box<dyn Future<Output = MessageDialogResult> + Send>>,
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
        };
        AlertText {
            question,
            detail,
            buttons: self.buttons(),
        }
    }

    fn buttons(self) -> MessageButtons {
        let affirmative = match self {
            Self::SaveChanges => None,
            Self::Discard { .. } => Some(DISCARD),
            Self::Revert { .. } => Some(REVERT),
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
                return if self == Self::SaveChanges {
                    Decision::Save
                } else {
                    Decision::Proceed
                };
            }
            MessageDialogResult::No if self == Self::SaveChanges => return Decision::Proceed,
            MessageDialogResult::Ok if self != Self::SaveChanges => return Decision::Proceed,
            _ => return Decision::Cancel,
        };
        match (self, label) {
            (Self::SaveChanges, SAVE) => Decision::Save,
            (Self::SaveChanges, DONT_SAVE)
            | (Self::Discard { .. }, DISCARD)
            | (Self::Revert { .. }, REVERT) => Decision::Proceed,
            _ => Decision::Cancel,
        }
    }
}

impl ArchiveWorkspace {
    /// A transition waits for the user's answer.
    #[cfg(feature = "native-capture")]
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
        if self.transition.is_some() {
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
        !self.source_changed
            && self.document.as_ref().is_some_and(|document| {
                document
                    .snapshot
                    .capabilities()
                    .supports(ArchiveCapability::SaveCopy)
            })
    }

    fn run_transition(&mut self, transition: Transition, context: &egui::Context) {
        match transition {
            Transition::Open(path) => self.open_document(path, context),
            Transition::CloseArchive => self.close_document(),
            Transition::CloseWindow => {
                self.close_document();
                context.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Transition::Revert => self.revert_document(context),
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
            Decision::Cancel => {}
            Decision::Unavailable => {
                // Without a way to ask, repeating the action is the explicit
                // choice; otherwise the window could not be closed at all.
                self.alert_unavailable = Some(self.generation);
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
        if self.saving.is_some()
            || self.native_picker_pending()
            || !self
                .transition
                .as_ref()
                .is_some_and(PendingTransition::saving)
        {
            return;
        }
        let pending = self.transition.take().expect("checked above");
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
    fn revert_document(&mut self, context: &egui::Context) {
        let Some(document) = self.document.clone() else {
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
            },
            true,
            "Reverting to the version on disk…",
            context,
        );
        if let Some(ticket) = self.current {
            self.reverting = Some((ticket, document.source.metadata_revision.clone()));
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
        self.reset_document_view();
        self.install_document(document, rows, String::new(), ViewMode::Outline);
        self.status = if changed {
            format!(
                "Reverted to the current version of {name}, which changed on disk after it was opened."
            )
        } else {
            format!("Reverted to the saved version of {name}.")
        };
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
                |document| archive_label(document.snapshot.path()),
            );
            let text = prompt.text(&name);
            let dialog = rfd::AsyncMessageDialog::new()
                .set_level(MessageLevel::Warning)
                .set_buttons(text.buttons);
            // AppKit shows the title in bold and the description below it.
            // Windows and zenity use the title for the window caption.
            let dialog = if cfg!(target_os = "macos") {
                dialog.set_title(text.question).set_description(text.detail)
            } else {
                dialog
                    .set_title("ArcForge")
                    .set_description(format!("{}\n\n{}", text.question, text.detail))
            };
            let dialog = if parent.window_handle().is_ok() && parent.display_handle().is_ok() {
                dialog.set_parent(parent)
            } else {
                dialog
            };
            pending.stage = Stage::Asking {
                prompt,
                future: Box::pin(dialog.show()),
                waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
            };
        }
        let answered = match &mut self.transition {
            Some(PendingTransition {
                stage:
                    Stage::Asking {
                        prompt,
                        future,
                        waker,
                    },
                ..
            }) => {
                let mut task_context = TaskContext::from_waker(waker);
                match future.as_mut().poll(&mut task_context) {
                    Poll::Ready(result) => Some(prompt.decide(&result)),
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

#[cfg(test)]
mod tests {
    use super::*;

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
