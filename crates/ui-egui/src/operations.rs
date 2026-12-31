//! The window's side of queued operations (#46): what each job was started
//! for, how its result is shown, and its progress in the status bar.
//!
//! A job keeps the document it was started on. Its result is shown for that
//! document even after the window opened another or staged an edit, but it
//! changes the window's state (verdicts, selections, alerts) only while that
//! document and its generation are still the open ones.

use std::collections::HashMap;
use std::sync::Arc;

use arcforge_core::archive::{
    ArchiveError, ArchivePassword, CancellationToken, EntryId, ExtractionPreview, PasswordStatus,
};
use arcforge_core::jobs::{
    Claims, JobConcurrency, JobId, JobKind, JobOutcome, JobState, ProgressView,
};

use super::extraction_metadata::MacMetadataAnswer;
use super::jobs::{Completed, PreparedDocument, Reply, Request, Task, Ticket};
use super::password_prompt::{Purpose, Retry};
#[cfg(target_os = "macos")]
use super::password_prompt::{Source, StoreNote};
use super::queue::JobQueue;
use super::{ArchiveWorkspace, ExtractionDialog, ExtractionRequest, ExtractionState, format_bytes};

struct PasswordCheck {
    entry: Option<EntryId>,
    #[cfg(target_os = "macos")]
    keychain: KeychainCheck,
}

/// Keep consent with the candidate submitted to this job. The document
/// may have another password by the time the window handles the result.
#[cfg(target_os = "macos")]
enum KeychainCheck {
    Saved(arcforge_core::archive::credentials::StoreKind, u64),
    Remember(ArchivePassword),
    Session,
}

#[cfg(target_os = "macos")]
pub(super) struct ExtractionKeychain {
    original: Option<Source>,
    note: Option<StoreNote>,
}

#[cfg(target_os = "macos")]
impl ExtractionKeychain {
    pub(super) fn new(workspace: &ArchiveWorkspace) -> Self {
        let original = workspace
            .password_source
            .filter(|(token, _)| *token == workspace.document_token)
            .map(|(_, source)| source);
        Self {
            original,
            note: None,
        }
    }
}

enum ExtractionQuestion {
    Recheck,
    Held(Box<super::held_extraction::Request>),
    Preview(Box<ExtractionPreview>),
    #[cfg(target_os = "macos")]
    Paths {
        plan: Box<ExtractionPreview>,
        held: Option<super::held_extraction::Held>,
    },
    Password {
        entry: Option<EntryId>,
        retry: Option<Retry>,
    },
    CheckingPassword(PasswordCheck),
    Review {
        conflicts: Box<super::extract_into::Conflicts>,
        held: Option<super::held_extraction::Held>,
    },
}

/// What a job was started for.
pub(super) enum Operation {
    Test {
        document: Arc<PreparedDocument>,
        /// The archive's name, as the window shows it.
        label: String,
    },
    /// The test of an archive dropped on Test in the Drop Bar (#103).
    TestFile {
        path: std::path::PathBuf,
        label: String,
    },
    Extract {
        #[cfg(target_os = "macos")]
        keychain: ExtractionKeychain,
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
    /// A reviewed conversion of an archive to a new one.
    Convert {
        label: String,
        request: Box<super::conversion::Request>,
    },
    /// A new archive. Its inputs are taken once: a creation that stopped
    /// is started again from New Archive, not run again.
    Create {
        label: String,
        task: Option<Box<Task>>,
    },
    /// The extraction of cut or copied rows for other windows and
    /// applications (#55).
    Transfer {
        label: String,
        task: Option<Box<Task>>,
    },
}

impl Operation {
    /// The request's task. The same inputs run it again after the user
    /// answered its question; a creation has none left.
    fn task(&mut self) -> Option<Task> {
        Some(match self {
            Self::Test { document, .. } => Task::Integrity {
                document: Arc::clone(document),
                hash_entry: None,
            },
            Self::TestFile { path, .. } => Task::TestFile { path: path.clone() },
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
                    ask_mac_metadata: request.mac_metadata == MacMetadataAnswer::Wanted,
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
                    ask_mac_metadata: request.mac_metadata == MacMetadataAnswer::Wanted,
                    filter: request.filter,
                    after: request.after,
                }
            }
            Self::Convert { request, .. } => Task::ConvertArchive(request.as_ref().clone()),
            Self::Create { task, .. } => *task.take()?,
            Self::Transfer { task, .. } => match task.as_deref()? {
                Task::PrepareTransfer {
                    document,
                    selection,
                    folders,
                    outgoing,
                    items,
                } => Task::PrepareTransfer {
                    document: Arc::clone(document),
                    selection: selection.clone(),
                    folders: folders.clone(),
                    outgoing: Arc::clone(outgoing),
                    items: items.clone(),
                },
                _ => return None,
            },
        })
    }

    fn kind(&self) -> JobKind {
        match self {
            Self::Test { .. } | Self::TestFile { .. } => JobKind::Test,
            Self::Extract { .. } | Self::Transfer { .. } => JobKind::Extract,
            Self::Convert { .. } => JobKind::Convert,
            Self::Create { .. } => JobKind::Create,
        }
    }

    fn label(&self) -> &str {
        match self {
            Self::Test { label, .. }
            | Self::TestFile { label, .. }
            | Self::Extract { label, .. }
            | Self::Convert { label, .. }
            | Self::Create { label, .. }
            | Self::Transfer { label, .. } => label,
        }
    }

    /// Keep a private child archive out of the running row, detail,
    /// clipboard and status bar, as in the completed Activity entry.
    #[cfg(target_os = "macos")]
    fn protected_title(&mut self) -> Option<String> {
        let source = &self.document()?.source;
        if !source.inside_encrypted_layer() {
            return None;
        }
        let outer = super::archive_label(source.path());
        let title = format!("{} an archive inside “{outer}”", self.kind().label());
        match self {
            Self::Test { label, .. }
            | Self::Extract { label, .. }
            | Self::Convert { label, .. }
            | Self::Transfer { label, .. } => *label = outer,
            Self::Create { .. } | Self::TestFile { .. } => return None,
        }
        Some(title)
    }

    /// The document it reads, which a memory question is about.
    fn document(&self) -> Option<&Arc<PreparedDocument>> {
        match self {
            Self::Test { document, .. } => Some(document),
            Self::Extract { request, .. } => Some(&request.document),
            Self::Convert { request, .. } => Some(&request.document),
            Self::Create { .. } | Self::TestFile { .. } => None,
            Self::Transfer { task, .. } => match task.as_deref()? {
                Task::PrepareTransfer { document, .. } => Some(document),
                _ => None,
            },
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
    pub concurrency: JobConcurrency,
    started: HashMap<JobId, (Ticket, Operation)>,
    extraction_questions: HashMap<JobId, ExtractionQuestion>,
}

impl Operations {
    #[cfg(target_os = "macos")]
    pub(super) fn activity_store_note(&self, id: JobId) -> Option<StoreNote> {
        let (_, Operation::Extract { keychain, .. }) = self.started.get(&id)? else {
            return None;
        };
        keychain.note
    }

    #[cfg(target_os = "macos")]
    pub(super) fn set_activity_store_note(&mut self, id: JobId, note: Option<StoreNote>) {
        if let Some((_, Operation::Extract { keychain, .. })) = self.started.get_mut(&id) {
            keychain.note = note;
        }
    }

    pub fn set_concurrency(&mut self, choice: JobConcurrency) {
        self.concurrency = choice;
        if let Some(queue) = &mut self.queue {
            queue.set_concurrency(choice);
        }
    }

    pub fn is_idle(&self) -> bool {
        self.queue.as_ref().is_none_or(JobQueue::is_idle)
    }

    /// Whether a job runs or waits for its turn, rather than for the user.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.queue.as_ref().is_some_and(JobQueue::busy)
    }

    /// The name of a new archive that is written or waits for its turn.
    pub fn creating(&self) -> Option<String> {
        #[cfg(not(target_os = "macos"))]
        let mut started = self.started.values();
        // Closing can cancel the read after publication. Retire a pending
        // Stop Writing question even while the reader is still stopping.
        #[cfg(target_os = "macos")]
        let mut started = self
            .started
            .iter()
            .filter_map(|(id, job)| (!self.queue.as_ref()?.opening_created(*id)).then_some(job));
        started.find_map(|(_, operation)| match operation {
            Operation::Create { label, .. } => Some(label.clone()),
            _ => None,
        })
    }

    pub fn state(&self, id: JobId) -> Option<JobState> {
        self.queue.as_ref()?.state(id)
    }

    pub fn has_extraction_questions(&self) -> bool {
        self.extraction_questions
            .keys()
            .any(|id| self.has_extraction_question(*id))
    }

    pub fn has_extraction_question(&self, id: JobId) -> bool {
        self.state(id) == Some(JobState::WaitingForInput)
            && self.extraction_questions.get(&id).is_some_and(|question| {
                !matches!(question, ExtractionQuestion::CheckingPassword(_))
            })
    }

    /// The test of `document` that has not ended.
    pub fn test_of(&self, document: &Arc<PreparedDocument>) -> Option<JobId> {
        self.started
            .iter()
            .find_map(|(id, (_, operation))| match operation {
                Operation::Test {
                    document: tested, ..
                } => Arc::ptr_eq(tested, document).then_some(*id),
                _ => None,
            })
    }

    /// The conversion of `document` that has not ended.
    pub fn conversion_of(&self, document: &Arc<PreparedDocument>) -> Option<JobId> {
        self.started
            .iter()
            .find_map(|(id, (_, operation))| match operation {
                Operation::Convert { request, .. } => {
                    Arc::ptr_eq(&request.document, document).then_some(*id)
                }
                _ => None,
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
                let progress = match (
                    scheduled.state,
                    self.extraction_questions.get(&scheduled.id),
                ) {
                    (JobState::WaitingForInput, Some(ExtractionQuestion::Password { .. })) => {
                        "Waiting for password".into()
                    }
                    (JobState::Running, Some(ExtractionQuestion::CheckingPassword(_))) => {
                        "Checking password…".into()
                    }
                    (state, _) => state_text(state, Some(job)),
                };
                let title = scheduled.title.clone();
                #[cfg(target_os = "macos")]
                let title = if scheduled.state == JobState::WaitingForInput
                    && let Some((_, Operation::Extract { request, .. })) =
                        self.started.get(&scheduled.id)
                    && !request.document.source.inside_encrypted_layer()
                {
                    format!(
                        "{title}\nDestination · {}",
                        super::native_path::display(&request.destination)
                    )
                } else {
                    title
                };
                OperationRow {
                    id: scheduled.id,
                    kind: scheduled.kind,
                    archive,
                    queued: job.queued(),
                    state: scheduled.state,
                    progress,
                    title,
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
        mut operation: Operation,
        title: &str,
        claims: Claims,
        context: &egui::Context,
    ) -> Result<(JobId, Ticket), String> {
        #[cfg(target_os = "macos")]
        let protected = operation.protected_title();
        #[cfg(target_os = "macos")]
        let title = protected.as_deref().unwrap_or(title);
        let Some(request) = self.request.checked_add(1) else {
            return Err("Request limit reached; close and reopen the archive.".into());
        };
        self.request = request;
        let ticket = Ticket {
            generation: self.generation,
            request,
        };
        let task = operation
            .task()
            .ok_or("The operation has nothing left to run.")?;
        let running = super::activity_log::Running::new(ticket, &task);
        let request = self.operation_request(ticket, task);
        let queue = self.operations.queue.get_or_insert_with(|| {
            let mut queue = JobQueue::new(context.clone(), Default::default(), self.access.clone());
            queue.set_concurrency(self.operations.concurrency);
            queue
        });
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
        if let Some(request) = self.original_operation_request(id)
            && let Some(queue) = &mut self.operations.queue
        {
            queue.rerun(id, request);
            if self.presents_extraction(id) {
                self.begin_extraction_progress(self.extraction.checking);
                self.status = "Resuming extraction…".into();
            }
        }
    }

    fn original_operation_request(&mut self, id: JobId) -> Option<Request> {
        let (ticket, operation) = self.operations.started.get_mut(&id)?;
        let ticket = *ticket;
        let Some(task) = operation.task() else {
            self.drop_operation(id);
            return None;
        };
        Some(self.operation_request(ticket, task))
    }

    fn retry_operation(&mut self, id: JobId, claims: Option<Claims>) -> bool {
        self.original_operation_request(id).is_some_and(|request| {
            self.operations
                .queue
                .as_mut()
                .is_some_and(|queue| queue.requeue(id, claims, request))
        })
    }

    fn operation_request(&self, ticket: Ticket, task: Task) -> Request {
        Request {
            ticket,
            cancel: CancellationToken::new(),
            order: self.list_order,
            zip_write_profile: self.zip_write_profile,
            edition: self.edition(),
            task,
        }
    }

    pub(super) fn can_present_background_extraction_review(&self) -> bool {
        !self.extraction.open
            && !self.native_picker_pending()
            && !self.password_pending()
            && !self.modal_archive_alert_pending()
    }

    /// Ask about the original job, even when the window has changed archives.
    pub(super) fn review_background_extraction(&mut self, id: JobId, context: &egui::Context) {
        if !self.can_present_background_extraction_review()
            || !self.operations.has_extraction_question(id)
        {
            return;
        }
        let Some((ticket, Operation::Extract { request, .. })) = self.operations.started.get(&id)
        else {
            return;
        };
        if let Some(ExtractionQuestion::Password { retry, .. }) =
            self.operations.extraction_questions.get(&id)
        {
            let document = request.document.clone();
            self.ask_password(Purpose::BackgroundExtraction { job: id, document }, *retry);
            context.request_repaint();
            return;
        }
        let Some(question) = self.operations.extraction_questions.remove(&id) else {
            return;
        };
        let ticket = *ticket;
        self.extraction = ExtractionDialog {
            open: true,
            background_review: true,
            request: Some(request.as_ref().clone()),
            job: Some((id, ticket)),
            ..Default::default()
        };
        match question {
            ExtractionQuestion::Recheck => {
                if !self.run_background_extraction(true, context) {
                    self.extraction = ExtractionDialog::default();
                    self.operations
                        .extraction_questions
                        .insert(id, ExtractionQuestion::Recheck);
                }
            }
            ExtractionQuestion::Held(request) => {
                self.begin_extraction_progress(false);
                self.receive_extraction_review(ticket, *request);
            }
            ExtractionQuestion::Preview(preview) => self.apply_extraction_preview(*preview),
            #[cfg(target_os = "macos")]
            ExtractionQuestion::Paths { plan, held } => {
                self.extraction.held = held;
                self.apply_extraction_preview(*plan);
            }
            ExtractionQuestion::Review { conflicts, held } => {
                self.extraction_conflict_serial = self.extraction_conflict_serial.wrapping_add(1);
                self.extraction.state = ExtractionState::Conflicts(conflicts);
                self.extraction.held = held;
            }
            ExtractionQuestion::Password { .. } | ExtractionQuestion::CheckingPassword(_) => {
                unreachable!("only a reviewable extraction reaches the sheet")
            }
        }
        context.request_repaint();
    }

    pub(super) fn check_background_extraction_password(
        &mut self,
        id: JobId,
        document: Arc<PreparedDocument>,
        password: ArchivePassword,
        #[cfg(target_os = "macos")] source: Source,
    ) {
        if self.operations.state(id) != Some(JobState::WaitingForInput) {
            return;
        }
        let Some(ExtractionQuestion::Password { entry, .. }) =
            self.operations.extraction_questions.get(&id)
        else {
            return;
        };
        let Some((
            ticket,
            Operation::Extract {
                request,
                background: true,
                ..
            },
        )) = self.operations.started.get(&id)
        else {
            return;
        };
        if !Arc::ptr_eq(&request.document, &document) {
            return;
        }
        let entry = *entry;
        #[cfg(target_os = "macos")]
        let keychain = match source {
            Source::Remembered(kind) => KeychainCheck::Saved(kind, self.document_token),
            Source::Typed { remember: true } => KeychainCheck::Remember(password.share()),
            _ => KeychainCheck::Session,
        };
        #[cfg(target_os = "macos")]
        let same_session = self
            .document
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(&active.source, &document.source));
        let request = self.operation_request(
            *ticket,
            Task::Unlock {
                document,
                password,
                entry,
                before_extraction: true,
            },
        );
        if let Some(queue) = &mut self.operations.queue
            && queue.requeue(id, None, request)
        {
            // A deferred foreground choice belongs to the old candidate.
            // Clear it before a worker can prove a different password, even
            // if Stop wins the race with delivery of the reply.
            #[cfg(target_os = "macos")]
            if same_session {
                self.remember_when_checked = None;
                self.password_source = None;
            }
            self.operations.extraction_questions.insert(
                id,
                ExtractionQuestion::CheckingPassword(PasswordCheck {
                    entry,
                    #[cfg(target_os = "macos")]
                    keychain,
                }),
            );
        }
    }

    pub(super) fn run_background_extraction(
        &mut self,
        check: bool,
        context: &egui::Context,
    ) -> bool {
        let (Some((id, _)), Some(request)) =
            (self.extraction.job, self.extraction.request.as_ref())
        else {
            return false;
        };
        let Some((
            _,
            Operation::Extract {
                request: saved,
                check: saved_check,
                ..
            },
        )) = self.operations.started.get_mut(&id)
        else {
            return false;
        };
        saved.as_mut().clone_from(request);
        *saved_check = check;
        let claims = Claims::default()
            .read(request.document.source.path())
            .write(&request.destination);
        let held = self.extraction.held.is_some();
        if held {
            if !self.answer_held_extraction(check) {
                return false;
            }
        } else if !self.retry_operation(id, Some(claims)) {
            return false;
        }
        if check && !held {
            self.begin_extraction_progress(true);
            self.status = "Checking the extraction destination…".into();
        } else if !check {
            self.extraction = ExtractionDialog::default();
            self.status = "The extraction goes on in the background. Activity lists it.".into();
        }
        self.error = None;
        context.request_repaint();
        true
    }

    #[cfg(target_os = "macos")]
    pub(super) fn return_background_paths_to_activity(&mut self, plan: ExtractionPreview) {
        let Some((id, _)) = self.extraction.job else {
            return;
        };
        self.operations.extraction_questions.insert(
            id,
            ExtractionQuestion::Paths {
                plan: Box::new(plan),
                held: self.extraction.held.take(),
            },
        );
        self.extraction = ExtractionDialog::default();
        self.status = "The extraction is waiting for review in Activity.".into();
    }

    pub(super) fn return_background_conflicts_to_activity(&mut self) {
        let Some((id, _)) = self.extraction.job else {
            return;
        };
        let ExtractionState::Conflicts(conflicts) = std::mem::take(&mut self.extraction.state)
        else {
            return;
        };
        self.operations.extraction_questions.insert(
            id,
            ExtractionQuestion::Review {
                conflicts,
                held: self.extraction.held.take(),
            },
        );
        self.extraction = ExtractionDialog::default();
        self.status = "The extraction is waiting for your choices in Activity.".into();
    }

    pub(super) fn cancel_background_review(&mut self) {
        if let Some((id, _)) = self.extraction.job {
            self.cancel_operation(id);
        }
        self.extraction = ExtractionDialog::default();
    }

    /// The question of job `id` was declined. Its last run has ended, so
    /// the job ends too, as canceled.
    pub(super) fn drop_operation(&mut self, id: JobId) {
        self.end_waiting_operation(id, ArchiveError::Cancelled);
    }

    /// Job `id`, whose last run ended with a question, ends with `error`
    /// without asking it: canceled, or failed for its reason.
    pub(super) fn end_waiting_operation(&mut self, id: JobId, error: ArchiveError) {
        let Some((ticket, _)) = self.operations.started.remove(&id) else {
            return;
        };
        self.forget_memory_question(id);
        if self.presents_extraction(id) && !self.extraction.background_review {
            // No output exists and the user declined (or lost) the prompt.
            self.extraction.job = None;
            self.cancel_extraction_review();
            self.close_extraction_sheet();
        }
        self.operations.extraction_questions.remove(&id);
        self.withdraw_background_password(id);
        let outcome = if error == ArchiveError::Cancelled {
            JobOutcome::Canceled
        } else {
            JobOutcome::Failed
        };
        let reply = Reply {
            ticket,
            result: Err(error),
        };
        if let Some(finished) = self.activity.queued_finished(&reply) {
            self.record_activity(finished);
        }
        if let Some(queue) = &mut self.operations.queue {
            queue.end(id, outcome);
        }
    }

    /// Ask job `id` to stop. Its question, if it asks one, goes: the job
    /// ends canceled when its reply comes.
    pub(super) fn cancel_operation(&mut self, id: JobId) {
        self.forget_memory_question(id);
        if !matches!(
            self.operations.extraction_questions.get(&id),
            Some(ExtractionQuestion::CheckingPassword(_))
        ) {
            self.operations.extraction_questions.remove(&id);
        }
        self.withdraw_background_password(id);
        if let Some(queue) = &mut self.operations.queue {
            queue.cancel(id);
        }
    }

    /// Stop job `id` from the status bar or the Activity window as the
    /// window's own Stop would: the extraction on the sheet or the archive
    /// New Archive writes through them, so that their review, actions and
    /// stage end as there, and any other job through the queue.
    pub(super) fn stop_operation(&mut self, id: JobId) {
        if self.presents_extraction(id) {
            // A review the job holds its decoder for ends as its Cancel
            // ends it; the job then stops and removes its stage.
            if self
                .extraction
                .held
                .as_ref()
                .is_some_and(super::held_extraction::Held::waiting)
            {
                self.cancel_extraction_review();
            } else if !self.cancel_extraction_job() {
                self.cancel_operation(id);
            }
            return;
        }
        if self.presents_creation(id) && self.cancel_creation_job() {
            return;
        }
        if self
            .document
            .as_ref()
            .and_then(|document| self.operations.test_of(document))
            == Some(id)
        {
            self.status = "Cancellation requested; waiting for the test to stop…".into();
        }
        self.cancel_operation(id);
    }

    /// Stop, from the menu or the keyboard, applies to the operation the
    /// window presents: the extraction on the sheet, the archive New
    /// Archive writes, or the test or conversion of the open archive.
    pub(super) fn can_stop_presented_operation(&self) -> bool {
        let running = |id: Option<JobId>| {
            id.and_then(|id| self.operations.state(id))
                .is_some_and(|state| state != JobState::Cancelling)
        };
        matches!(
            self.extraction.state,
            super::ExtractionState::Running {
                cancel_requested: false,
                ..
            }
        ) && running(self.extraction.job.map(|(id, _)| id))
            || self
                .new_archive
                .as_ref()
                .is_some_and(|creation| !creation.cancel_requested && running(creation.job()))
            || self.can_stop_test()
            || running(
                self.document
                    .as_ref()
                    .and_then(|document| self.operations.conversion_of(document)),
            )
    }

    /// Stop the conversion of the open archive. `false` without one.
    pub(super) fn cancel_conversion_job(&mut self) -> bool {
        let Some(id) = self
            .document
            .as_ref()
            .and_then(|document| self.operations.conversion_of(document))
        else {
            return false;
        };
        self.cancel_operation(id);
        self.status = "Cancellation requested; waiting for the conversion result…".into();
        true
    }

    /// Stop every job and say whether the window must wait for them. A job
    /// that waits for the user's answer ends with the next poll.
    pub(super) fn hold_for_operations(&mut self) -> bool {
        if self.cancel_extraction_job() {
            self.extraction.open = true;
        }
        let started: Vec<JobId> = self.operations.started.keys().copied().collect();
        for id in started {
            self.stop_operation(id);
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
        // questions there. A background extraction keeps its question in
        // Activity, including a review that still holds a decoder.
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
            if self.presents_creation(id) {
                match report {
                    super::jobs::JobProgress::Creation(sample) => {
                        self.show_creation_progress(sample, None);
                    }
                    super::jobs::JobProgress::CreationBatch(sample) => {
                        self.show_creation_progress(
                            sample.current,
                            Some((sample.archive, sample.total)),
                        );
                    }
                    _ => {}
                }
                continue;
            }
            let ticket = self
                .extraction_ticket()
                .filter(|_| self.presents_extraction(id));
            match (ticket, report) {
                (Some(_), super::jobs::JobProgress::Extraction(sample)) => {
                    self.show_extraction_progress(sample);
                }
                (Some(ticket), super::jobs::JobProgress::ExtractionReview(request)) => {
                    self.receive_extraction_review(ticket, *request);
                }
                (None, super::jobs::JobProgress::ExtractionReview(request))
                    if self.operations.state(id) == Some(JobState::WaitingForInput)
                        && matches!(
                            self.operations.started.get(&id),
                            Some((
                                _,
                                Operation::Extract {
                                    background: true,
                                    ..
                                }
                            ))
                        ) =>
                {
                    self.operations
                        .extraction_questions
                        .insert(id, ExtractionQuestion::Held(request));
                }
                _ => {}
            }
        }
        for (id, reply) in replies {
            self.apply_operation(id, reply);
        }
    }

    /// Keep the approved options on the job even while it waits for a slot.
    pub(super) fn extraction_answered(&mut self, checking: bool) {
        let Some((id, _)) = self.extraction.job else {
            return;
        };
        // A held review changes the options inside the same worker. Keep
        // its answer with the job before the sheet can be detached, so a
        // later memory retry repeats the approved stage and choices.
        if let Some((_, Operation::Extract { request, check, .. })) =
            self.operations.started.get_mut(&id)
            && let Some(reviewed) = &self.extraction.request
        {
            request.options.clone_from(&reviewed.options);
            request.mac_metadata = reviewed.mac_metadata;
            *check = checking;
        }
    }

    fn park_extraction_question(
        &mut self,
        id: JobId,
        ticket: Ticket,
        operation: Operation,
        question: ExtractionQuestion,
    ) {
        if self.extraction.background_review && self.presents_extraction(id) {
            self.extraction = ExtractionDialog::default();
        }
        self.status = if matches!(question, ExtractionQuestion::Password { .. }) {
            "The extraction is waiting for its password in Activity.".into()
        } else {
            "The extraction is waiting for your choices in Activity.".into()
        };
        self.operations.started.insert(id, (ticket, operation));
        self.operations.extraction_questions.insert(id, question);
        if let Some(queue) = &mut self.operations.queue {
            queue.waits(id);
        }
    }

    fn apply_operation(&mut self, id: JobId, mut reply: Reply) {
        let Some((ticket, operation)) = self.operations.started.remove(&id) else {
            return;
        };
        // A job ends with its reply; a question it asked goes with it.
        self.forget_memory_question(id);
        let question = self.operations.extraction_questions.remove(&id);
        let presented = matches!(
            operation,
            Operation::Extract {
                background: false,
                ..
            }
        ) && self.presents_extraction(id);
        let stopping = self.operation_stopping(id);
        let background = matches!(
            operation,
            Operation::Extract {
                background: true,
                ..
            }
        );
        let reviewing = self.extraction.background_review && self.presents_extraction(id);
        if let Some(ExtractionQuestion::CheckingPassword(check)) = question {
            if stopping {
                reply.result = Err(ArchiveError::Cancelled);
            } else {
                match &reply.result {
                    Ok(Completed::Unlocked) => {
                        #[cfg(target_os = "macos")]
                        if let KeychainCheck::Remember(password) = check.keychain
                            && let Some(document) = operation.document()
                            && document.snapshot.verifies_extraction_password()
                        {
                            self.remember_activity_password(Arc::clone(document), password);
                        }
                        self.operations.started.insert(id, (ticket, operation));
                        if let Some(queue) = &mut self.operations.queue {
                            queue.waits(id);
                        }
                        if !self.retry_operation(id, None) {
                            self.end_waiting_operation(id, ArchiveError::Io("The extraction could not return to the queue after its password check.".into()));
                        }
                        return;
                    }
                    Err(ArchiveError::WrongPassword { evidence, .. }) => {
                        let retry = Retry::Wrong(*evidence);
                        #[cfg(target_os = "macos")]
                        let (retry, follow_up) = match check.keychain {
                            KeychainCheck::Saved(kind, token) => {
                                let owner = operation
                                    .document()
                                    .filter(|_| token == self.document_token);
                                (Retry::Remembered(kind, *evidence), owner.cloned())
                            }
                            _ => (retry, None),
                        };
                        self.park_extraction_question(
                            id,
                            ticket,
                            operation,
                            ExtractionQuestion::Password {
                                entry: check.entry,
                                retry: Some(retry),
                            },
                        );
                        // Only the automatic check belongs to the Review
                        // still in progress. Never displace a newer prompt.
                        #[cfg(target_os = "macos")]
                        if let Some(document) = follow_up
                            && self.can_present_background_extraction_review()
                        {
                            self.ask_password(
                                Purpose::BackgroundExtraction { job: id, document },
                                Some(retry),
                            );
                        }
                        return;
                    }
                    _ => {}
                }
            }
        }
        if background && !stopping {
            // A bare password error is returned before output. An extraction
            // report can describe retained files or metadata and is final.
            if self.has(arcforge_core::EditionFeature::Passwords)
                && let Err(error) = &reply.result
                && let Some((entry, retry)) = extraction_password_question(error)
            {
                #[cfg(target_os = "macos")]
                let retry = if let Operation::Extract { keychain, .. } = &operation
                    && let Some(Retry::Wrong(evidence)) = retry
                    && let Some(Source::Remembered(kind)) = keychain.original
                {
                    Some(Retry::Remembered(kind, evidence))
                } else {
                    retry
                };
                if retry.is_some()
                    && let Some(document) = operation.document()
                    && !proven_since(document)
                {
                    document.snapshot.forget_password();
                }
                self.park_extraction_question(
                    id,
                    ticket,
                    operation,
                    ExtractionQuestion::Password { entry, retry },
                );
                return;
            }
            reply.result = match reply.result {
                Err(ArchiveError::OutputConflicts { .. }) => {
                    self.park_extraction_question(
                        id,
                        ticket,
                        operation,
                        ExtractionQuestion::Recheck,
                    );
                    return;
                }
                Ok(Completed::ExtractionPreview(preview)) if reviewing => {
                    self.operations.started.insert(id, (ticket, operation));
                    if let Some(queue) = &mut self.operations.queue {
                        queue.waits(id);
                    }
                    self.apply_extraction_preview(*preview);
                    return;
                }
                Ok(Completed::ExtractionPreview(preview)) => {
                    self.park_extraction_question(
                        id,
                        ticket,
                        operation,
                        ExtractionQuestion::Preview(preview),
                    );
                    return;
                }
                result => result,
            };
        }
        if reviewing {
            self.extraction = ExtractionDialog::default();
        }
        let memory = super::memory_prompt::needed(&reply.result);
        // A buffered question has no writes to preserve. Stop records a
        // cancellation instead of opening a prompt or discarding the history.
        if stopping
            && (memory.is_some()
                || background
                    && matches!(
                        reply.result,
                        Err(ArchiveError::OutputConflicts { .. })
                            | Err(ArchiveError::PasswordRequired { .. }
                                | ArchiveError::WrongPassword { .. })
                            | Ok(Completed::ExtractionPreview(_))
                    ))
        {
            reply.result = Err(ArchiveError::Cancelled);
        }
        // Work that stopped before decoding for memory asks whether it may
        // take it, and runs again with the same inputs if the user agrees.
        // The job waits meanwhile without its place, and its question waits
        // for any alert before it. It asks only while its archive is open,
        // as the alert speaks of the archive in the window; otherwise it
        // ends with the reason. A presented extraction stays on its job:
        // ending it would present a report that blocks Continue (#921).
        if !stopping
            && (!presented || self.extraction.held.is_none())
            && let Some((needed, limit)) = memory
            && let Some(document) = operation.document().cloned().filter(|document| {
                self.document
                    .as_ref()
                    .is_some_and(|open| Arc::ptr_eq(open, document))
            })
        {
            // The window shows why it stopped while it asks.
            let reason = match &reply.result {
                Err(error) => Some(error),
                Ok(Completed::Extraction(report)) => report.error.as_ref(),
                Ok(_) => None,
            };
            self.error = reason.map(super::native_path::archive_error);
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
        if let Operation::Extract { request, .. } = &operation
            && request.mac_metadata == MacMetadataAnswer::Unavailable
            && let Ok(Completed::Extraction(report)) = &mut reply.result
        {
            report.could_not_ask_apple_double(request.options.apple_double);
        }
        let finished = self.activity.queued_finished(&reply);
        let (outcome, over) = match operation {
            Operation::Test { document, label } => (
                self.finish_test_job(ticket, &document, &label, reply.result),
                true,
            ),
            Operation::TestFile { label, .. } => {
                let result = match reply.result {
                    Ok(Completed::Tested(report)) => Ok(*report),
                    Ok(_) => Err(ArchiveError::Cancelled),
                    Err(error) => Err(error),
                };
                (self.finish_dropped_test(&label, result), true)
            }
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
            Operation::Convert { request, .. } => {
                self.finish_conversion_job(*request, stopping, reply.result)
            }
            Operation::Create { label, .. } => {
                self.finish_creation_job(id, &label, stopping, reply.result)
            }
            Operation::Transfer { .. } => {
                let outcome = outcome_of(&reply.result);
                let result = match reply.result {
                    Ok(Completed::TransferPrepared(items)) => Ok(items),
                    Ok(_) => Err("the items could not be extracted".to_owned()),
                    Err(ArchiveError::Cancelled) => Err("preparing them was stopped".to_owned()),
                    Err(error) => Err(super::native_path::archive_error(&error)),
                };
                self.finish_transfer(id, result);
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
                self.apply_job_password_reply(ticket, &mut result);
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
                    progress_line(&scheduled.title, scheduled.state, Some(job)),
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
                self.stop_operation(first);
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

/// Whether the document got the right password while a job still found the
/// former one wrong. Only a password that was never proved is refused before
/// the first output.
fn proven_since(document: &PreparedDocument) -> bool {
    super::password_prompt::CHECKED_BEFORE_EXTRACTION
        && document.snapshot.verifies_extraction_password()
        && document.snapshot.password_status() == PasswordStatus::Checked
}

/// How a reply ends its job.
fn extraction_password_question(error: &ArchiveError) -> Option<(Option<EntryId>, Option<Retry>)> {
    match error {
        ArchiveError::PasswordRequired { entry_id } => Some((*entry_id, None)),
        ArchiveError::WrongPassword { entry_id, evidence } => {
            Some((*entry_id, Some(Retry::Wrong(*evidence))))
        }
        _ => None,
    }
}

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
fn progress_line(title: &str, state: JobState, job: Option<&super::queue::Job>) -> String {
    format!("{title} · {}", state_text(state, job))
}

/// A job's state, and its progress while it runs.
fn state_text(state: JobState, job: Option<&super::queue::Job>) -> String {
    #[cfg(target_os = "macos")]
    if let Some(phase) = job.and_then(|job| job.opening_phase(state)) {
        return phase.to_owned();
    }
    let view = job.and_then(super::queue::Job::view);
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

pub(super) fn remaining_text(remaining: std::time::Duration) -> String {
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
