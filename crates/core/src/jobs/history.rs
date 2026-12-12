//! The jobs of this session that have ended, newest last.
//!
//! An entry keeps how the job ended and the files it produced, and nothing
//! secret: it has no field for a password, and its title and outputs are
//! paths the caller chose to show. The Activity log keeps the full reports
//! across sessions.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{JobId, JobKind, JobOutcome};

/// A job that has ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FinishedJob {
    pub id: JobId,
    pub kind: JobKind,
    pub title: String,
    pub outcome: JobOutcome,
    /// One sentence about the result.
    pub summary: String,
    pub warnings: usize,
    /// What the job produced: an archive, a folder, or the files it wrote.
    /// A job that produced nothing has none, even when it was asked to
    /// write somewhere.
    pub outputs: Vec<PathBuf>,
    pub finished: SystemTime,
}

impl FinishedJob {
    /// The outputs that are still there, which Reveal may show.
    pub fn revealable(&self) -> impl Iterator<Item = &Path> {
        self.outputs
            .iter()
            .map(PathBuf::as_path)
            .filter(|output| output.symlink_metadata().is_ok())
    }
}

/// Finished jobs, the oldest dropped first.
#[derive(Clone, Debug)]
pub struct JobHistory {
    limit: usize,
    entries: VecDeque<FinishedJob>,
}

impl JobHistory {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            entries: VecDeque::new(),
        }
    }

    pub fn push(&mut self, job: FinishedJob) {
        if self.entries.len() == self.limit {
            self.entries.pop_front();
        }
        self.entries.push_back(job);
    }

    pub fn entries(&self) -> impl DoubleEndedIterator<Item = &FinishedJob> + ExactSizeIterator {
        self.entries.iter()
    }

    pub fn get(&self, id: JobId) -> Option<&FinishedJob> {
        self.entries.iter().find(|job| job.id == id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}
