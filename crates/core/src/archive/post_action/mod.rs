//! What ArcForge does after an archive was written or extracted, when the
//! user asked for it (#64): run a program, move the sources to the Trash or
//! to a folder, show the result, show a notification.
//!
//! [`PostActionPlan`] is what the user asked for. It is plain data that a
//! preset or a file can hold, and its default does nothing: no source is
//! ever moved unless a plan says so. [`describe_plan`] says in words what a
//! plan will do, for the confirmation and for the command line.
//!
//! The outcome of the archive operation and the outcome of each action are
//! kept apart: a failed action never turns a good archive into a failure,
//! and [`PostActionReport`] never claims more than what happened.

mod archived;
mod attributes;
mod context;
mod describe;
mod exclusive;
mod extracted;
mod files;
mod host;
mod interpreter;
mod outputs;
pub(in crate::archive) mod path;
mod plan;
mod process_tree;
mod program;
mod relocate;
mod report;
mod run;
mod work;

#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod tests;

pub use archived::{ArchivedInputs, WrittenArchive};
pub use describe::{FILE_MANAGER, PlanLine, PlanSubject, TRASH, describe_plan};
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(in crate::archive) use exclusive::lacks_exclusive_rename;
pub use host::{HostFeature, Notice, PostActionHost, Trashed};
pub use plan::{
    DEFAULT_TIME_LIMIT_SECONDS, MAX_PLAN_BYTES, MAX_TIME_LIMIT_SECONDS, PLAN_VERSION, Placeholder,
    PlanError, PostActionOperation, PostActionPlan, PostActionStep, ProgramAction, ProgramArgument,
    SourceAction, SourceKind, shown as display_path,
};
pub use process_tree::end_running_programs;
#[cfg(unix)]
pub use process_tree::prepare_programs;
pub use report::{
    KeptReason, PostActionReport, ProgramReport, SourceOutcome, SourceReport, StepOutcome,
    StepReport,
};
pub use run::{PostActions, PreparedPostActions};
pub use work::{PostActionProgress, PostActionWork};
