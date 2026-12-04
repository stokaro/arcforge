//! Say why a file did not open, from its content, and offer only the next
//! steps that can work for it (#150): Scan for Entries for a ZIP without a
//! usable end or directory, Open in Default App for a file that is not an
//! archive ArcForge reads, and showing the file in the file manager. A file
//! with an archive that does not start it, or with more than one, is opened
//! as the one the user chooses (#53).

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::source::Interpretation;
use arcforge_core::archive::{ArchiveError, OpenDiagnosis, OpenFailure, diagnose_open};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::jobs::Task;
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, present_alert,
};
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
    /// The interpretation the failed open was asked for, which a password
    /// retry keeps.
    pub open_as: Option<String>,
}

impl OpenFailed {
    /// Read the file's start and end to say why it did not open. Blocking;
    /// called on the worker.
    pub(super) fn new(path: &Path, error: &ArchiveError) -> Self {
        Self {
            path: path.to_owned(),
            diagnosis: diagnose_open(path, error),
            generation: 0,
            open_as: None,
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
        // One button per way to read the file, in detection order. AppKit's
        // alert has room for two beside Cancel; a third interpretation, or
        // a second of the same format, is named in the text and can be
        // chosen with the CLI's --open-as.
        if let OpenFailure::InterpretationRequired { interpretations } = failure {
            for (index, interpretation) in interpretations.iter().enumerate() {
                let label = open_as_label(interpretation);
                if actions.len() < MAX_ACTIONS
                    && actions
                        .iter()
                        .all(|action: &FailureAction| action.label() != label)
                {
                    actions.push(FailureAction::OpenAs { index, label });
                }
            }
        }
        if failure.can_scan() {
            actions.push(FailureAction::ScanEntries);
        }
        if can_list && failure.type_example().is_some() {
            actions.push(FailureAction::OpenInDefaultApp);
        }
        if can_reveal && actions.len() < MAX_ACTIONS {
            actions.push(FailureAction::Reveal);
        }
        actions
    }

    /// The interpretation an Open As button stands for.
    fn interpretation(&self, index: usize) -> Option<&Interpretation> {
        match &self.diagnosis.failure {
            OpenFailure::InterpretationRequired { interpretations } => interpretations.get(index),
            _ => None,
        }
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
            close_requested: None,
            loses_data: false,
            destructive: None,
            kind: AlertKind::Error,
            dismiss: Dismiss::Cancel,
            appearance,
        }
    }
}

/// The most buttons an alert has besides Cancel: AppKit's alert, as rfd
/// shows it, has room for two.
const MAX_ACTIONS: usize = 2;

/// The Open As button for `interpretation`, in each platform's
/// capitalization.
fn open_as_label(interpretation: &Interpretation) -> &'static str {
    match interpretation.format.as_str() {
        "zip" => "Open as ZIP",
        "rar" => "Open as RAR",
        _ if cfg!(target_os = "windows") => "Open as archive",
        _ => "Open as Archive",
    }
}

/// A step the alert offers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FailureAction {
    /// Open the file as the interpretation at `index` of the failure's
    /// list, read-only when the archive does not start the file.
    OpenAs { index: usize, label: &'static str },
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
            Self::OpenAs { label, .. } => label,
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
                Self::OpenAs { label, .. } => label.chars().last().unwrap_or('O'),
                Self::ScanEntries => 'S',
                Self::OpenInDefaultApp => 'O',
                Self::Reveal if cfg!(target_os = "windows") => 'l',
                Self::Reveal => 'F',
            },
        }
    }
}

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
        .list(example, None)?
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
        // A file whose list of entries is encrypted opens with its
        // password: ask for it, or again after a wrong one, instead of
        // reporting a failure.
        let retry = match failed.diagnosis.failure {
            OpenFailure::PasswordRequired { .. } => Some(None),
            OpenFailure::WrongPassword { evidence } => {
                Some(Some(super::password_prompt::Retry::Wrong(evidence)))
            }
            _ => None,
        };
        if let Some(retry) = retry
            && self.native_passwords.is_some()
        {
            self.ask_password(
                super::password_prompt::Purpose::Open {
                    path: failed.path,
                    generation: failed.generation,
                    open_as: failed.open_as,
                },
                retry,
            );
            return;
        }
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
        if self.native_picker.is_none()
            && matches!(self.open_failure, Some(Pending::Ask(_)))
            && let Some(Pending::Ask(failed)) = self.open_failure.take()
        {
            let actions = self.failure_actions(&failed);
            let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
            let alert = failed.native_alert(&actions, self.appearance);
            let Some(answer) = present_alert(&mut self.native_alerts, alert, parent) else {
                return;
            };
            let future: Answer = Box::pin(async move {
                match answer.await {
                    NativeAlertAnswer::Action(index) => actions.get(index).copied(),
                    NativeAlertAnswer::Cancel => None,
                    NativeAlertAnswer::Unavailable(reason) => {
                        eprintln!("arcforge: the native alert could not be shown: {reason}");
                        None
                    }
                }
            });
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

    /// Opens `path` read-only through the local-header scan, replacing the
    /// empty window. The caller checks that nothing else is open or running.
    pub(super) fn scan_for_entries(&mut self, path: PathBuf, context: &egui::Context) {
        if !self.next_generation() {
            return;
        }
        self.end_document();
        let name = archive_label(&path);
        self.document = None;
        self.rows.clear();
        self.reset_document_view();
        self.submit(
            Task::Open {
                path,
                policy: self.policy.clone(),
                preferences: self.filename_preferences_path.clone(),
                how: super::jobs::OpenAs::Scan,
                mode: self.view_mode,
                password: None,
                open_as: None,
            },
            true,
            &format!("Scanning “{name}” for entries…"),
            context,
        );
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
            Some(FailureAction::OpenAs { index, .. }) => {
                let Some(interpretation) = failed.interpretation(index) else {
                    return;
                };
                // Like Scan for Entries, this replaces only the failed
                // open's own empty window.
                if failed.generation != self.generation || self.document.is_some() {
                    self.status = format!("“{name}” was not opened: another archive was opened.");
                    return;
                }
                if !self.workspace_idle() {
                    self.status =
                        format!("“{name}” was not opened: wait for the current task to finish.");
                    return;
                }
                self.open_document_with(
                    failed.path.clone(),
                    None,
                    Some(interpretation.id.clone()),
                    context,
                );
            }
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
                self.scan_for_entries(failed.path.clone(), context);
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
