//! What the window says about the actions after an archive operation: the
//! status line, the alert about a failure and the entry in the activity log.

use std::path::Path;

use arcforge_core::archive::escape_display;
use arcforge_core::archive::post_action::{
    FILE_MANAGER, KeptReason, PostActionOperation, PostActionStep, PostActionWork, PostActions,
    ProgramReport, SourceAction, SourceOutcome, SourceReport, StepOutcome, StepReport, TRASH,
    display_path,
};

use crate::counted;

/// Most sources the alert names; the rest are counted.
const SOURCES: usize = 5;
/// Most lines of a program's output in the alert, and their length.
const OUTPUT_LINES: usize = 5;
const OUTPUT_WIDTH: usize = 200;

/// “Photos.zip” for a path, with control characters written out.
fn name(path: &Path) -> String {
    format!(
        "“{}”",
        display_path(path.file_name().map_or(path, Path::new))
    )
}

fn full(path: &Path) -> String {
    format!("“{}”", display_path(path))
}

/// `what` and why, as one sentence. A reason from the system may end with a
/// period of its own.
fn because(what: &str, reason: &str) -> String {
    format!("{what}: {}.", reason.trim_end_matches(['.', ' ']))
}

fn joined(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The archive operation, which succeeded: “Created “Photos.zip””.
fn operation(actions: &PostActions) -> String {
    let done = match actions.operation() {
        PostActionOperation::Create => "Created",
        PostActionOperation::Update | PostActionOperation::Edit => "Saved",
        PostActionOperation::Extract => "Extracted",
    };
    format!("{done} {}", archives(actions))
}

/// The archives the actions are about, for a sentence.
pub(super) fn archives(actions: &PostActions) -> String {
    match actions.archives() {
        [only] => name(only),
        all => counted(all.len() as u64, "archive", "archives"),
    }
}

fn program(actions: &PostActions, index: usize) -> &Path {
    &actions.plan().programs[index].program
}

/// Where the plan moves the sources, inside a sentence.
fn place(actions: &PostActions) -> String {
    match &actions.plan().sources {
        SourceAction::Move { folder } => name(folder),
        SourceAction::Keep | SourceAction::Trash => TRASH.to_owned(),
    }
}

/// The status line after every action succeeded.
pub(super) fn success(actions: &PostActions) -> String {
    let report = actions.report();
    let programs: Vec<String> = report
        .steps
        .iter()
        .filter_map(|step| match step.step {
            PostActionStep::Program { index } => Some(name(program(actions, index))),
            _ => None,
        })
        .collect();
    let mut done = match programs.len() {
        0 => Vec::new(),
        1..=3 => vec![format!("ran {}", joined(&programs))],
        more => vec![format!("ran {more} programs")],
    };
    for step in &report.steps {
        match step.step {
            PostActionStep::Program { .. } => {}
            PostActionStep::Sources => {
                let what = match step.sources.as_slice() {
                    // The archive has its name in the sentence already.
                    [_] if actions.operation() == PostActionOperation::Extract => "it".into(),
                    [only] => name(&only.path),
                    all if actions.operation() == PostActionOperation::Extract => {
                        format!("its {} files", all.len())
                    }
                    all => counted(all.len() as u64, "item", "items"),
                };
                done.push(format!("moved {what} to {}", place(actions)));
            }
            PostActionStep::Reveal => done.push(format!("showed the result in {FILE_MANAGER}")),
            PostActionStep::Notify => done.push("showed a notification".into()),
        }
    }
    format!("{}, then {}.", operation(actions), joined(&done))
}

/// The status line and the first line of the alert after a failure.
pub(super) fn failure(actions: &PostActions) -> String {
    let steps = &actions.report().steps;
    let missed = steps
        .iter()
        .filter(|step| step.outcome != StepOutcome::Succeeded)
        .count();
    let what = match missed {
        1 => "one action after it was".to_owned(),
        more => format!("{more} actions after it were"),
    };
    format!("{}, but {what} not done.", operation(actions))
}

/// The status line after the user stopped the actions, and the first line of
/// the alert when something is left to look at.
pub(super) fn stopped(actions: &PostActions) -> String {
    let sources = actions
        .report()
        .step(PostActionStep::Sources)
        .is_some_and(|step| step.outcome != StepOutcome::Succeeded);
    let operation = operation(actions);
    if actions.is_refused() {
        let moved = if sources {
            ", and nothing was moved"
        } else {
            ""
        };
        return format!("{operation} before you stopped it. No action after it ran{moved}.");
    }
    let rest = match for_attention(actions) {
        0 if sources => " What was not moved is where it was.".into(),
        0 => String::new(),
        more => format!(
            " {} your attention.",
            counted(more, "item needs", "items need")
        ),
    };
    format!("{operation}. You stopped the actions after it.{rest}")
}

/// How many sources have more to say than that the user stopped: each could
/// not go for another reason, or has a copy that is left.
pub(super) fn for_attention(actions: &PostActions) -> u64 {
    let step = actions.report().step(PostActionStep::Sources);
    step.map_or(0, |step| {
        step.sources
            .iter()
            .filter(|source| needs_attention(source))
            .count() as u64
    })
}

fn needs_attention(source: &SourceReport) -> bool {
    matches!(&source.outcome,
        SourceOutcome::Kept { reason, copy, unfinished_copy, .. }
            if *reason != KeptReason::Cancelled || copy.is_some() || unfinished_copy.is_some())
}

/// Why each action that was not done was not, for the alert.
pub(super) fn problems(actions: &PostActions) -> String {
    let mut paragraphs: Vec<String> = actions
        .report()
        .steps
        .iter()
        .filter_map(|step| problem(actions, step))
        .collect();
    if !actions.retryable().is_empty() {
        paragraphs.push(format!(
            "{} does only what was not done.",
            super::try_again()
        ));
    }
    paragraphs.join("\n\n")
}

fn problem(actions: &PostActions, step: &StepReport) -> Option<String> {
    if step.step == PostActionStep::Sources && !step.sources.is_empty() {
        return (step.outcome != StepOutcome::Succeeded).then(|| sources(actions, &step.sources));
    }
    let reason = match &step.outcome {
        StepOutcome::Succeeded => return None,
        StepOutcome::Failed { reason } => Some((true, reason)),
        StepOutcome::NotRun { reason } => Some((false, reason)),
        StepOutcome::Cancelled => None,
    };
    Some(match (step.step, reason) {
        (PostActionStep::Program { index }, reason) => {
            let name = name(program(actions, index));
            match reason {
                Some((true, reason)) => {
                    let mut text = because(&format!("{name} did not succeed"), reason);
                    if let Some(output) = step.program.as_ref().and_then(output) {
                        text.push_str("\nIts last output:\n");
                        text.push_str(&output);
                    }
                    text
                }
                Some((false, reason)) => because(&format!("{name} did not start"), reason),
                None => format!("{name} was stopped."),
            }
        }
        (PostActionStep::Sources, Some((_, reason))) => {
            let kept = match actions.operation() {
                PostActionOperation::Extract => "The archive was kept",
                _ => "The sources were kept",
            };
            because(kept, reason)
        }
        (PostActionStep::Sources, None) => "The sources were kept.".into(),
        (PostActionStep::Reveal, reason) => because(
            &format!("The result was not shown in {FILE_MANAGER}"),
            reason.map_or("it was stopped", |(_, reason)| reason),
        ),
        (PostActionStep::Notify, reason) => because(
            "The notification was not shown",
            reason.map_or("it was stopped", |(_, reason)| reason),
        ),
    })
}

/// Each source that was kept with its reason, and how many are gone.
fn sources(actions: &PostActions, sources: &[SourceReport]) -> String {
    let mut lines = Vec::new();
    let mut more = 0;
    let (first, rest): (Vec<_>, Vec<_>) =
        sources.iter().partition(|source| needs_attention(source));
    for source in first.into_iter().chain(rest) {
        if source.outcome.kept() {
            if lines.len() < SOURCES {
                lines.push(source_line(source, name));
            } else {
                more += 1;
            }
        }
    }
    if more != 0 {
        lines.push(format!(
            "{} kept too.",
            counted(more, "more item was", "more items were")
        ));
    }
    let moved = sources.iter().filter(|source| !source.outcome.kept());
    let moved = moved.count() as u64;
    if moved != 0 {
        lines.push(format!(
            "{} moved to {}.",
            counted(moved, "other item was", "other items were"),
            place(actions)
        ));
    }
    lines.join("\n")
}

fn source_line(source: &SourceReport, show: impl Fn(&Path) -> String) -> String {
    let path = show(&source.path);
    match &source.outcome {
        SourceOutcome::Trashed { .. } => format!("{path} is in {TRASH}."),
        SourceOutcome::Moved { destination, .. } => format!("{path} is now {}.", full(destination)),
        SourceOutcome::Kept {
            detail,
            copy,
            unfinished_copy,
            ..
        } => {
            let mut line = because(&format!("{path} was kept"), detail);
            if let Some(copy) = copy {
                line.push_str(&format!(" A complete copy is at {}.", full(copy)));
            }
            if let Some(copy) = unfinished_copy {
                line.push_str(&format!(" An unfinished copy is still at {}.", full(copy)));
            }
            line
        }
    }
}

/// The last lines a program printed, its errors first.
fn output(program: &ProgramReport) -> Option<String> {
    let text = [&program.stderr, &program.stdout]
        .into_iter()
        .find(|text| !text.trim().is_empty())?;
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    let shown: Vec<String> = lines[lines.len().saturating_sub(OUTPUT_LINES)..]
        .iter()
        .map(|line| {
            let mut shown = escape_display(&line.chars().take(OUTPUT_WIDTH).collect::<String>());
            if line.chars().nth(OUTPUT_WIDTH).is_some() {
                shown.push('…');
            }
            shown
        })
        .collect();
    Some(shown.join("\n"))
}

/// What the activity log keeps: every action and what became of each source.
/// It has no argument and no output of a program, which can hold a secret,
/// and no reason or source when the archive hides its names.
pub(super) fn log(actions: &PostActions) -> Vec<String> {
    let hidden = actions.hides_names();
    let mut lines = Vec::new();
    for step in &actions.report().steps {
        let what = match step.step {
            PostActionStep::Program { index } => format!("Run {}", full(program(actions, index))),
            PostActionStep::Sources => match &actions.plan().sources {
                SourceAction::Move { folder } => format!("Move the sources to {}", full(folder)),
                SourceAction::Keep | SourceAction::Trash => format!("Move the sources to {TRASH}"),
            },
            PostActionStep::Reveal => format!("Show the result in {FILE_MANAGER}"),
            PostActionStep::Notify => "Show a notification".into(),
        };
        let (word, reason) = match &step.outcome {
            StepOutcome::Succeeded => ("Done", None),
            StepOutcome::Failed { reason } => ("Not done", Some(reason)),
            StepOutcome::Cancelled => ("Stopped", None),
            StepOutcome::NotRun { reason } => ("Not started", Some(reason)),
        };
        match reason {
            // The list of sources says more than their summary.
            Some(reason) if !hidden && step.sources.is_empty() => {
                lines.push(because(&format!("{word}: {what}"), reason));
            }
            _ => lines.push(format!("{word}: {what}.")),
        }
        if hidden {
            let kept = step.sources.iter().filter(|source| source.outcome.kept());
            match (step.sources.len(), kept.count()) {
                (0, _) => {}
                (all, kept) => lines.push(format!("{} moved, {kept} kept.", all - kept)),
            }
        } else {
            lines.extend(step.sources.iter().map(|source| source_line(source, full)));
        }
    }
    lines
}

/// What runs now, for the status bar.
pub(super) fn progress(work: &PostActionWork) -> String {
    let percent = |bytes: u64, total: u64| u128::from(bytes) * 100 / u128::from(total.max(1));
    match work {
        PostActionWork::ReadingArchive { entries, total } => {
            format!("reading the archive back, {entries} of {total} entries")
        }
        PostActionWork::Comparing { path, bytes, total } => {
            format!("comparing {}, {}%", name(path), percent(*bytes, *total))
        }
        PostActionWork::Copying { path, bytes, total } => {
            format!("copying {}, {}%", name(path), percent(*bytes, *total))
        }
        PostActionWork::Moving { path } => format!("moving {}", name(path)),
        PostActionWork::Running { program, seconds } => {
            format!("running {}, {}", name(program), elapsed(*seconds))
        }
    }
}

fn elapsed(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    }
}
