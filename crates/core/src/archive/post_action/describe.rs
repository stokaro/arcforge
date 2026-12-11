//! A plan in plain words, for the confirmation before an operation and for
//! the command line.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::plan::{
    Placeholder, PostActionOperation, PostActionPlan, PostActionStep, ProgramAction,
    ProgramArgument, SourceAction, SourceKind, shown,
};

/// The Trash as the platform names it, inside a sentence.
pub const TRASH: &str = if cfg!(windows) {
    "the Recycle Bin"
} else {
    "the Trash"
};

/// The file manager as the platform names it, inside a sentence.
pub const FILE_MANAGER: &str = if cfg!(target_os = "macos") {
    "Finder"
} else if cfg!(windows) {
    "File Explorer"
} else {
    "the file manager"
};

/// What the plan is about.
#[derive(Clone, Copy, Debug)]
pub struct PlanSubject<'a> {
    pub operation: PostActionOperation,
    /// The selected files and folders, or the volumes of the archive to
    /// extract. Empty while they are not known, as in a preset.
    pub sources: &'a [PathBuf],
}

/// One sentence of a description. `step` lets a window mark the actions
/// that move the user's files or run a program.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PlanLine {
    #[serde(flatten)]
    pub step: PostActionStep,
    pub text: String,
}

/// Say what `plan` will do after the operation succeeds, one sentence for
/// each action in the order they run. An empty plan gives no sentence.
pub fn describe_plan(plan: &PostActionPlan, subject: PlanSubject<'_>) -> Vec<PlanLine> {
    plan.steps()
        .into_iter()
        .map(|step| PlanLine {
            step,
            text: match step {
                PostActionStep::Program { index } => program(&plan.programs[index]),
                PostActionStep::Sources => sources(&plan.sources, subject),
                PostActionStep::Reveal => format!("Show the result in {FILE_MANAGER}."),
                PostActionStep::Notify => "Show a notification when everything is finished.".into(),
            },
        })
        .collect()
}

fn program(action: &ProgramAction) -> String {
    let arguments: Vec<String> = action
        .arguments
        .iter()
        .map(|argument| match argument {
            ProgramArgument::Text(text) => format!("“{}”", shown(Path::new(text))),
            ProgramArgument::Placeholder(Placeholder::Archive) => "the archive's path".into(),
            ProgramArgument::Placeholder(Placeholder::Result) => "the result's path".into(),
            ProgramArgument::Placeholder(Placeholder::Operation) => {
                "the name of the operation".into()
            }
        })
        .collect();
    let given = match arguments.as_slice() {
        [] => String::new(),
        [one] => format!(" with {one}"),
        [rest @ .., last] => format!(" with {} and {last}", rest.join(", ")),
    };
    format!(
        "Run “{}”{given}, for at most {}.",
        shown(&action.program),
        duration(action.time_limit_seconds)
    )
}

fn sources(action: &SourceAction, subject: PlanSubject<'_>) -> String {
    let place = match action {
        SourceAction::Keep => return "Keep the sources where they are.".into(),
        SourceAction::Trash => TRASH.to_owned(),
        SourceAction::Move { folder } => format!("“{}”", shown(folder)),
    };
    let name = |path: &PathBuf| {
        let name = path.file_name().map_or(path.as_path(), Path::new);
        format!("“{}”", shown(name))
    };
    match (subject.operation.sources(), subject.sources) {
        (Some(SourceKind::Archive), [] | [_]) => format!(
            "Move the archive{} to {place}, only if everything in it was extracted.",
            subject
                .sources
                .first()
                .map(|path| format!(" {}", name(path)))
                .unwrap_or_default()
        ),
        (Some(SourceKind::Archive), [first, rest @ ..]) => format!(
            "Move the archive {} with all its {} files to {place}, only if everything in it was extracted.",
            name(first),
            rest.len() + 1
        ),
        (_, paths) => {
            let what = match paths {
                [] => "the added files and folders".into(),
                [one] => name(one),
                [one, two] => format!("{} and {}", name(one), name(two)),
                [one, rest @ ..] => format!("{} and {} more items", name(one), rest.len()),
            };
            format!(
                "Move {what} to {place}, only after the archive was compared with {}.",
                if paths.len() == 1 { "it" } else { "them" }
            )
        }
    }
}

fn duration(seconds: u32) -> String {
    let (count, unit) = match seconds {
        seconds if seconds.is_multiple_of(86_400) => (seconds / 86_400, "day"),
        seconds if seconds.is_multiple_of(3_600) => (seconds / 3_600, "hour"),
        seconds if seconds.is_multiple_of(60) => (seconds / 60, "minute"),
        seconds => (seconds, "second"),
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}
