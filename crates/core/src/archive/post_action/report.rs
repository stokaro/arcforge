//! The outcome of each action, kept apart from the archive's own.

use std::path::{Path, PathBuf};

use serde::{Serialize, Serializer};

use super::plan::PostActionStep;
use crate::archive::inventory;

/// What happened to a plan's actions. The archive operation had already
/// succeeded when the first one started, and nothing here changes that.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct PostActionReport {
    pub steps: Vec<StepReport>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct StepReport {
    #[serde(flatten)]
    pub step: PostActionStep,
    #[serde(flatten)]
    pub outcome: StepOutcome,
    /// How many times the action was tried.
    pub attempts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<ProgramReport>,
    /// What happened to each source, for [`PostActionStep::Sources`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceReport>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum StepOutcome {
    Succeeded,
    Failed {
        reason: String,
    },
    /// The user stopped it.
    Cancelled,
    /// It did not start, for example because a program before it failed.
    NotRun {
        reason: String,
    },
}

/// How a program ended, with a bounded part of what it printed.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct ProgramReport {
    /// The exit code, or `None` for a program a signal or ArcForge ended.
    pub exit_code: Option<i32>,
    /// The last part of its standard output, as text.
    pub stdout: String,
    /// The last part of its standard error, as text.
    pub stderr: String,
    /// It printed more than is kept here.
    pub output_truncated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SourceReport {
    /// Where the source was when the operation started.
    #[serde(serialize_with = "native_path")]
    pub path: PathBuf,
    #[serde(flatten)]
    pub outcome: SourceOutcome,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum SourceOutcome {
    /// In the Trash or the Recycle Bin.
    Trashed {
        #[serde(
            serialize_with = "optional_path",
            skip_serializing_if = "Option::is_none"
        )]
        location: Option<PathBuf>,
    },
    Moved {
        #[serde(serialize_with = "native_path")]
        destination: PathBuf,
        /// The folder is on another volume: the source was copied, the copy
        /// compared with it, and then the source removed.
        copied: bool,
    },
    /// Still where it was, unchanged by ArcForge.
    Kept {
        reason: KeptReason,
        detail: String,
        /// A complete, compared copy of the source that a move across
        /// volumes left when the source could not be removed.
        #[serde(
            serialize_with = "optional_path",
            skip_serializing_if = "Option::is_none"
        )]
        copy: Option<PathBuf>,
    },
}

impl SourceOutcome {
    pub fn kept(&self) -> bool {
        matches!(self, Self::Kept { .. })
    }
}

/// Why a source was kept.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeptReason {
    /// The extraction left out something the archive holds, or a folder has
    /// something the new archive does not hold.
    Incomplete,
    /// The archive's content could not be verified against the source.
    NotVerified,
    /// The source is another file now, or its content changed.
    Changed,
    /// The Trash or the folder refused it.
    Refused,
    Cancelled,
}

fn native_path<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    inventory::native_path(path, serializer)
}

fn optional_path<S: Serializer>(path: &Option<PathBuf>, serializer: S) -> Result<S::Ok, S::Error> {
    match path {
        Some(path) => inventory::native_path(path, serializer),
        None => serializer.serialize_none(),
    }
}

impl PostActionReport {
    /// Whether every action was done.
    pub fn succeeded(&self) -> bool {
        self.steps
            .iter()
            .all(|step| step.outcome == StepOutcome::Succeeded)
    }

    pub fn cancelled(&self) -> bool {
        self.steps
            .iter()
            .any(|step| step.outcome == StepOutcome::Cancelled)
    }

    pub fn step(&self, step: PostActionStep) -> Option<&StepReport> {
        self.steps.iter().find(|report| report.step == step)
    }

    /// The actions that can be tried again: those that failed, were stopped
    /// or did not start. An action that succeeded is never repeated.
    pub fn retryable(&self) -> Vec<PostActionStep> {
        self.steps
            .iter()
            .filter(|step| step.outcome != StepOutcome::Succeeded)
            .map(|step| step.step)
            .collect()
    }

    /// Sources that are still where they were, and why.
    pub fn kept_sources(&self) -> impl Iterator<Item = &SourceReport> {
        self.steps
            .iter()
            .flat_map(|step| &step.sources)
            .filter(|source| source.outcome.kept())
    }
}
