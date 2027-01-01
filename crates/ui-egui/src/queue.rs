//! The window's queue of operations (#46): tests of archives run as jobs of
//! their own, beside the worker that reads the open document and beside
//! each other.
//!
//! `arcforge_core::jobs::Scheduler` decides which job may start: a bounded
//! number at once, and writers of one path one after the other. Each job
//! that starts gets a thread, its own cancellation, its own slot for the
//! latest progress and its own reply. Its request carries the snapshot it
//! reads, so opening another archive, closing it or reading it again does
//! not touch a job that runs. A job that needs the user's answer waits for
//! it while the others go on, and runs again with the answer.
//!
//! In tests the queue can run nothing: a started request goes to the test,
//! which answers it as a job's thread would, in any order.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use arcforge_core::access::Access;
use arcforge_core::archive::{
    ArchiveError, CancellationToken, ConversionProgress, CreatePhase, CreateProgress, EntryId,
    ExtractionPhase, ReviewAnswer,
};
use arcforge_core::jobs::{
    Claims, JobConcurrency, JobEvent, JobId, JobKind, JobLimits, JobOutcome, JobState,
    ProgressMeter, ProgressSample, ProgressView, QueueFull, ScheduledJob, Scheduler,
};

use super::jobs::{self, JobProgress, PreparedDocument, ProgressReply, Reply, Request, Task};

/// The error of a job whose thread ended without a result.
pub(super) const LOST: &str = "The operation stopped unexpectedly.";

/// A job's reply, as its thread sends it.
pub(super) type Ended = (JobId, Reply);

/// Where started requests go.
enum Runner {
    Threads(egui::Context, Access),
    #[cfg(test)]
    Test(Sender<(JobId, Request)>),
}

/// A job that has not ended.
pub(super) struct Job {
    kind: JobKind,
    ticket: super::jobs::Ticket,
    /// Whether a thread runs it, or did and has not replied yet. A job
    /// that waits for its place has none, nor has one whose run ended with
    /// a question: canceling either replies for it.
    thread: bool,
    /// Kept only until a worker slot is free. The held decoder still
    /// belongs to the original thread, including cancellation and cleanup.
    answer: Option<Box<(mpsc::SyncSender<ReviewAnswer>, ReviewAnswer)>>,
    /// What it reads, to name the entry it works on.
    document: Option<Arc<PreparedDocument>>,
    /// The request, until the job starts.
    request: Option<Request>,
    cancel: CancellationToken,
    progress: Arc<Mutex<Option<ProgressReply>>>,
    /// Whether it reads a solid stream; the job's thread finds out.
    solid: Arc<AtomicBool>,
    /// When it was queued, for the Activity window.
    queued: SystemTime,
    meter: ProgressMeter,
    /// Whether the meter has a sample of this run.
    measured: bool,
    view: Option<ProgressView>,
    #[cfg(target_os = "macos")]
    opening_created: bool,
    /// The latest report that the window has not taken: a sample, or a
    /// question the job waits on.
    report: Option<JobProgress>,
}

impl Job {
    pub fn view(&self) -> Option<&ProgressView> {
        self.view.as_ref()
    }

    // Each read during Opening can reset both counts. Show only the
    // current phase, including its batch position, until it finishes.
    #[cfg(target_os = "macos")]
    pub fn opening_phase(&self, state: JobState) -> Option<&str> {
        if self.opening_created && state == JobState::Running {
            Some(&self.view()?.phase)
        } else {
            None
        }
    }

    pub fn queued(&self) -> SystemTime {
        self.queued
    }
}

pub(super) struct JobQueue {
    scheduler: Scheduler,
    jobs: HashMap<JobId, Job>,
    finished: (Sender<Ended>, Receiver<Ended>),
    runner: Runner,
    /// The native capture holds each job here before it reads.
    #[cfg(feature = "native-capture")]
    pub(crate) capture_gate: Option<Arc<super::native_capture::CaptureGate>>,
}

impl JobQueue {
    pub fn new(context: egui::Context, limits: JobLimits, access: Access) -> Self {
        Self::with_runner(Runner::Threads(context, access), limits)
    }

    /// A queue whose started requests go to the test, which sends the
    /// replies through the returned sender.
    #[cfg(test)]
    pub fn for_test(limits: JobLimits) -> (Self, Receiver<(JobId, Request)>, Sender<Ended>) {
        let (started, taken) = mpsc::channel();
        let queue = Self::with_runner(Runner::Test(started), limits);
        let replies = queue.finished.0.clone();
        (queue, taken, replies)
    }

    fn with_runner(runner: Runner, limits: JobLimits) -> Self {
        Self {
            scheduler: Scheduler::new(limits),
            jobs: HashMap::new(),
            finished: mpsc::channel(),
            runner,
            #[cfg(feature = "native-capture")]
            capture_gate: None,
        }
    }

    /// Queue `request`, and start it if it may run now.
    pub fn submit(
        &mut self,
        kind: JobKind,
        title: &str,
        claims: Claims,
        request: Request,
    ) -> Result<JobId, QueueFull> {
        let id = self.scheduler.enqueue(kind, title, claims)?;
        let document = match &request.task {
            Task::Extract { document, .. } | Task::Integrity { document, .. } => {
                Some(Arc::clone(document))
            }
            _ => None,
        };
        self.jobs.insert(
            id,
            Job {
                kind,
                ticket: request.ticket,
                thread: false,
                answer: None,
                document,
                cancel: request.cancel.clone(),
                request: Some(request),
                progress: Arc::default(),
                solid: Arc::default(),
                queued: SystemTime::now(),
                meter: ProgressMeter::new(Instant::now()),
                measured: false,
                view: None,
                #[cfg(target_os = "macos")]
                opening_created: false,
                report: None,
            },
        );
        self.start_ready();
        Ok(id)
    }

    pub fn set_concurrency(&mut self, choice: JobConcurrency) {
        self.scheduler.set_concurrency(choice);
        self.start_ready();
    }

    fn start_ready(&mut self) {
        for id in self.scheduler.start_ready() {
            self.start_job(id);
        }
    }

    /// Give job `id`, which the scheduler marked running, its thread.
    fn start_job(&mut self, id: JobId) {
        let Some(job) = self.jobs.get_mut(&id) else {
            return;
        };
        if let Some(answer) = job.answer.take() {
            let (send, response) = *answer;
            // A disconnected receiver already left the wait and will
            // report its own result, as it does on cancellation.
            let _ = send.send(response);
            return;
        }
        let Some(request) = job.request.take() else {
            return;
        };
        job.thread = true;
        job.meter = ProgressMeter::new(Instant::now());
        job.measured = false;
        job.view = None;
        match &self.runner {
            Runner::Threads(context, access) => {
                let (finished, context) = (self.finished.0.clone(), context.clone());
                let access = access.clone();
                let (progress, solid) = (Arc::clone(&job.progress), Arc::clone(&job.solid));
                let ticket = request.ticket;
                #[cfg(feature = "native-capture")]
                let gate = self.capture_gate.clone();
                let started = std::thread::Builder::new()
                    .name(format!("arcforge-job-{id}"))
                    .spawn(move || {
                        solid.store(reads_solid_stream(&request.task), Ordering::Relaxed);
                        let report = jobs::reporter(&request, &progress, &context);
                        #[cfg(feature = "native-capture")]
                        let report = match gate {
                            Some(gate) if matches!(request.task, Task::Extract { .. }) => {
                                gate.extraction_report(report, request.cancel.clone())
                            }
                            Some(gate) => {
                                gate.hold(&request.cancel);
                                report
                            }
                            None => report,
                        };
                        // A job that panics still ends, so the window does
                        // not wait for it forever.
                        let result = catch_unwind(AssertUnwindSafe(|| {
                            jobs::complete(&request, &report, &access)
                        }))
                        .unwrap_or_else(|_| Err(ArchiveError::Io(LOST.into())));
                        // The window may be gone; nothing waits then.
                        let _ = finished.send((id, Reply { ticket, result }));
                        context.request_repaint();
                    });
                if let Err(error) = started {
                    let _ = self.finished.0.send((
                        id,
                        Reply {
                            ticket,
                            result: Err(ArchiveError::Io(format!(
                                "The operation could not start: {error}"
                            ))),
                        },
                    ));
                }
            }
            #[cfg(test)]
            Runner::Test(started) => {
                let _ = started.send((id, request));
            }
        }
    }

    /// The replies of the jobs that ended since the last poll. The others'
    /// progress is measured.
    pub fn poll(&mut self) -> Vec<Ended> {
        let now = Instant::now();
        for (id, job) in &mut self.jobs {
            let latest = job
                .progress
                .lock()
                .ok()
                .and_then(|mut latest| latest.take());
            if let Some(reply) = latest {
                if let Some(sample) = sample(&reply.progress, job) {
                    #[cfg(target_os = "macos")]
                    {
                        job.opening_created = match &reply.progress {
                            JobProgress::Creation(at) => at.phase == CreatePhase::Opening,
                            JobProgress::CreationBatch(at) => {
                                at.current.phase == CreatePhase::Opening
                            }
                            _ => false,
                        };
                    }
                    job.meter.record(now, sample);
                    job.measured = true;
                }
                // The job waits for the review's answer, without its place.
                if matches!(reply.progress, JobProgress::ExtractionReview(_))
                    && self.scheduler.get(*id).map(|job| job.state) == Some(JobState::Running)
                {
                    let _ = self.scheduler.apply(*id, JobEvent::AskInput);
                }
                job.report = Some(reply.progress);
            }
            // The speed and time left change while no report comes.
            if job.measured {
                job.view = Some(job.meter.view(now));
            }
        }
        // A job that waits for an answer may have freed a place.
        self.start_ready();
        self.finished.1.try_iter().collect()
    }

    /// Report `progress` for job `id`, as its thread would.
    #[cfg(test)]
    pub fn report(&self, id: JobId, progress: JobProgress) {
        if let Some(job) = self.jobs.get(&id) {
            *job.progress.lock().unwrap() = Some(ProgressReply {
                ticket: job.ticket,
                progress,
            });
        }
    }

    /// The report of job `id` that the window has not taken.
    pub fn take_report(&mut self, id: JobId) -> Option<JobProgress> {
        self.jobs.get_mut(&id)?.report.take()
    }

    /// A review parks a live decoder. Hold the answer until this job can
    /// run again, without occupying the window or starting a second thread.
    pub fn answer_review(
        &mut self,
        id: JobId,
        send: mpsc::SyncSender<ReviewAnswer>,
        response: ReviewAnswer,
    ) -> bool {
        if self.state(id) != Some(JobState::WaitingForInput) {
            return false;
        }
        let Some(job) = self.jobs.get_mut(&id).filter(|job| job.thread) else {
            return false;
        };
        match self
            .scheduler
            .apply(id, JobEvent::Answered)
            .map(|applied| applied.state)
        {
            Ok(JobState::Running) => send.send(response).is_ok(),
            Ok(JobState::Resuming) => {
                job.answer = Some(Box::new((send, response)));
                true
            }
            _ => false,
        }
    }

    /// Run job `id` again with `request`, after the user answered the
    /// question that ended its last run. Under a fixed limit it may need
    /// to wait for an available slot.
    pub fn rerun(&mut self, id: JobId, request: Request) {
        if self.state(id) != Some(JobState::WaitingForInput) {
            return;
        }
        let Some(job) = self.jobs.get_mut(&id) else {
            return;
        };
        job.cancel = request.cancel.clone();
        job.request = Some(request);
        if self
            .scheduler
            .apply(id, JobEvent::Answered)
            .is_ok_and(|applied| applied.state == JobState::Running)
        {
            self.start_job(id);
        }
    }

    /// Retry within the worker limit. Keep the claim unless the answer may
    /// need more paths, such as a copy chosen under a new name.
    pub fn requeue(&mut self, id: JobId, claims: Option<Claims>, request: Request) -> bool {
        let Some(job) = self.jobs.get_mut(&id).filter(|job| !job.thread) else {
            return false;
        };
        let Some(claims) = claims.or_else(|| self.scheduler.get(id).map(|job| job.claims.clone()))
        else {
            return false;
        };
        if self.scheduler.requeue(id, claims).is_err() {
            return false;
        }
        job.cancel = request.cancel.clone();
        job.request = Some(request);
        job.view = None;
        job.measured = false;
        self.start_ready();
        true
    }

    /// Job `id`'s run ended with a question for the user; it waits for the
    /// answer without holding a place.
    pub fn waits(&mut self, id: JobId) {
        if let Some(job) = self.jobs.get_mut(&id) {
            job.thread = false;
        }
        if self.state(id) == Some(JobState::Running) {
            let _ = self.scheduler.apply(id, JobEvent::AskInput);
            self.start_ready();
        }
    }

    /// Ask job `id` to stop. A job with no thread, one that waits for its
    /// place or for the answer to the question its last run ended with,
    /// ends at once: its reply, a cancel, comes with the next poll. A job
    /// with a thread replies when the thread stops.
    pub fn cancel(&mut self, id: JobId) {
        if self.state(id) == Some(JobState::Cancelling) || self.scheduler.cancel(id).is_none() {
            return;
        }
        let Some(job) = self.jobs.get_mut(&id) else {
            return;
        };
        job.cancel.cancel();
        job.answer = None;
        if !job.thread {
            job.request = None;
            let _ = self.finished.0.send((
                id,
                Reply {
                    ticket: job.ticket,
                    result: Err(ArchiveError::Cancelled),
                },
            ));
        }
    }

    pub fn cancel_all(&mut self) {
        let ids: Vec<JobId> = self.scheduler.jobs().iter().map(|job| job.id).collect();
        for id in ids {
            self.cancel(id);
        }
    }

    /// Job `id` ended as `outcome`, and the window applied its reply. Jobs
    /// that waited for its place may start.
    pub fn end(&mut self, id: JobId, outcome: JobOutcome) {
        if self.scheduler.get(id).is_some() {
            let _ = self.scheduler.apply(id, JobEvent::Finish(outcome));
        }
        self.jobs.remove(&id);
        self.start_ready();
    }

    pub fn state(&self, id: JobId) -> Option<JobState> {
        self.scheduler.get(id).map(|job| job.state)
    }

    #[cfg(target_os = "macos")]
    pub fn opening_created(&self, id: JobId) -> bool {
        self.jobs
            .get(&id)
            .is_some_and(|job| job.opening_created && job.view.is_some())
    }

    #[cfg(target_os = "macos")]
    pub fn running_progress(&self, id: JobId, ticket: super::Ticket) -> Option<&ProgressView> {
        let job = self.jobs.get(&id)?;
        if job.ticket != ticket || self.state(id) != Some(JobState::Running) {
            return None;
        }
        job.view()
    }

    /// The jobs that have not ended, in the order they were queued.
    pub fn active(&self) -> impl Iterator<Item = (&ScheduledJob, &Job)> {
        self.scheduler
            .jobs()
            .iter()
            .filter_map(|scheduled| Some((scheduled, self.jobs.get(&scheduled.id)?)))
    }

    /// Whether no job is left, including one whose reply the window has not
    /// applied yet.
    pub fn is_idle(&self) -> bool {
        self.jobs.is_empty()
    }

    /// Whether a job runs, stops or waits for a place, rather than for the
    /// user.
    #[cfg(test)]
    pub fn busy(&self) -> bool {
        self.jobs.keys().any(|id| {
            self.state(*id)
                .is_none_or(|state| state != JobState::WaitingForInput)
        })
    }

    /// The jobs that have not ended and use what `claims` writes, or write
    /// what it reads.
    pub fn conflicting(&self, claims: &Claims) -> Vec<JobId> {
        self.scheduler.conflicting(claims)
    }
}

/// Whether the job decodes a solid stream, which makes its time left
/// unknowable. It reads every entry's flags once, so the window's thread
/// does not.
fn reads_solid_stream(task: &Task) -> bool {
    let (document, selection): (&PreparedDocument, Option<Vec<EntryId>>) = match task {
        Task::Extract { document, .. } => (document, None),
        Task::ConvertArchive(request) => (&request.document, None),
        Task::Integrity {
            document,
            hash_entry,
        } => (document, hash_entry.map(|entry| vec![entry])),
        _ => return false,
    };
    let snapshot = &document.snapshot;
    match selection {
        Some(entries) => entries.iter().any(|entry| snapshot.in_solid_stream(*entry)),
        None => snapshot
            .entries
            .iter()
            .any(|entry| snapshot.in_solid_stream(entry.id)),
    }
}

/// What the meter takes from a report, or nothing from a report that only
/// asks a question.
fn sample(progress: &JobProgress, job: &Job) -> Option<ProgressSample> {
    let solid = job.solid.load(Ordering::Relaxed);
    match progress {
        JobProgress::Extraction(sample) => {
            let phase = match sample.phase {
                ExtractionPhase::Checking => "Checking",
                ExtractionPhase::ReadingMetadata => "Reading macOS metadata",
                ExtractionPhase::Extracting if job.kind == JobKind::Test => "Testing",
                ExtractionPhase::Extracting => "Extracting",
                ExtractionPhase::Finalizing => "Finishing",
            };
            let entry = sample.current_entry.and_then(|entry| {
                let document = job.document.as_ref()?;
                Some(document.progress_entry(entry)?.name.shown())
            });
            Some(ProgressSample {
                phase: phase.into(),
                done: sample.bytes_written,
                total: (sample.phase == ExtractionPhase::Extracting && sample.total_bytes > 0)
                    .then_some(sample.total_bytes),
                entry,
                solid,
            })
        }
        JobProgress::Work { action, progress } => Some(ProgressSample {
            phase: (*action).into(),
            done: progress.bytes,
            total: None,
            entry: None,
            solid,
        }),
        JobProgress::Creation(sample) => Some(created(sample, None)),
        JobProgress::CreationBatch(sample) => Some(created(
            &sample.current,
            Some((sample.archive, sample.total)),
        )),
        JobProgress::Conversion(ConversionProgress::Decoding { sample, .. }) => {
            Some(ProgressSample {
                phase: "Reading the source".into(),
                done: sample.total_bytes_written,
                total: None,
                entry: None,
                solid,
            })
        }
        JobProgress::Conversion(ConversionProgress::Creating(sample)) => {
            Some(created(sample, None))
        }
        JobProgress::Conversion(ConversionProgress::Publishing) => Some(ProgressSample {
            phase: "Publishing".into(),
            ..ProgressSample::default()
        }),
        _ => None,
    }
}

/// A report of an archive being written: the bytes of its inputs, out of
/// their total once it is known. `number` is the archive's place among
/// Separate Outputs.
fn created(sample: &CreateProgress, number: Option<(usize, usize)>) -> ProgressSample {
    let mut phase = match sample.phase {
        CreatePhase::Writing => "Writing",
        CreatePhase::Verifying => "Verifying",
        CreatePhase::RecoveryVolumes => "Writing recovery volumes",
        CreatePhase::Splitting => "Splitting",
        CreatePhase::Publishing => "Publishing",
        CreatePhase::Opening => "Opening the new archive",
    }
    .to_owned();
    if let Some((archive, total)) = number {
        phase.push_str(&format!(" archive {archive} of {total}"));
    }
    ProgressSample {
        phase,
        done: sample.bytes_done,
        total: (sample.bytes_total > 0).then_some(sample.bytes_total),
        entry: None,
        solid: false,
    }
}
