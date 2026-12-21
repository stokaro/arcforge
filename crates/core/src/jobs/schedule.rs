//! Which jobs may run now.
//!
//! The policy, which `docs/architecture.md` documents too:
//!
//! - At most `running` jobs run at once. A job that waits for the user does
//!   not count, so a question never holds up the others, but at most
//!   `running` more may wait, so waiting jobs cannot hold without bound the
//!   threads and decoders they keep. Automatic lets answered jobs resume
//!   immediately (briefly up to twice the limit). A fixed limit also
//!   applies to resumes. Lowering a limit never interrupts existing work.
//! - At most `queued` jobs wait for a place; one more is refused.
//! - Two jobs conflict when one writes a path that the other reads or
//!   writes, or a folder that holds it. A job never starts while it
//!   conflicts with a job that has started, and never before a conflicting
//!   job that was queued earlier, so writers of one path run one after the
//!   other in the order the user started them. Jobs that do not conflict
//!   overtake each other.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use super::{InvalidTransition, JobEvent, JobId, JobKind, JobState};

/// Most characters of a job's title.
const MAX_TITLE_CHARS: usize = 300;

/// User preference for the number of concurrent operations in one window.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum JobConcurrency {
    #[default]
    Automatic,
    One,
    Two,
    Three,
    Four,
}

impl JobConcurrency {
    pub const ALL: [Self; 5] = [
        Self::Automatic,
        Self::One,
        Self::Two,
        Self::Three,
        Self::Four,
    ];

    pub fn fixed(self) -> Option<usize> {
        match self {
            Self::Automatic => None,
            Self::One => Some(1),
            Self::Two => Some(2),
            Self::Three => Some(3),
            Self::Four => Some(4),
        }
    }
}

/// How many jobs run and wait.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JobLimits {
    /// Jobs that run at once.
    pub running: usize,
    /// Jobs that wait for a place.
    pub queued: usize,
}

impl JobLimits {
    /// Half the processors, from one to four: archive work reads and writes
    /// disks, and more jobs at once would mostly wait for them.
    pub fn default_running() -> usize {
        std::thread::available_parallelism().map_or(2, |count| (count.get() / 2).clamp(1, 4))
    }
}

impl Default for JobLimits {
    fn default() -> Self {
        Self {
            running: Self::default_running(),
            queued: 64,
        }
    }
}

/// A path that a job reads or writes, in a form that compares equal for
/// two spellings of one path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resource {
    path: PathBuf,
    /// The path's parts. macOS and Windows usually ignore the case of
    /// names, so the parts are folded there: two paths that differ only in
    /// case may be one file, and keeping their jobs apart costs only time.
    parts: Vec<String>,
}

impl Resource {
    pub fn new(path: &Path) -> Self {
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let mut parts: Vec<String> = Vec::new();
        for component in absolute.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    parts.pop();
                }
                other => {
                    let part = other.as_os_str().to_string_lossy();
                    parts.push(if cfg!(any(target_os = "macos", windows)) {
                        part.to_lowercase()
                    } else {
                        part.into_owned()
                    });
                }
            }
        }
        Self {
            path: path.to_path_buf(),
            parts,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether one of the two holds the other or they are the same.
    fn overlaps(&self, other: &Self) -> bool {
        let shorter = self.parts.len().min(other.parts.len());
        self.parts[..shorter] == other.parts[..shorter]
    }
}

/// The paths a job reads and the paths it writes.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Claims {
    pub reads: Vec<Resource>,
    pub writes: Vec<Resource>,
}

impl Claims {
    pub fn read(mut self, path: &Path) -> Self {
        self.reads.push(Resource::new(path));
        self
    }

    pub fn write(mut self, path: &Path) -> Self {
        self.writes.push(Resource::new(path));
        self
    }

    /// Whether one of the two writes what the other uses.
    pub fn conflicts(&self, other: &Self) -> bool {
        let writes_into = |writes: &[Resource], used: &Self| {
            writes.iter().any(|write| {
                used.reads
                    .iter()
                    .chain(&used.writes)
                    .any(|resource| write.overlaps(resource))
            })
        };
        writes_into(&self.writes, other) || writes_into(&other.writes, self)
    }
}

/// A job the scheduler holds.
#[derive(Clone, Debug)]
pub struct ScheduledJob {
    pub id: JobId,
    pub kind: JobKind,
    pub title: String,
    pub claims: Claims,
    pub state: JobState,
}

impl ScheduledJob {
    /// Whether it holds its paths: it has started and not ended.
    fn holds(&self) -> bool {
        matches!(
            self.state,
            JobState::Running
                | JobState::WaitingForInput
                | JobState::Resuming
                | JobState::Cancelling
        )
    }

    /// Whether it takes one of the places that `JobLimits::running` counts.
    fn runs(&self) -> bool {
        matches!(self.state, JobState::Running | JobState::Cancelling)
    }
}

/// More jobs wait than the limit allows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct QueueFull {
    pub limit: usize,
}

impl fmt::Display for QueueFull {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} operations are already waiting; start this one when one of them has run",
            self.limit
        )
    }
}

impl std::error::Error for QueueFull {}

/// What an event did.
#[derive(Debug)]
pub struct Applied {
    pub state: JobState,
    /// The job, once the event ended it; the scheduler no longer holds it.
    pub finished: Option<ScheduledJob>,
}

/// Jobs that have not ended, in the order they were queued.
#[derive(Debug)]
pub struct Scheduler {
    limits: JobLimits,
    concurrency: JobConcurrency,
    /// Lowering the running limit can leave more jobs already admitted
    /// than the new budget. A recheck must be able to reuse its place even
    /// if its new destination claim first has to pass conflict checks.
    admitted: BTreeSet<JobId>,
    held_limit: usize,
    jobs: Vec<ScheduledJob>,
}

impl Scheduler {
    pub fn new(limits: JobLimits) -> Self {
        let limits = JobLimits {
            running: limits.running.max(1),
            ..limits
        };
        Self {
            limits,
            concurrency: JobConcurrency::Automatic,
            admitted: BTreeSet::new(),
            held_limit: limits.running.saturating_mul(2),
            jobs: Vec::new(),
        }
    }

    pub fn limits(&self) -> JobLimits {
        self.limits
    }

    /// Keep the queue capacity and all claims. Call start_ready after a
    /// change so newly available places can be used without another event.
    pub fn set_concurrency(&mut self, choice: JobConcurrency) {
        self.concurrency = choice;
        self.limits.running = choice.fixed().unwrap_or_else(JobLimits::default_running);
        self.refresh_held_limit();
    }

    fn refresh_held_limit(&mut self) {
        // Count pending rechecks too, but never expand the old allowance
        // just because another job joined the queue ahead of a recheck.
        let retained = self.held_limit.min(self.admitted.len());
        self.held_limit = self.limits.running.saturating_mul(2).max(retained);
    }

    /// A new job, queued after the others.
    pub fn enqueue(
        &mut self,
        kind: JobKind,
        title: &str,
        claims: Claims,
    ) -> Result<JobId, QueueFull> {
        let queued = self
            .jobs
            .iter()
            .filter(|job| job.state == JobState::Queued)
            .count();
        if queued >= self.limits.queued {
            return Err(QueueFull {
                limit: self.limits.queued,
            });
        }
        let id = JobId::next();
        self.jobs.push(ScheduledJob {
            id,
            kind,
            title: bounded_title(title),
            claims,
            state: JobState::Queued,
        });
        Ok(id)
    }

    /// A retry can widen its claim and end up behind an older queued
    /// writer. While the limit is shrinking, its retained place must also
    /// let that writer run. Walk backward once to include chains of such
    /// predecessors. Running jobs still have to pass the normal path checks.
    fn recheck_order(&self) -> BTreeSet<JobId> {
        let mut order = BTreeSet::new();
        for job in self
            .jobs
            .iter()
            .rev()
            .filter(|job| job.state == JobState::Queued)
        {
            if self.admitted.contains(&job.id)
                || self
                    .jobs
                    .iter()
                    .any(|later| order.contains(&later.id) && later.claims.conflicts(&job.claims))
            {
                order.insert(job.id);
            }
        }
        order
    }

    /// Start the queued jobs that may run now, in their order, and return
    /// them.
    pub fn start_ready(&mut self) -> Vec<JobId> {
        let mut running = self.jobs.iter().filter(|job| job.runs()).count();
        let budget = self.limits.running.saturating_mul(2);
        let mut held = self.jobs.iter().filter(|job| job.holds()).count();
        let mut ready = Vec::new();
        // An answer never surrendered its claims. Resume these jobs first,
        // even if lowering the limit left more held decoders than usual.
        for job in &mut self.jobs {
            if running >= self.limits.running {
                break;
            }
            if job.state == JobState::Resuming {
                job.state = JobState::Running;
                running += 1;
                ready.push(job.id);
            }
        }
        let mut rechecks = None;
        for index in 0..self.jobs.len() {
            if self.jobs[index].state != JobState::Queued {
                continue;
            }
            if running >= self.limits.running || held >= self.held_limit {
                break;
            }
            let id = self.jobs[index].id;
            // Extra places are for rechecks and their prerequisites only.
            if held >= budget
                && !rechecks
                    .get_or_insert_with(|| self.recheck_order())
                    .contains(&id)
            {
                continue;
            }
            let claims = &self.jobs[index].claims;
            // A started job, or one queued before this one, that uses the
            // same paths goes first.
            let blocked = self.jobs[..index]
                .iter()
                .chain(&self.jobs[index + 1..])
                .filter(|other| other.holds() || (other.state == JobState::Queued && other.id < id))
                .any(|other| other.claims.conflicts(claims));
            if blocked {
                continue;
            }
            self.jobs[index].state = JobState::Running;
            running += 1;
            held += 1;
            self.admitted.insert(id);
            ready.push(id);
        }
        ready
    }

    /// Apply `event` to job `id`. Only `start_ready` can start queued jobs:
    /// direct starts would bypass both path conflicts and the worker limit.
    pub fn apply(&mut self, id: JobId, event: JobEvent) -> Result<Applied, ScheduleError> {
        let index = self
            .jobs
            .iter()
            .position(|job| job.id == id)
            .ok_or(ScheduleError::Unknown(id))?;
        if event == JobEvent::Start {
            return Err(ScheduleError::Invalid(InvalidTransition {
                from: self.jobs[index].state,
                event,
            }));
        }
        let mut state = self.jobs[index]
            .state
            .after(event)
            .map_err(ScheduleError::Invalid)?;
        if event == JobEvent::Answered
            && state == JobState::Running
            && self.concurrency != JobConcurrency::Automatic
            && self.jobs.iter().filter(|job| job.runs()).count() >= self.limits.running
        {
            state = JobState::Resuming;
        }
        self.jobs[index].state = state;
        let finished = state.is_finished().then(|| self.jobs.remove(index));
        if finished.is_some() {
            self.admitted.remove(&id);
            self.refresh_held_limit();
        }
        Ok(Applied { state, finished })
    }

    /// Queue a retry of an answered job with the resources its new choices
    /// require. It keeps its identity and waits its turn for those paths.
    pub fn requeue(&mut self, id: JobId, claims: Claims) -> Result<(), ScheduleError> {
        let job = self
            .jobs
            .iter_mut()
            .find(|job| job.id == id)
            .ok_or(ScheduleError::Unknown(id))?;
        job.state = job
            .state
            .after(JobEvent::Requeue)
            .map_err(ScheduleError::Invalid)?;
        job.claims = claims;
        Ok(())
    }

    /// Ask job `id` to stop. A job that has ended or that the scheduler
    /// never had is left alone: `None`.
    pub fn cancel(&mut self, id: JobId) -> Option<Applied> {
        self.apply(id, JobEvent::Cancel).ok()
    }

    pub fn jobs(&self) -> &[ScheduledJob] {
        &self.jobs
    }

    pub fn get(&self, id: JobId) -> Option<&ScheduledJob> {
        self.jobs.iter().find(|job| job.id == id)
    }

    pub fn is_idle(&self) -> bool {
        self.jobs.is_empty()
    }

    /// The jobs that have not ended and use what `claims` would write or
    /// write what it would read, such as the jobs that read an archive the
    /// window is about to save.
    pub fn conflicting(&self, claims: &Claims) -> Vec<JobId> {
        self.jobs
            .iter()
            .filter(|job| job.claims.conflicts(claims))
            .map(|job| job.id)
            .collect()
    }
}

/// An event that could not be applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScheduleError {
    /// The scheduler does not hold the job: it ended, or it never was.
    Unknown(JobId),
    Invalid(InvalidTransition),
}

impl fmt::Display for ScheduleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(id) => write!(formatter, "no job {id} is waiting or running"),
            Self::Invalid(invalid) => invalid.fmt(formatter),
        }
    }
}

impl std::error::Error for ScheduleError {}

fn bounded_title(title: &str) -> String {
    match title.char_indices().nth(MAX_TITLE_CHARS) {
        Some((end, _)) => format!("{}…", &title[..end]),
        None => title.to_owned(),
    }
}
