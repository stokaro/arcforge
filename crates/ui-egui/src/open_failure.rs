//! Say why a file did not open, from its content, and offer only the next
//! steps that can work for it (#150): Scan for Entries for a ZIP without a
//! usable end or directory, Open in Default App for a file that is not an
//! archive ArcForge reads, and showing the file in the file manager.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{ArchiveError, OpenDiagnosis, diagnose_open};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use rfd::{MessageButtons, MessageDialogResult, MessageLevel};

use super::jobs::Task;
use super::lifecycle::{AlertAction, NativeAlert, NativeAlertAnswer};
use super::open_with::Applications;
use super::{ArchiveWorkspace, PickerRepaint, archive_label};

/// A file that did not open, and why.
#[derive(Clone, Debug)]
pub(super) struct OpenFailed {
    pub path: PathBuf,
    pub diagnosis: OpenDiagnosis,
    /// The document generation the failure belongs to. Opening or
    /// reverting anything since makes the alert's Scan for Entries stale.
    pub generation: u64,
}

impl OpenFailed {
    /// Read the file's start and end to say why it did not open. Blocking;
    /// called on the worker.
    pub(super) fn new(path: &Path, error: &ArchiveError) -> Self {
        Self {
            path: path.to_owned(),
            diagnosis: diagnose_open(path, error),
            generation: 0,
        }
    }

    fn name(&self) -> String {
        archive_label(&self.path)
    }

    /// The steps that can work for this file, the most useful first.
    /// Open in Default App needs the platform's application lists, since it
    /// goes by what the file contains, not by its name.
    pub(super) fn actions(&self, can_reveal: bool, can_list: bool) -> Vec<FailureAction> {
        let failure = &self.diagnosis.failure;
        let mut actions = Vec::new();
        if failure.can_scan() {
            actions.push(FailureAction::ScanEntries);
        }
        if can_list && failure.type_example().is_some() {
            actions.push(FailureAction::OpenInDefaultApp);
        }
        if can_reveal {
            actions.push(FailureAction::Reveal);
        }
        actions
    }

    pub(super) fn native_alert(
        &self,
        actions: &[FailureAction],
        appearance: arcforge_core::settings::Appearance,
    ) -> NativeAlert {
        NativeAlert {
            question: self.diagnosis.failure.summary(&self.name()),
            detail: self.diagnosis.failure.explanation(),
            details: Some(self.diagnosis.technical.clone()),
            actions: actions.iter().map(|action| action.alert_action()).collect(),
            loses_data: false,
            appearance,
        }
    }
}

/// A step the alert offers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FailureAction {
    /// List the entries from their local headers, read-only.
    ScanEntries,
    /// Hand the file to the usual application for what it contains: a PDF
    /// named "report.zip" goes to the PDF viewer, not to the archiver its
    /// name points at.
    OpenInDefaultApp,
    /// Show the file in Finder, Explorer or the file manager.
    Reveal,
}

impl FailureAction {
    /// The button label in each platform's capitalization and wording:
    /// title case on macOS and GNOME, sentence case on Windows, and each
    /// file manager's own name for showing a file.
    pub(super) fn label(self) -> &'static str {
        let windows = cfg!(target_os = "windows");
        match self {
            Self::ScanEntries if windows => "Scan for entries",
            Self::ScanEntries => "Scan for Entries",
            Self::OpenInDefaultApp if windows => "Open in default app",
            Self::OpenInDefaultApp => "Open in Default App",
            Self::Reveal if cfg!(target_os = "macos") => "Show in Finder",
            Self::Reveal if windows => "Open file location",
            Self::Reveal => "Show in Folder",
        }
    }

    fn alert_action(self) -> AlertAction {
        AlertAction {
            label: self.label(),
            access_key: match self {
                Self::ScanEntries => 'S',
                Self::OpenInDefaultApp => 'O',
                Self::Reveal if cfg!(target_os = "windows") => 'l',
                Self::Reveal => 'F',
            },
        }
    }
}

const CANCEL: &str = "Cancel";

/// Open `path` with the usual application for files like `example`
/// ("document.pdf"), whatever the file's own name says, so a PDF named
/// "report.zip" does not go back to an archiver. ArcForge itself is never
/// chosen. Blocking; called off the event loop.
pub(super) fn open_by_content(
    applications: &dyn Applications,
    path: &Path,
    example: &str,
) -> Result<(), String> {
    let listed: Vec<_> = applications
        .list(example)?
        .into_iter()
        .filter(|application| application.name != "ArcForge")
        .collect();
    let chosen = listed
        .iter()
        .find(|application| application.default)
        .or_else(|| listed.first())
        .ok_or("no application on this computer opens this kind of file")?;
    applications.open(path, example, chosen)
}

/// The rfd buttons for `actions`, for a shell without a native presenter.
/// AppKit puts the first button at the right as the default and the third
/// at the left, so Cancel goes second, next to the default.
fn buttons(actions: &[FailureAction]) -> Option<MessageButtons> {
    match actions {
        [] => None,
        [only] => Some(MessageButtons::OkCancelCustom(
            only.label().into(),
            CANCEL.into(),
        )),
        [first, second, ..] if cfg!(target_os = "macos") => {
            Some(MessageButtons::YesNoCancelCustom(
                first.label().into(),
                CANCEL.into(),
                second.label().into(),
            ))
        }
        [first, second, ..] => Some(MessageButtons::YesNoCancelCustom(
            first.label().into(),
            second.label().into(),
            CANCEL.into(),
        )),
    }
}

/// The action an rfd result stands for; None is Cancel or no answer.
fn chosen(actions: &[FailureAction], result: &MessageDialogResult) -> Option<FailureAction> {
    match result {
        MessageDialogResult::Custom(label) => actions
            .iter()
            .copied()
            .find(|action| action.label() == label),
        MessageDialogResult::Ok | MessageDialogResult::Yes => actions.first().copied(),
        _ => None,
    }
}

type Answer = Pin<Box<dyn Future<Output = Option<FailureAction>> + Send>>;

/// The alert waiting to be shown, or on screen.
pub(super) enum Pending {
    Ask(Box<OpenFailed>),
    Asking {
        failed: Box<OpenFailed>,
        future: Answer,
        waker: Waker,
    },
}

impl ArchiveWorkspace {
    /// The file did not open: say why in the window and ask what to do next.
    /// An alert already on screen stays; the window then explains the newer
    /// failure without a second alert.
    pub(super) fn report_open_failure(&mut self, mut failed: OpenFailed) {
        failed.generation = self.generation;
        let failure = &failed.diagnosis.failure;
        self.status = failure.summary(&failed.name());
        self.error = Some(format!(
            "{} Technical detail: {}",
            failure.explanation(),
            failed.diagnosis.technical
        ));
        if !self.failure_actions(&failed).is_empty()
            && !matches!(self.open_failure, Some(Pending::Asking { .. }))
        {
            self.open_failure = Some(Pending::Ask(Box::new(failed)));
        }
    }

    /// Another document is being opened: an alert not yet shown is no
    /// longer wanted. One on screen stays until answered, and its Scan for
    /// Entries is then ignored as stale.
    pub(super) fn forget_open_failure(&mut self) {
        if matches!(self.open_failure, Some(Pending::Ask(_))) {
            self.open_failure = None;
        }
    }

    /// The alert about a file that did not open, if one is waiting.
    #[cfg(any(test, feature = "native-capture"))]
    pub(super) fn open_failure_alert(&self) -> Option<NativeAlert> {
        let failed = match self.open_failure.as_ref()? {
            Pending::Ask(failed) | Pending::Asking { failed, .. } => failed,
        };
        let actions = self.failure_actions(failed);
        Some(failed.native_alert(&actions, self.appearance))
    }

    /// The alert has been presented and has not closed yet.
    #[cfg(feature = "native-capture")]
    pub(super) fn open_failure_on_screen(&self) -> bool {
        matches!(self.open_failure, Some(Pending::Asking { .. }))
    }

    /// Present the alert attached to the window where the platform supports
    /// it, and act on the answer when it closes.
    pub(super) fn service_open_failure_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if matches!(self.open_failure, Some(Pending::Ask(_)))
            && let Some(Pending::Ask(failed)) = self.open_failure.take()
        {
            let actions = self.failure_actions(&failed);
            let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
            let future: Answer = if let Some(present) = &mut self.native_alerts {
                let answer = present(
                    failed.native_alert(&actions, self.appearance),
                    parent.window_handle().ok().map(|handle| handle.as_raw()),
                );
                Box::pin(async move {
                    match answer.await {
                        NativeAlertAnswer::Action(index) => actions.get(index).copied(),
                        NativeAlertAnswer::Cancel => None,
                        NativeAlertAnswer::Unavailable(reason) => {
                            eprintln!("arcforge: the native alert could not be shown: {reason}");
                            None
                        }
                    }
                })
            } else if let Some(buttons) = buttons(&actions) {
                // AppKit shows the title in bold and the description below.
                let dialog = rfd::AsyncMessageDialog::new()
                    .set_level(MessageLevel::Warning)
                    .set_buttons(buttons)
                    .set_title(failed.diagnosis.failure.summary(&failed.name()))
                    .set_description(failed.diagnosis.failure.explanation());
                let dialog = if parent.window_handle().is_ok() && parent.display_handle().is_ok() {
                    dialog.set_parent(parent)
                } else {
                    dialog
                };
                let shown = dialog.show();
                Box::pin(async move { chosen(&actions, &shown.await) })
            } else {
                return;
            };
            self.open_failure = Some(Pending::Asking {
                failed,
                future,
                waker,
            });
        }
        let answered = match &mut self.open_failure {
            Some(Pending::Asking { future, waker, .. }) => {
                match future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
                    Poll::Ready(action) => Some(action),
                    Poll::Pending => None,
                }
            }
            _ => None,
        };
        if let Some(action) = answered
            && let Some(Pending::Asking { failed, .. }) = self.open_failure.take()
        {
            self.answer_open_failure(&failed, action, context);
        }
    }

    pub(super) fn answer_open_failure(
        &mut self,
        failed: &OpenFailed,
        action: Option<FailureAction>,
        context: &egui::Context,
    ) {
        let name = failed.name();
        match action {
            None => {}
            Some(FailureAction::ScanEntries) => {
                // Scanning replaces the document. Only the failed open's own
                // empty window may be replaced, never an archive opened
                // while the alert was up.
                if failed.generation != self.generation || self.document.is_some() {
                    self.status = format!("“{name}” was not scanned: another archive was opened.");
                    return;
                }
                if !self.workspace_idle() {
                    self.status =
                        format!("“{name}” was not scanned: wait for the current task to finish.");
                    return;
                }
                if !self.next_generation() {
                    return;
                }
                self.document = None;
                self.rows.clear();
                self.reset_document_view();
                self.submit(
                    Task::Open {
                        path: failed.path.clone(),
                        policy: self.policy.clone(),
                        preferences: self.filename_preferences_path.clone(),
                        how: super::jobs::OpenAs::Scan,
                    },
                    true,
                    &format!("Scanning “{name}” for entries…"),
                    context,
                );
            }
            Some(FailureAction::OpenInDefaultApp) => {
                let (Some(example), Some(open_with)) =
                    (failed.diagnosis.failure.type_example(), &self.open_with)
                else {
                    return;
                };
                let applications = Arc::clone(&open_with.provider);
                let path = failed.path.clone();
                self.on_helper_thread("arcforge-open", context, move || {
                    open_by_content(&*applications, &path, example)
                        .map_err(|error| format!("“{name}” could not be opened: {error}"))
                });
            }
            Some(FailureAction::Reveal) => {
                let Some(desktop) = self.help.desktop.clone() else {
                    return;
                };
                let path = failed.path.clone();
                self.on_helper_thread("arcforge-reveal", context, move || {
                    desktop
                        .reveal(&path)
                        .map_err(|error| format!("“{name}” could not be shown: {error}"))
                });
            }
        }
    }

    fn failure_actions(&self, failed: &OpenFailed) -> Vec<FailureAction> {
        failed.actions(self.help.desktop.is_some(), self.open_with.is_some())
    }

    /// Run a desktop hand-off off the event loop; its error, if any, comes
    /// back through the Help results.
    fn on_helper_thread(
        &mut self,
        name: &str,
        context: &egui::Context,
        work: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) {
        let sender = self.help.sender.clone();
        let context = context.clone();
        let spawned = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                if let Err(error) = work() {
                    let _ = sender.send(error);
                    context.request_repaint();
                }
            });
        if let Err(error) = spawned {
            self.error = Some(format!("ArcForge could not start a thread: {error}"));
        }
    }

    /// Once a scan's entries are shown, say what they are.
    pub(super) fn describe_recovered(&mut self) {
        let Some(document) = &self.document else {
            return;
        };
        if document.snapshot.capabilities().format.id != "zip-recovered" {
            return;
        }
        let count = document.snapshot.entries.len();
        self.status = format!(
            "{} recovered from “{}” · Read-only; extract what you need",
            if count == 1 {
                "1 entry".to_owned()
            } else {
                format!("{count} entries")
            },
            archive_label(document.snapshot.path())
        );
        self.error = Some(document.snapshot.warnings.join(" "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfd_buttons_put_cancel_where_each_platform_expects_it() {
        let actions = [FailureAction::ScanEntries, FailureAction::Reveal];
        let Some(MessageButtons::YesNoCancelCustom(first, second, third)) = buttons(&actions)
        else {
            panic!("two actions and Cancel");
        };
        assert_eq!(first, FailureAction::ScanEntries.label());
        if cfg!(target_os = "macos") {
            assert_eq!(
                (second.as_str(), third.as_str()),
                (CANCEL, FailureAction::Reveal.label())
            );
        } else {
            assert_eq!(
                (second.as_str(), third.as_str()),
                (FailureAction::Reveal.label(), CANCEL)
            );
        }
        assert!(buttons(&[]).is_none());
        assert_eq!(
            chosen(
                &actions,
                &MessageDialogResult::Custom(FailureAction::Reveal.label().into())
            ),
            Some(FailureAction::Reveal)
        );
        assert_eq!(
            chosen(&actions, &MessageDialogResult::Custom(CANCEL.into())),
            None
        );
    }
}
