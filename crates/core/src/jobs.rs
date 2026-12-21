//! Jobs the user starts over archive files (#46): their identities and
//! states, a scheduler that runs a bounded number at once and keeps writers
//! of one path apart, and honest progress. The window's activity log keeps
//! what finished jobs did.
//!
//! The module knows nothing of threads or windows. A caller enqueues a job
//! with the paths it reads and writes, asks the scheduler which jobs may
//! start, runs them where it likes, and reports each change of state as an
//! event. The scheduler refuses an event that the state does not allow, and
//! a job that has ended stays ended: a cancel that arrives after the end
//! changes nothing.

mod progress;
mod schedule;
#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

pub use progress::{ProgressMeter, ProgressSample, ProgressView};
pub use schedule::{
    Applied, Claims, JobConcurrency, JobLimits, QueueFull, Resource, ScheduleError, ScheduledJob,
    Scheduler,
};

/// A job's number, unique in the process and never reused.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct JobId(u64);

impl JobId {
    /// The next number. The counter starts at 1 and would need longer than
    /// the age of the universe at a billion jobs a second to wrap.
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for JobId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// What a job does.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum JobKind {
    Extract,
    Test,
    Create,
    Convert,
}

impl JobKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Extract => "Extract",
            Self::Test => "Test",
            Self::Create => "Create",
            Self::Convert => "Convert",
        }
    }
}

/// How a job ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobOutcome {
    Completed,
    Failed,
    Canceled,
}

impl JobOutcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Canceled => "Canceled",
        }
    }
}

/// Where a job is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobState {
    /// Waiting for a free place or for a job that uses the same path.
    Queued,
    Running,
    /// Waiting for the user to answer its question: a password, a conflict
    /// or a review. Only this job waits.
    WaitingForInput,
    /// Answered and waiting for a worker slot, still holding its paths.
    Resuming,
    /// Asked to stop, and not ended yet.
    Cancelling,
    Finished(JobOutcome),
}

impl JobState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued | Self::Resuming => "Queued",
            Self::Running => "Running",
            Self::WaitingForInput => "Waiting for you",
            Self::Cancelling => "Stopping",
            Self::Finished(outcome) => outcome.label(),
        }
    }

    pub fn is_finished(self) -> bool {
        matches!(self, Self::Finished(_))
    }

    /// The state after `event`, or why the event cannot happen here.
    ///
    /// A cancel of a queued job ends it at once, since it has started
    /// nothing. A cancel of a finished job is ignored, so a late cancel
    /// never turns a completed job into a canceled one. A job that is
    /// stopping ends with the outcome it reports: a job that finished its
    /// work before it saw the cancel completed.
    pub fn after(self, event: JobEvent) -> Result<Self, InvalidTransition> {
        use JobEvent::{Answered, AskInput, Cancel, Finish, Start};
        let next = match (self, event) {
            (Self::Finished(_), Cancel) => self,
            (Self::Queued | Self::Resuming, Start) => Self::Running,
            (Self::Queued, Cancel) => Self::Finished(JobOutcome::Canceled),
            (Self::Running, AskInput) => Self::WaitingForInput,
            (Self::WaitingForInput, Answered) => Self::Running,
            (Self::WaitingForInput, JobEvent::Requeue) => Self::Queued,
            (Self::Running | Self::WaitingForInput | Self::Resuming, Cancel) => Self::Cancelling,
            // A job that stops may still have sent a question or an answer
            // before it saw the request.
            (Self::Cancelling, Cancel | AskInput | Answered) => Self::Cancelling,
            (
                Self::Queued
                | Self::Running
                | Self::WaitingForInput
                | Self::Resuming
                | Self::Cancelling,
                Finish(outcome),
            ) => Self::Finished(outcome),
            (from, event) => return Err(InvalidTransition { from, event }),
        };
        Ok(next)
    }
}

/// A change that a job reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobEvent {
    Start,
    AskInput,
    Answered,
    /// Run again with a fresh set of resource claims after the worker ended.
    Requeue,
    Cancel,
    Finish(JobOutcome),
}

/// An event that the job's state does not allow.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidTransition {
    pub from: JobState,
    pub event: JobEvent,
}

impl fmt::Display for InvalidTransition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "a job that is {:?} cannot take {:?}",
            self.from, self.event
        )
    }
}

impl std::error::Error for InvalidTransition {}
