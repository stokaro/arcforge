//! Running the actions after an archive operation in the window (#64):
//! programs, the move of the sources, the file manager and a notification.
//! `arcforge_core::archive::post_action` decides what may run and checks
//! every source; this module runs it and reports it.
//!
//! The actions run on a thread of their own, not on the window's worker. The
//! worker has one job at a time, and a new one replaces it: a program can run
//! for an hour, and opening the new archive meanwhile would stop it. Several
//! operations can have actions that run at once, each on its own thread.
//!
//! The archive operation has ended by then, and its result stays as it is.
//! The status bar shows what runs, and Stop ends it. Closing the window stops
//! the actions as it stops other work, and waits until they have ended, so
//! that no program and no half-made copy is left behind.

mod text;

use std::collections::VecDeque;
use std::mem::{self, Discriminant};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::task::{Context as TaskContext, Poll, Waker};
use std::time::{Duration, Instant};

use arcforge_core::activity::{self, ActivityEntry, ActivityKind, ActivityOutcome};
use arcforge_core::archive::CancellationToken;
use arcforge_core::archive::post_action::{
    PostActionHost, PostActionOperation, PostActionProgress, PostActionWork, PostActions,
    SourceOutcome, StepOutcome,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::activity_log::Finished;
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::{ArchiveWorkspace, ExtractionState, PickerRepaint};

/// What the platform does for the actions, shared with the thread they run
/// on.
pub type SharedPostActionHost = Arc<dyn PostActionHost + Send + Sync>;

/// Actions that end sooner show no progress: on macOS the status bar would
/// appear and vanish at once.
const SHOWN_AFTER: Duration = Duration::from_millis(400);
/// How often progress of one kind reaches the window.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// How long a window that is gone waits for the actions it stopped. Ending a
/// program and what it started takes up to a second.
const STOP_ON_EXIT: Duration = Duration::from_secs(3);

const fn try_again() -> &'static str {
    if cfg!(windows) {
        "Try again"
    } else {
        "Try Again"
    }
}

#[derive(Default)]
pub(super) struct PostActionRuns {
    running: Vec<Run>,
    /// Failures, and stops that left something to look at, which wait for
    /// their alert, the oldest first.
    failed: VecDeque<Failure>,
    asking: Option<Asking>,
    /// The archive in the window was one of the sources that moved: where it
    /// was, and where it is now unless it is in the Trash.
    moved: Option<(PathBuf, Option<PathBuf>)>,
}

/// The actions after one operation, on their thread.
struct Run {
    archives: String,
    cancel: CancellationToken,
    messages: mpsc::Receiver<Message>,
    /// What runs now.
    work: Option<String>,
    began: Instant,
    started: u64,
}

enum Message {
    Work(String),
    Ended {
        actions: Box<PostActions>,
        moved: Vec<MovedSource>,
    },
}

/// A source this run moved and its destination, if it was not trashed.
struct MovedSource {
    source: PathBuf,
    destination: Option<PathBuf>,
    remember_destination: bool,
}

struct Failure {
    alert: NativeAlert,
    actions: Box<PostActions>,
}

struct Asking {
    failure: Failure,
    future: NativeAlertFuture,
    waker: Waker,
}

impl Run {
    fn shown(&self) -> bool {
        self.began.elapsed() >= SHOWN_AFTER
    }

    fn status(&self) -> String {
        if self.cancel.is_cancelled() {
            return format!("Stopping the actions after {}…", self.archives);
        }
        match &self.work {
            Some(work) => format!("After {}: {work}…", self.archives),
            None => format!("Running the actions after {}…", self.archives),
        }
    }
}

impl PostActionRuns {
    pub(super) fn can_stop(&self) -> bool {
        self.running.iter().any(|run| !run.cancel.is_cancelled())
    }

    /// Whether the status bar has something to say about them.
    pub(super) fn progress_shown(&self) -> bool {
        self.running.iter().any(Run::shown)
    }

    pub(super) fn alert_on_screen(&self) -> bool {
        self.asking.is_some()
    }

    /// An alert about failed actions has not been shown yet.
    pub(super) fn has_failed(&self) -> bool {
        !self.failed.is_empty()
    }

    /// The status of the newest actions, shown or not yet.
    #[cfg(test)]
    pub(super) fn progress_text(&self) -> String {
        self.running.last().map(Run::status).unwrap_or_default()
    }
}

impl Drop for PostActionRuns {
    /// A window that goes without asking, such as at the end of the session,
    /// leaves no program behind.
    fn drop(&mut self) {
        for run in &self.running {
            run.cancel.cancel();
        }
        let deadline = Instant::now() + STOP_ON_EXIT;
        for run in &self.running {
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                // Disconnected once the thread has ended.
                if run.messages.recv_timeout(left).is_err() {
                    break;
                }
            }
        }
    }
}

impl ArchiveWorkspace {
    /// What the platform does for the actions after an archive operation.
    /// Without a desktop there is nothing, and a plan is refused before the
    /// work.
    pub fn post_action_host(&self) -> Option<SharedPostActionHost> {
        self.help.desktop.as_ref()?.post_actions()
    }

    /// Keep the actions after a new archive until its result is shown. This
    /// comes before the window forgets that the user canceled the work.
    pub(super) fn hold_creation_actions(&mut self) {
        let creation = self.new_archive.as_ref();
        let canceled = creation.is_some_and(|creation| creation.cancel_requested);
        self.hold_actions(self.creation_actions(), canceled);
    }

    /// The same for an extraction.
    pub(super) fn hold_extraction_actions(&mut self) {
        let canceled = matches!(
            self.extraction.state,
            ExtractionState::Running {
                cancel_requested: true,
                ..
            }
        );
        let request = self.extraction.request.as_ref();
        let actions = request.and_then(|request| request.after.as_ref()?.take());
        self.hold_actions(actions, canceled);
    }

    /// The actions of an extraction that ended in the background (#46).
    pub(super) fn hold_background_actions(&mut self, actions: Option<PostActions>, canceled: bool) {
        self.hold_actions(actions, canceled);
    }

    fn hold_actions(&mut self, mut actions: Option<PostActions>, canceled: bool) {
        // The cancel came too late for the operation, not for these.
        if let Some(actions) = actions.as_mut().filter(|_| canceled) {
            actions.cancel();
        }
        self.actions_ready.extend(actions);
    }

    /// Run the actions of an operation that succeeded. Its own result is
    /// shown and logged already, and nothing here changes it.
    pub fn run_post_actions(&mut self, actions: PostActions, context: &egui::Context) {
        if actions.report().steps.is_empty() {
            return;
        }
        if actions.is_refused() {
            self.post_actions_ended(Box::new(actions), Vec::new(), activity::now(), context);
        } else {
            self.start_post_actions(Box::new(actions), false, context);
        }
    }

    /// Start every action, or with `again` those that were not done.
    fn start_post_actions(
        &mut self,
        mut actions: Box<PostActions>,
        again: bool,
        context: &egui::Context,
    ) {
        let archives = text::archives(&actions);
        let Some(host) = self.post_action_host() else {
            self.error = Some(format!(
                "The actions after {archives} cannot run on this desktop. Nothing was moved."
            ));
            return;
        };
        let (sender, messages) = mpsc::channel();
        let cancel = CancellationToken::new();
        let work_cancel = cancel.clone();
        let repaint = context.clone();
        let access = self.access.clone();
        let spawned = std::thread::Builder::new()
            .name("arcforge-actions".into())
            .spawn(move || {
                let _held = access.hold(actions.paths());
                let before = gone(&actions);
                let mut gate = Gate::default();
                let mut progress = |sample: PostActionProgress| {
                    if gate.passes(&sample) {
                        let _ = sender.send(Message::Work(text::progress(&sample.work)));
                        repaint.request_repaint();
                    }
                };
                if again {
                    for step in actions.retryable() {
                        actions.retry(step, &*host, &work_cancel, &mut progress);
                    }
                } else {
                    actions.run(&*host, &work_cancel, &mut progress);
                }
                let moved = gone(&actions)
                    .into_iter()
                    .filter(|source| !before.contains(source))
                    .map(|(source, destination)| MovedSource {
                        source,
                        remember_destination: destination
                            .as_deref()
                            .is_some_and(super::preferences::remember_recent_path),
                        destination,
                    })
                    .collect();
                let _ = sender.send(Message::Ended { actions, moved });
                repaint.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.post_actions.running.push(Run {
                    archives,
                    cancel,
                    messages,
                    work: None,
                    began: Instant::now(),
                    started: activity::now(),
                });
                context.request_repaint_after(SHOWN_AFTER);
            }
            Err(error) => {
                self.error = Some(format!(
                    "The actions after {archives} could not start: {error}. Nothing was moved."
                ));
            }
        }
    }

    /// Stop the actions the status bar shows; with several, the next Stop
    /// ends the others.
    pub(super) fn stop_post_actions(&mut self) {
        let mut running = self.post_actions.running.iter().rev();
        if let Some(run) = running.find(|run| !run.cancel.is_cancelled()) {
            run.cancel.cancel();
        }
    }

    /// Whether the window has to stay open: actions still run, which this
    /// stops, or the user has not seen yet what became of some.
    pub(super) fn hold_for_post_actions(&mut self) -> bool {
        for run in &self.post_actions.running {
            run.cancel.cancel();
        }
        !self.post_actions.running.is_empty() || !self.post_actions.failed.is_empty()
    }

    pub(super) fn poll_post_actions(&mut self, context: &egui::Context) {
        let mut index = 0;
        while let Some(run) = self.post_actions.running.get_mut(index) {
            match run.messages.try_recv() {
                Ok(Message::Work(work)) => run.work = Some(work),
                Ok(Message::Ended { actions, moved }) => {
                    let run = self.post_actions.running.remove(index);
                    self.post_actions_ended(actions, moved, run.started, context);
                }
                Err(mpsc::TryRecvError::Empty) => index += 1,
                Err(mpsc::TryRecvError::Disconnected) => {
                    let run = self.post_actions.running.remove(index);
                    self.error = Some(format!(
                        "The actions after {} ended unexpectedly. Look where its sources are.",
                        run.archives
                    ));
                }
            }
        }
        self.follow_moved_archive(context);
    }

    fn post_actions_ended(
        &mut self,
        actions: Box<PostActions>,
        moved: Vec<MovedSource>,
        started: u64,
        context: &egui::Context,
    ) {
        for MovedSource {
            source: from,
            destination: to,
            remember_destination,
        } in moved
        {
            let there = |path: &Path| {
                path.strip_prefix(&from).ok().map(|rest| {
                    // Joining nothing would add a separator to the path of a file.
                    to.as_ref().map(|to| match rest.as_os_str().is_empty() {
                        true => to.clone(),
                        false => to.join(rest),
                    })
                })
            };
            if let Some(document) = &self.document
                && let Some(now) = there(document.snapshot.path())
            {
                self.post_actions.moved = Some((document.snapshot.path().to_owned(), now));
            }
            self.change_recent_archives(
                super::RecentArchiveChange::Relocated {
                    source: from,
                    destination: to.filter(|_| remember_destination),
                },
                context,
            );
        }
        let report = actions.report();
        let failed = report
            .steps
            .iter()
            .any(|step| matches!(step.outcome, StepOutcome::Failed { .. }));
        let outcome = if report.succeeded() {
            self.status = text::success(&actions);
            ActivityOutcome::Completed
        } else if failed {
            self.status = text::failure(&actions);
            ActivityOutcome::Failed
        } else {
            self.status = text::stopped(&actions);
            ActivityOutcome::Canceled
        };
        self.record_activity(Finished::new(
            ActivityEntry {
                kind: ActivityKind::PostActions,
                #[cfg(target_os = "macos")]
                retained: None,
                outcome,
                source: match actions.operation() {
                    PostActionOperation::Extract => actions.archives().first().cloned(),
                    _ => None,
                },
                destination: match (actions.operation(), actions.archives()) {
                    (PostActionOperation::Extract, _) => None,
                    (_, [only]) => Some(only.clone()),
                    _ => None,
                },
                started,
                finished: activity::now(),
                summary: String::new(),
                warnings: Vec::new(),
                report: text::log(&actions).join("\n"),
            },
            actions.hides_names(),
        ));
        // A stop is no news to the user, but a source that could not go, or
        // a copy that is left, is.
        if failed || text::for_attention(&actions) != 0 {
            let alert = self.post_action_alert(self.status.clone(), &actions);
            self.post_actions
                .failed
                .push_back(Failure { alert, actions });
        }
    }

    fn post_action_alert(&self, question: String, actions: &PostActions) -> NativeAlert {
        NativeAlert {
            question,
            detail: text::problems(actions),
            details: Some(text::log(actions).join("\n")),
            actions: (!actions.retryable().is_empty())
                .then(|| AlertAction {
                    label: try_again().into(),
                    access_key: 'T',
                })
                .into_iter()
                .collect(),
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Warning,
            dismiss: Dismiss::Ok,
            appearance: self.appearance,
            close_requested: None,
        }
    }

    /// The archive in the window moved with the sources. Show it where it is
    /// now, or nothing once it is in the Trash, as the Move menu does.
    fn follow_moved_archive(&mut self, context: &egui::Context) {
        if self.post_actions.moved.is_none() || !self.workspace_idle() {
            return;
        }
        let Some((from, to)) = self.post_actions.moved.take() else {
            return;
        };
        let shown = self
            .document
            .as_ref()
            .map(|document| document.snapshot.path());
        if shown != Some(&*from) {
            return;
        }
        let label = super::archive_label(&from);
        if self.has_unsaved_changes() {
            // Closing it would lose the changes the user made meanwhile.
            // Reopen keeps them once the file is there again.
            self.source_changed = true;
            self.error = Some(match to {
                Some(to) => format!(
                    "{label} was moved to {} as you asked. To keep your changes, move it back and choose Reopen.",
                    to.parent().map(super::archive_label).unwrap_or_default()
                ),
                None => format!(
                    "{label} is in {} as you asked. To keep your changes, put it back and choose Reopen.",
                    super::relocation::TRASH_NAME
                ),
            });
            return;
        }
        let status = self.status.clone();
        match to {
            Some(to) => {
                #[cfg(not(target_os = "macos"))]
                {
                    self.relocated_status = Some(status);
                }
                self.open_document(to, context);
                #[cfg(target_os = "macos")]
                {
                    self.relocated_status = self.current.map(|ticket| (ticket, status));
                }
            }
            None => {
                self.close_document();
                self.status = status;
            }
        }
    }

    /// Show the alert about actions that failed, once nothing else asks the
    /// user for something.
    pub(super) fn service_post_action_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if self.post_actions.asking.is_none()
            && self.workspace_idle()
            && let Some(failure) = self.post_actions.failed.pop_front()
        {
            let alert = failure.alert.clone();
            match present_alert(&mut self.native_alerts, alert, parent) {
                Some(future) => {
                    self.post_actions.asking = Some(Asking {
                        failure,
                        future,
                        waker: Waker::from(Arc::new(PickerRepaint(context.clone()))),
                    });
                }
                None => self.error = Some(told(&failure.alert)),
            }
        }
        let Some(asking) = &mut self.post_actions.asking else {
            return;
        };
        let mut task = TaskContext::from_waker(&asking.waker);
        let Poll::Ready(answer) = asking.future.as_mut().poll(&mut task) else {
            return;
        };
        let Some(Asking { failure, .. }) = self.post_actions.asking.take() else {
            return;
        };
        match answer {
            NativeAlertAnswer::Action(_) => {
                self.start_post_actions(failure.actions, true, context);
            }
            NativeAlertAnswer::Cancel => {}
            NativeAlertAnswer::Unavailable(reason) => {
                eprintln!("arcforge: the native alert could not be shown: {reason}");
                self.error = Some(told(&failure.alert));
            }
        }
    }

    /// The running actions in the status bar, with their own Stop: a job of
    /// the worker can run at the same time.
    pub(super) fn post_action_row(&mut self, ui: &mut egui::Ui) {
        let mut shown = self.post_actions.running.iter().rev();
        let Some(run) = shown.find(|run| run.shown()) else {
            return;
        };
        let status = run.status();
        ui.spinner();
        let stop = egui::Button::new("Stop").small();
        if ui
            .add_enabled(self.post_actions.can_stop(), stop)
            .on_hover_text("Stop the actions after the archive")
            .clicked()
        {
            self.stop_post_actions();
        }
        ui.small(&status).on_hover_text(&status);
        ui.separator();
    }
}

/// The whole alert as one line of the window, when no alert can be shown.
fn told(alert: &NativeAlert) -> String {
    format!("{} {}", alert.question, alert.detail.replace('\n', " "))
}

/// The sources that are not where they were, with their new path unless they
/// are in the Trash.
fn gone(actions: &PostActions) -> Vec<(PathBuf, Option<PathBuf>)> {
    let steps = actions.report().steps.iter();
    steps
        .flat_map(|step| &step.sources)
        .filter_map(|source| match &source.outcome {
            SourceOutcome::Trashed { .. } => Some((source.path.clone(), None)),
            SourceOutcome::Moved { destination, .. } => {
                Some((source.path.clone(), Some(destination.clone())))
            }
            SourceOutcome::Kept { .. } => None,
        })
        .collect()
}

/// Lets a sample through when it is about other work than the last one, and
/// otherwise only every [`PROGRESS_EVERY`].
#[derive(Default)]
struct Gate {
    last: Option<(Discriminant<PostActionWork>, Instant)>,
}

impl Gate {
    fn passes(&mut self, sample: &PostActionProgress) -> bool {
        let kind = mem::discriminant(&sample.work);
        let now = Instant::now();
        if self
            .last
            .is_some_and(|(last, at)| last == kind && now - at < PROGRESS_EVERY)
        {
            return false;
        }
        self.last = Some((kind, now));
        true
    }
}
