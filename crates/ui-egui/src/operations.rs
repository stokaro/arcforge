//! The window's side of queued operations (#46): what each job was started
//! for, how its result is shown, and its progress in the status bar.
//!
//! A job keeps the document it was started on. Its result is shown for that
//! document even after the window opened another or staged an edit, but it
//! changes the window's state (verdicts, selections, alerts) only while that
//! document and its generation are still the open ones.

use std::collections::HashMap;
use std::sync::Arc;

use arcforge_core::archive::{ArchiveError, CancellationToken};
use arcforge_core::jobs::{Claims, JobId, JobKind, JobOutcome, JobState, ProgressView};

use super::jobs::{Completed, PreparedDocument, Reply, Request, Task, Ticket};
use super::queue::JobQueue;
use super::{ArchiveWorkspace, ExtractionRequest, format_bytes};

/// What a job was started for.
pub(super) enum Operation {
    Test {
        document: Arc<PreparedDocument>,
        /// The archive's name, as the window shows it.
        label: String,
    },
    Extract {
        label: String,
        request: Box<ExtractionRequest>,
        /// A check of the destination, which lists the items in the way
        /// before anything is written.
        check: bool,
        /// The sheet no longer presents it.
        background: bool,
        #[cfg(feature = "native-capture")]
        capture_checkpoint: Option<Arc<super::native_capture::DestinationCheck>>,
    },
}

impl Operation {
    /// The request's task. The same inputs run it again after the user
    /// answered its question.
    fn task(&self) -> Task {
        match self {
            Self::Test { document, .. } => Task::Integrity {
                document: Arc::clone(document),
                hash_entry: None,
            },
            Self::Extract {
                request,
                check: true,
                #[cfg(feature = "native-capture")]
                capture_checkpoint,
                ..
            } => {
                let request = request.as_ref().clone();
                Task::PreviewExtraction {
                    document: request.document,
                    selection: request.selection,
                    folders: request.folders,
                    destination: request.destination,
                    options: request.options,
                    filter: request.filter,
                    after: request.after,
                    #[cfg(feature = "native-capture")]
                    capture_checkpoint: capture_checkpoint.clone(),
                }
            }
            Self::Extract { request, .. } => {
                let request = request.as_ref().clone();
                Task::Extract {
                    document: request.document,
                    selection: request.selection,
                    folders: request.folders,
                    destination: request.destination,
                    options: request.options,
                    filter: request.filter,
                    after: request.after,
                }
            }
        }
    }

    fn kind(&self) -> JobKind {
        match self {
            Self::Test { .. } => JobKind::Test,
            Self::Extract { .. } => JobKind::Extract,
        }
    }

    fn label(&self) -> &str {
        match self {
            Self::Test { label, .. } | Self::Extract { label, .. } => label,
        }
    }

    /// The document it reads, which a memory question is about.
    fn document(&self) -> &Arc<PreparedDocument> {
        match self {
            Self::Test { document, .. } => document,
            Self::Extract { request, .. } => &request.document,
        }
    }
}

/// A job that has not ended, as the Activity window lists it.
pub(super) struct OperationRow {
    pub id: JobId,
    pub kind: JobKind,
    pub archive: String,
    pub queued: std::time::SystemTime,
    pub state: JobState,
    pub progress: String,
    pub title: String,
}

/// The jobs and what they were started for.
#[derive(Default)]
pub(super) struct Operations {
    pub queue: Option<JobQueue>,
    started: HashMap<JobId, (Ticket, Operation)>,
}

impl Operations {
    pub fn is_idle(&self) -> bool {
        self.queue.as_ref().is_none_or(JobQueue::is_idle)
    }

    /// Whether a job runs or waits for its turn, rather than for the user.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.queue.as_ref().is_some_and(JobQueue::busy)
    }

    pub fn state(&self, id: JobId) -> Option<JobState> {
        self.queue.as_ref()?.state(id)
    }

    /// The test of `document` that has not ended.
    pub fn test_of(&self, document: &Arc<PreparedDocument>) -> Option<JobId> {
        self.started
            .iter()
            .find_map(|(id, (_, operation))| match operation {
                Operation::Test {
                    document: tested, ..
                } => Arc::ptr_eq(tested, document).then_some(*id),
                Operation::Extract { .. } => None,
            })
    }

    /// The jobs that have not ended, for the Activity window: the job, its
    /// kind, the archive it is about, when it was queued, and a line about
    /// its state and progress.
    pub fn rows(&self) -> Vec<OperationRow> {
        let Some(queue) = &self.queue else {
            return Vec::new();
        };
        queue
            .active()
            .map(|(scheduled, job)| {
                let archive = self
                    .started
                    .get(&scheduled.id)
                    .map(|(_, operation)| operation.label().to_owned())
                    .unwrap_or_default();
                OperationRow {
                    id: scheduled.id,
                    kind: scheduled.kind,
                    archive,
                    queued: job.queued(),
                    state: scheduled.state,
                    progress: state_text(scheduled.state, job.view()),
                    title: scheduled.title.clone(),
                }
            })
            .collect()
    }

    /// The extraction of job `id` goes on without the sheet.
    pub fn move_to_background(&mut self, id: JobId) {
        if let Some((_, Operation::Extract { background, .. })) = self.started.get_mut(&id) {
            *background = true;
        }
    }

    /// The jobs that would conflict with `claims`.
    pub fn conflicting(&self, claims: &Claims) -> Vec<JobId> {
        self.queue
            .as_ref()
            .map(|queue| queue.conflicting(claims))
            .unwrap_or_default()
    }
}

impl ArchiveWorkspace {
    /// Queue `operation`. Returns the job, or why it was refused.
    pub(super) fn submit_operation(
        &mut self,
        operation: Operation,
        title: &str,
        claims: Claims,
        context: &egui::Context,
    ) -> Result<(JobId, Ticket), String> {
        let Some(request) = self.request.checked_add(1) else {
            return Err("Request limit reached; close and reopen the archive.".into());
        };
        self.request = request;
        let ticket = Ticket {
            generation: self.generation,
            request,
        };
        let task = operation.task();
        let running = super::activity_log::Running::new(ticket, &task);
        let request = Request {
            ticket,
            cancel: CancellationToken::new(),
            order: self.list_order,
            zip_write_profile: self.zip_write_profile,
            task,
        };
        let queue = self
            .operations
            .queue
            .get_or_insert_with(|| JobQueue::new(context.clone(), Default::default()));
        let id = queue
            .submit(operation.kind(), title, claims, request)
            .map_err(|full| full.to_string())?;
        if let Some(running) = running {
            self.activity.queued(running);
        }
        self.operations.started.insert(id, (ticket, operation));
        context.request_repaint();
        Ok((id, ticket))
    }

    /// Run job `id` again after its question was answered.
    pub(super) fn resume_operation(&mut self, id: JobId) {
        let Some((ticket, operation)) = self.operations.started.get(&id) else {
            return;
        };
        let request = Request {
            ticket: *ticket,
            cancel: CancellationToken::new(),
            order: self.list_order,
            zip_write_profile: self.zip_write_profile,
            task: operation.task(),
        };
        if let Some(queue) = &mut self.operations.queue {
            queue.rerun(id, request);
        }
    }

    /// The question of job `id` was declined or dropped. Its last run has
    /// ended, so the job ends too, as canceled.
    pub(super) fn drop_operation(&mut self, id: JobId) {
        let Some((ticket, _)) = self.operations.started.remove(&id) else {
            return;
        };
        let reply = Reply {
            ticket,
            result: Err(ArchiveError::Cancelled),
        };
        if let Some(finished) = self.activity.queued_finished(&reply) {
            self.record_activity(finished);
        }
        if let Some(queue) = &mut self.operations.queue {
            queue.end(id, JobOutcome::Canceled);
        }
    }

    pub(super) fn cancel_operation(&mut self, id: JobId) {
        if let Some(queue) = &mut self.operations.queue {
            queue.cancel(id);
        }
    }

    /// Stop every job and say whether the window must wait for them. A job
    /// that waits for the user ends at once.
    pub(super) fn hold_for_operations(&mut self) -> bool {
        if self.cancel_extraction_job() {
            self.extraction.open = true;
        }
        let waiting: Vec<JobId> = self
            .operations
            .started
            .keys()
            .copied()
            .filter(|id| self.operations.state(*id) == Some(JobState::WaitingForInput))
            .collect();
        for id in waiting {
            self.drop_operation(id);
        }
        if let Some(queue) = &mut self.operations.queue {
            queue.cancel_all();
        }
        !self.operations.is_idle()
    }

    /// Take the jobs' progress and results.
    pub(super) fn poll_operations(&mut self) {
        let Some(queue) = &mut self.operations.queue else {
            return;
        };
        let replies = queue.poll();
        // The extraction the sheet presents shows its progress and asks its
        // questions there. The others' reports only feed their meters; a
        // question that needs the sheet is dropped, which ends the job.
        let ids: Vec<JobId> = self.operations.started.keys().copied().collect();
        for id in ids {
            let Some(report) = self
                .operations
                .queue
                .as_mut()
                .and_then(|queue| queue.take_report(id))
            else {
                continue;
            };
            let Some(ticket) = self
                .extraction_ticket()
                .filter(|_| self.presents_extraction(id))
            else {
                continue;
            };
            match report {
                super::jobs::JobProgress::Extraction(sample) => {
                    self.show_extraction_progress(sample);
                }
                super::jobs::JobProgress::ExtractionReview(request) => {
                    self.receive_extraction_review(ticket, *request);
                }
                _ => {}
            }
        }
        for (id, reply) in replies {
            self.apply_operation(id, reply);
        }
    }

    /// The presented extraction's review was answered: its job goes on.
    pub(super) fn extraction_answered(&mut self) {
        if let (Some((id, _)), Some(queue)) = (self.extraction.job, &mut self.operations.queue) {
            queue.answered(id);
        }
    }

    fn apply_operation(&mut self, id: JobId, reply: Reply) {
        let Some((ticket, operation)) = self.operations.started.remove(&id) else {
            return;
        };
        let presented = matches!(
            operation,
            Operation::Extract {
                background: false,
                ..
            }
        ) && self.presents_extraction(id);
        let stopping = self.operation_stopping(id);
        // Work that stopped before decoding for memory asks whether it may
        // take it, and runs again with the same inputs if the user agrees.
        // The job keeps its place meanwhile. One question at a time: a
        // second job that needs memory meanwhile ends with the reason. The
        // presented extraction asks as the sheet always did.
        if !presented
            && let Some((needed, limit)) = super::memory_prompt::needed(&reply.result)
            && !self.memory_prompt_on_screen()
        {
            let document = Arc::clone(operation.document());
            self.operations.started.insert(id, (ticket, operation));
            if let Some(queue) = &mut self.operations.queue {
                queue.waits(id);
            }
            self.ask_memory_for(
                document,
                needed,
                limit,
                super::password_prompt::Resume::Job(id),
            );
            return;
        }
        let finished = self.activity.queued_finished(&reply);
        let (outcome, over) = match operation {
            Operation::Test { document, label } => (
                self.finish_test_job(ticket, &document, &label, reply.result),
                true,
            ),
            Operation::Extract { .. } if presented => {
                let outcome = outcome_of(&reply.result);
                let over = self.apply_extraction_result(ticket, reply.result);
                (if over { outcome } else { JobOutcome::Canceled }, over)
            }
            Operation::Extract { request, .. } => {
                let outcome =
                    self.finish_background_extraction(Some(&request), stopping, &reply.result);
                (outcome, true)
            }
        };
        if over && let Some(finished) = finished {
            self.record_activity(finished);
        }
        if let Some(queue) = &mut self.operations.queue {
            queue.end(id, outcome);
        }
    }

    fn finish_test_job(
        &mut self,
        ticket: Ticket,
        document: &Arc<PreparedDocument>,
        label: &str,
        result: Result<Completed, ArchiveError>,
    ) -> JobOutcome {
        let open = ticket.generation == self.generation
            && self
                .document
                .as_ref()
                .is_some_and(|open| Arc::ptr_eq(open, document));
        match result {
            // A test that found damage did its work: the finding is its
            // result.
            Ok(Completed::Tested(report)) if open => {
                let mut result = Some(Ok(Completed::Tested(report)));
                // A password the test showed to be wrong is forgotten.
                self.apply_password_reply(ticket, &mut result);
                if let Some(Ok(Completed::Tested(report))) = result {
                    self.finish_test(*report);
                }
                JobOutcome::Completed
            }
            Ok(Completed::Tested(report)) => {
                self.status = super::testing::status_line(&report, label);
                JobOutcome::Completed
            }
            Err(error) => {
                if open {
                    self.test_failed(&error);
                } else {
                    self.test_failed_elsewhere(label, &error);
                }
                if error == ArchiveError::Cancelled {
                    JobOutcome::Canceled
                } else {
                    JobOutcome::Failed
                }
            }
            Ok(_) => JobOutcome::Failed,
        }
    }

    /// The jobs in the status bar: a spinner, Stop, and the job's progress,
    /// or how many run, which opens the Activity window that lists them.
    pub(super) fn operations_row(&mut self, ui: &mut egui::Ui) {
        let Some(queue) = &self.operations.queue else {
            return;
        };
        let presented = self.extraction.job.map(|(id, _)| id);
        let lines: Vec<(JobId, JobState, String)> = queue
            .active()
            .filter(|(scheduled, _)| Some(scheduled.id) != presented)
            .map(|(scheduled, job)| {
                (
                    scheduled.id,
                    scheduled.state,
                    progress_line(&scheduled.title, scheduled.state, job.view()),
                )
            })
            .collect();
        let Some((first, state, line)) = lines.first().cloned() else {
            return;
        };
        ui.spinner();
        if lines.len() == 1 {
            let stop = egui::Button::new("Stop").small();
            if ui
                .add_enabled(state != JobState::Cancelling, stop)
                .on_hover_text("Stop this operation")
                .clicked()
            {
                if state == JobState::WaitingForInput {
                    self.drop_operation(first);
                } else {
                    self.cancel_operation(first);
                }
            }
            ui.small(&line).on_hover_text(&line);
        } else {
            let all = lines
                .iter()
                .map(|(_, _, line)| line.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if ui
                .small_button(format!("{} Operations…", lines.len()))
                .on_hover_text(all)
                .clicked()
            {
                self.open_activity(None);
            }
        }
        ui.separator();
    }
}

/// How a reply ends its job.
fn outcome_of(result: &Result<Completed, ArchiveError>) -> JobOutcome {
    match result {
        Ok(Completed::Extraction(report)) => match report.status {
            arcforge_core::archive::ExtractionStatus::Completed => JobOutcome::Completed,
            arcforge_core::archive::ExtractionStatus::Cancelled => JobOutcome::Canceled,
            arcforge_core::archive::ExtractionStatus::Failed => JobOutcome::Failed,
        },
        Ok(_) => JobOutcome::Completed,
        Err(ArchiveError::Cancelled) => JobOutcome::Canceled,
        Err(_) => JobOutcome::Failed,
    }
}

/// One job in a line: what it does, how far it is, and how fast.
pub(super) fn progress_line(title: &str, state: JobState, view: Option<&ProgressView>) -> String {
    format!("{title} · {}", state_text(state, view))
}

/// A job's state, and its progress while it runs.
pub(super) fn state_text(state: JobState, view: Option<&ProgressView>) -> String {
    match state {
        JobState::Running => view.map_or_else(|| "Running…".into(), progress_text),
        state => state.label().into(),
    }
}

/// How far a job is: a percentage only of a known total, the bytes it
/// handled, the measured speed, and the time left only where the meter
/// trusts it.
pub(super) fn progress_text(view: &ProgressView) -> String {
    let mut text = match (view.fraction, view.total) {
        (Some(fraction), Some(total)) => format!(
            "{} {}% · {} of {}",
            view.phase,
            (fraction * 100.0).floor() as u32,
            format_bytes(view.done),
            format_bytes(total)
        ),
        _ => format!("{} · {}", view.phase, format_bytes(view.done)),
    };
    if let Some(rate) = view.throughput {
        text.push_str(&format!(" · {}/s", format_bytes(rate)));
    }
    if let Some(remaining) = view.remaining {
        text.push_str(" · ");
        text.push_str(&remaining_text(remaining));
    }
    if let Some(entry) = &view.entry {
        text.push_str(" · ");
        text.push_str(entry);
    }
    text
}

fn remaining_text(remaining: std::time::Duration) -> String {
    let seconds = remaining.as_secs();
    match seconds {
        0..=59 => "less than a minute left".into(),
        60..=3599 => {
            let minutes = seconds.div_ceil(60);
            format!(
                "about {minutes} minute{} left",
                if minutes == 1 { "" } else { "s" }
            )
        }
        _ => format!(
            "about {} h {} min left",
            seconds / 3600,
            (seconds % 3600) / 60
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn view(total: Option<u64>, remaining: Option<Duration>) -> ProgressView {
        ProgressView {
            phase: "Testing".into(),
            done: 512 * 1024,
            total,
            fraction: total.map(|total| (512.0 * 1024.0) / total as f64),
            entry: Some("docs/a.txt".into()),
            throughput: Some(1024 * 1024),
            remaining,
            elapsed: Duration::from_secs(6),
        }
    }

    #[test]
    fn a_known_total_shows_a_percentage_and_an_unknown_one_does_not() {
        let known = progress_text(&view(Some(1024 * 1024), Some(Duration::from_secs(90))));
        assert!(known.starts_with("Testing 50% · "), "{known}");
        assert!(known.contains("/s"), "{known}");
        assert!(known.contains("about 2 minutes left"), "{known}");
        assert!(known.ends_with("docs/a.txt"), "{known}");

        let unknown = progress_text(&view(None, None));
        assert!(!unknown.contains('%'), "{unknown}");
        assert!(!unknown.contains("left"), "{unknown}");
    }

    #[test]
    fn a_line_names_a_state_that_is_not_running() {
        assert_eq!(
            progress_line("Test “a.zip”", JobState::Queued, None),
            "Test “a.zip” · Queued"
        );
        assert_eq!(
            progress_line("Test “a.zip”", JobState::WaitingForInput, None),
            "Test “a.zip” · Waiting for you"
        );
        assert_eq!(
            progress_line("Test “a.zip”", JobState::Running, None),
            "Test “a.zip” · Running…"
        );
    }
}
