//! The actions after create, extract and the commands that save an archive
//! (#64): the `--after-*` options, what they will do before the work, and
//! their report beside the archive's own.

mod host;

use std::cell::RefCell;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{self, IsTerminal, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use arcforge_core::archive::post_action::{
    ArchivedInputs, DEFAULT_TIME_LIMIT_SECONDS, MAX_PLAN_BYTES, PlanError, PlanLine,
    PostActionPlan, PostActionProgress, PostActionReport, PostActionWork, PostActions,
    PreparedPostActions, ProgramAction, ProgramArgument, ProgramReport, SourceAction,
    SourceOutcome, SourceReport, StepOutcome, TRASH, WrittenArchive, display_path,
};
use arcforge_core::archive::{
    ArchiveError, ArchiveSnapshot, ExtractionReport, InputPlan, escape_display,
};
use serde_json::{Value, json};

use super::Output;
use crate::open_progress::{erase, rewrite};
use host::SystemHost;

/// The archive work succeeded, and an action after it was not done.
pub(crate) const EXIT_CODE: u8 = 19;

/// Why an option of this module is refused with another command.
pub(crate) const WRONG_COMMAND: &str =
    "the --after-* options belong to create, extract and the commands that save an archive";

/// How many lines of a program's output the text report shows. JSON has all
/// that was kept.
const OUTPUT_LINES: usize = 20;

/// The `--after-*` options as they are read.
#[derive(Default)]
pub(crate) struct Options {
    plan: Option<PathBuf>,
    program: Option<PathBuf>,
    arguments: Vec<String>,
    time_limit: Option<u32>,
    sources: Option<SourceAction>,
    reveal: bool,
    notify: bool,
    /// The whole plan, from a preset and these options.
    resolved: Option<PostActionPlan>,
}

impl Options {
    /// Take `flag` and its value when it is an option of this module.
    /// `Ok(false)` leaves it to the command.
    pub(crate) fn take(
        &mut self,
        flag: &str,
        args: &mut std::slice::Iter<'_, OsString>,
    ) -> Result<bool, String> {
        // A value may start with a hyphen: an argument of a program often
        // does.
        let mut value = || {
            args.next()
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        let path = |value: &OsString| {
            if value.is_empty() {
                return Err(format!("{flag} requires a path"));
            }
            std::path::absolute(value)
                .map_err(|error| format!("{flag}: the path cannot be used: {error}"))
        };
        let twice = match flag {
            "--after-plan" => self.plan.replace(path(value()?)?).is_some(),
            "--after-run" => self.program.replace(path(value()?)?).is_some(),
            "--after-run-argument" => {
                let text = value()?.to_str().ok_or_else(|| {
                    "--after-run-argument must be valid UTF-8; a path reaches the program as a placeholder or on its standard input"
                        .to_owned()
                })?;
                self.arguments.push(text.to_owned());
                false
            }
            "--after-run-limit" => {
                let seconds = value()?
                    .to_str()
                    .and_then(|text| text.parse().ok())
                    .ok_or("--after-run-limit requires a number of seconds")?;
                self.time_limit.replace(seconds).is_some()
            }
            "--after-trash-sources" => self.choose(SourceAction::Trash)?,
            "--after-move-sources" => {
                let folder = path(value()?)?;
                self.choose(SourceAction::Move { folder })?
            }
            "--after-reveal" => std::mem::replace(&mut self.reveal, true),
            "--after-notify" => std::mem::replace(&mut self.notify, true),
            _ => return Ok(false),
        };
        if twice {
            return Err(format!("{flag} may be used once"));
        }
        Ok(true)
    }

    fn choose(&mut self, action: SourceAction) -> Result<bool, String> {
        match self.sources.replace(action) {
            Some(_) => {
                Err("choose one of --after-trash-sources and --after-move-sources, once".to_owned())
            }
            None => Ok(false),
        }
    }

    /// Use `plan`, what a preset and the options gave, instead of the
    /// options.
    pub(crate) fn resolve(&mut self, plan: PostActionPlan) {
        *self = Self {
            resolved: (!plan.is_empty()).then_some(plan),
            ..Self::default()
        };
    }

    pub(crate) fn given(&self) -> bool {
        self.resolved.is_some()
            || self.plan.is_some()
            || self.program.is_some()
            || !self.arguments.is_empty()
            || self.time_limit.is_some()
            || self.sources.is_some()
            || self.reveal
            || self.notify
    }

    /// The plan the options describe, or `None` without any. A plan file is
    /// read now; nothing in it runs.
    pub(crate) fn into_plan(self) -> Result<Option<PostActionPlan>, String> {
        if self.resolved.is_some() || !self.given() {
            return Ok(self.resolved);
        }
        if let Some(file) = self.plan {
            if self.program.is_some()
                || !self.arguments.is_empty()
                || self.time_limit.is_some()
                || self.sources.is_some()
                || self.reveal
                || self.notify
            {
                return Err(
                    "--after-plan holds every action; leave the other --after-* options out".into(),
                );
            }
            return read_plan(&file).map(Some);
        }
        let mut plan = PostActionPlan {
            sources: self.sources.unwrap_or_default(),
            reveal: self.reveal,
            notify: self.notify,
            ..PostActionPlan::default()
        };
        match self.program {
            Some(program) => plan.programs.push(ProgramAction {
                program,
                arguments: self
                    .arguments
                    .iter()
                    .map(|text| ProgramArgument::parse(text))
                    .collect::<Result<_, _>>()
                    .map_err(|error| error.to_string())?,
                time_limit_seconds: self.time_limit.unwrap_or(DEFAULT_TIME_LIMIT_SECONDS),
            }),
            None if !self.arguments.is_empty() || self.time_limit.is_some() => {
                return Err(
                    "--after-run-argument and --after-run-limit need --after-run PROGRAM".into(),
                );
            }
            None => {}
        }
        Ok(Some(plan))
    }

    /// The actions of one command, or `None` without an option of this
    /// module.
    pub(crate) fn into_actions(
        self,
        json: bool,
        dry_run: bool,
    ) -> Result<Option<Rc<Actions>>, String> {
        Ok(self.into_plan()?.map(|plan| {
            Rc::new(Actions {
                plan,
                json,
                dry_run,
                state: RefCell::new(State::Waiting),
            })
        }))
    }
}

fn read_plan(file: &Path) -> Result<PostActionPlan, String> {
    let shown = display_path(file);
    let failed = |error: io::Error| format!("the plan {shown} cannot be read: {error}");
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .map_err(failed)?
        .take(MAX_PLAN_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    PostActionPlan::from_json(&bytes).map_err(|error| format!("{shown}: {error}"))
}

/// The actions of one command, from the options to the report.
pub(crate) struct Actions {
    plan: PostActionPlan,
    json: bool,
    dry_run: bool,
    state: RefCell<State>,
}

enum State {
    /// The command did not get as far as checking the plan.
    Waiting,
    /// The plan can be carried out; nothing was written yet.
    Prepared(Box<PreparedPostActions>, ArchivedInputs),
    /// The archive work ended and the actions can run.
    Ready(Vec<PlanLine>, Box<PostActions>),
}

impl Actions {
    pub(crate) fn moves_sources(&self) -> bool {
        self.plan.sources != SourceAction::Keep
    }

    /// Check the plan before the work, and show it. A plan that cannot be
    /// carried out ends the command with nothing changed.
    pub(crate) fn prepare(
        &self,
        check: impl FnOnce(&PostActionPlan, &SystemHost) -> Result<PreparedPostActions, PlanError>,
    ) -> Result<(), Output> {
        let prepared = check(&self.plan, &SystemHost).map_err(|error| refused(&error))?;
        if !self.dry_run {
            self.show(&prepared.describe());
        }
        self.state.replace(State::Prepared(
            Box::new(prepared),
            ArchivedInputs::default(),
        ));
        Ok(())
    }

    /// Say what will follow, on standard error before the work starts: as
    /// text, or with --json as one line that holds one document.
    fn show(&self, lines: &[PlanLine]) {
        if lines.is_empty() {
            return;
        }
        let text = if self.json {
            format!(
                "{}\n",
                json!({"kind": "post-actions", "data": self.plan_json(lines)})
            )
        } else {
            plan_text(lines)
        };
        let _ = io::stderr().lock().write_all(text.as_bytes());
    }

    fn plan_json(&self, lines: &[PlanLine]) -> Value {
        json!({"plan": self.plan, "actions": lines})
    }

    /// What the save that follows writes from disk.
    pub(crate) fn add_inputs(&self, plan: &InputPlan) -> Result<(), ArchiveError> {
        match &mut *self.state.borrow_mut() {
            State::Prepared(_, inputs) => inputs.add(plan),
            _ => Ok(()),
        }
    }

    /// The command published `snapshot`.
    pub(crate) fn wrote(&self, snapshot: &ArchiveSnapshot) {
        self.end(|prepared, inputs| {
            prepared.after_writing(vec![WrittenArchive::new(snapshot.clone(), inputs)])
        });
    }

    /// The command published several archives, in the order it was prepared
    /// with.
    pub(crate) fn wrote_all(&self, archives: Vec<WrittenArchive>) {
        self.end(|prepared, _| prepared.after_writing(archives));
    }

    pub(crate) fn extracted(&self, snapshot: &ArchiveSnapshot, report: &ExtractionReport) {
        self.end(|prepared, _| prepared.after_extraction(snapshot, report));
    }

    fn end(&self, actions: impl FnOnce(PreparedPostActions, ArchivedInputs) -> PostActions) {
        let mut state = self.state.borrow_mut();
        if let State::Prepared(prepared, inputs) = std::mem::replace(&mut *state, State::Waiting) {
            let lines = prepared.describe();
            *state = State::Ready(lines, Box::new(actions(*prepared, inputs)));
        }
    }

    /// Run the actions when the command succeeded, and add their plan or
    /// their report to its `output`. The archive's own result stays as it
    /// is in every case.
    pub(crate) fn finish(&self, output: Output) -> Output {
        let (lines, mut actions, has_result) = match self.state.replace(State::Waiting) {
            State::Waiting => return output,
            // A dry run that failed has only its error to say.
            State::Prepared(..) if self.dry_run && output.code != 0 => return output,
            State::Prepared(prepared, _) if self.dry_run => {
                let lines = prepared.describe();
                return self.with(output, &self.plan_json(&lines), &plan_text(&lines));
            }
            State::Prepared(prepared, _) => {
                let lines = prepared.describe();
                let actions = prepared.without_result("no archive was written");
                (lines, Box::new(actions), false)
            }
            State::Ready(lines, actions) => (lines, actions, output.code == 0),
        };
        if has_result {
            let mut progress = Progress::default();
            actions.run(
                &SystemHost,
                &super::interrupt::cancellation(),
                &mut |sample| {
                    progress.show(&sample);
                },
            );
        }
        let report = actions.report();
        let failed = has_result && !report.succeeded();
        let mut json = json!({"plan": self.plan, "succeeded": report.succeeded()});
        json["steps"] = json!(report.steps);
        let mut output = self.with(output, &json, &report_text(&lines, report));
        if failed {
            output.code = EXIT_CODE;
            if !self.json {
                let _ = io::stderr().lock().write_all(
                    b"arcforge-cli: the archive work succeeded, but not every action after it was done\n",
                );
            }
        }
        output
    }

    /// `output` with `post_actions` in the data of its JSON document, or
    /// with `text` at its end.
    fn with(&self, mut output: Output, post_actions: &Value, text: &str) -> Output {
        if !self.json {
            output.text.push_str(text);
            return output;
        }
        // Usage errors are text in either mode.
        let Ok(mut document) = serde_json::from_str::<Value>(&output.text) else {
            return output;
        };
        if let Some(data) = document.get_mut("data").and_then(Value::as_object_mut) {
            data.insert("post_actions".into(), post_actions.clone());
            let pretty = output.text.starts_with("{\n");
            output.text = if pretty {
                format!("{document:#}\n")
            } else {
                format!("{document}\n")
            };
        }
        output
    }
}

/// The message has its names escaped already.
fn refused(error: &PlanError) -> Output {
    Output {
        code: 2,
        text: format!("arcforge-cli: {error}. Nothing was changed.\n"),
    }
}

fn plan_text(lines: &[PlanLine]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut text = String::from("After the archive work succeeds:\n");
    for line in lines {
        let _ = writeln!(text, "  {}", line.text);
    }
    text
}

fn report_text(lines: &[PlanLine], report: &PostActionReport) -> String {
    let mut text = String::new();
    if !report.steps.is_empty() {
        text.push_str("After the archive work:\n");
    }
    for (line, step) in lines.iter().zip(&report.steps) {
        let (word, reason) = match &step.outcome {
            StepOutcome::Succeeded => ("Done", None),
            StepOutcome::Failed { reason } => ("Not done", Some(reason)),
            StepOutcome::Cancelled => ("Stopped", None),
            StepOutcome::NotRun { reason } => ("Not started", Some(reason)),
        };
        let _ = writeln!(text, "  {word}: {}", line.text);
        // The list of sources says more than their summary.
        if let Some(reason) = reason
            && step.sources.is_empty()
        {
            let _ = writeln!(text, "    Reason: {reason}.");
        }
        for source in &step.sources {
            source_text(&mut text, source);
        }
        if let Some(program) = &step.program {
            program_text(&mut text, program);
        }
    }
    text
}

fn source_text(text: &mut String, source: &SourceReport) {
    let path = display_path(&source.path);
    let _ = match &source.outcome {
        SourceOutcome::Trashed { .. } => writeln!(text, "    “{path}” is in {TRASH}."),
        SourceOutcome::Moved { destination, .. } => {
            writeln!(text, "    “{path}” is now “{}”.", display_path(destination))
        }
        SourceOutcome::Kept {
            detail,
            copy,
            unfinished_copy,
            ..
        } => {
            let copies = [
                (copy, "A complete copy is at"),
                (unfinished_copy, "An unfinished copy is still at"),
            ];
            let copies: String = copies
                .into_iter()
                .filter_map(|(copy, what)| {
                    Some(format!(" {what} “{}”.", display_path(copy.as_deref()?)))
                })
                .collect();
            writeln!(text, "    “{path}” was kept: {detail}.{copies}")
        }
    };
}

fn program_text(text: &mut String, program: &ProgramReport) {
    for (name, output) in [("output", &program.stdout), ("errors", &program.stderr)] {
        let lines: Vec<&str> = output.lines().collect();
        let left_out = lines.len().saturating_sub(OUTPUT_LINES);
        if !lines.is_empty() {
            let _ = writeln!(text, "    Its {name}:");
        }
        if left_out > 0 || (program.output_truncated && !lines.is_empty()) {
            let _ = writeln!(text, "    | …");
        }
        for line in &lines[left_out..] {
            // No control character of a program reaches the terminal.
            let _ = writeln!(text, "    | {}", escape_display(line));
        }
    }
}

/// One line on a terminal that says what an action does now.
#[derive(Default)]
struct Progress {
    started: Option<Instant>,
    drawn: Option<Instant>,
    width: usize,
}

impl Progress {
    fn show(&mut self, sample: &PostActionProgress) {
        let now = Instant::now();
        let started = *self.started.get_or_insert(now);
        // Short work shows nothing, and the line is not drawn for every
        // megabyte.
        if now - started < Duration::from_millis(300)
            || self
                .drawn
                .is_some_and(|drawn| now - drawn < Duration::from_millis(100))
            || !io::stderr().is_terminal()
        {
            return;
        }
        self.drawn = Some(now);
        let (line, width) = rewrite(self.width, &status(&sample.work));
        self.width = width;
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(line.as_bytes());
        let _ = stderr.flush();
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        if self.width != 0 {
            let mut stderr = io::stderr().lock();
            let _ = stderr.write_all(erase(self.width).as_bytes());
            let _ = stderr.flush();
        }
    }
}

fn status(work: &PostActionWork) -> String {
    let name = |path: &Path| display_path(path.file_name().map_or(path, Path::new));
    let percent = |bytes: u64, total: u64| u128::from(bytes) * 100 / u128::from(total.max(1));
    match work {
        PostActionWork::ReadingArchive { entries, total } => {
            format!("Reading the archive back… {entries} of {total} entries")
        }
        PostActionWork::Comparing { path, bytes, total } => {
            format!("Comparing {}… {}%", name(path), percent(*bytes, *total))
        }
        PostActionWork::Copying { path, bytes, total } => {
            format!("Copying {}… {}%", name(path), percent(*bytes, *total))
        }
        PostActionWork::Moving { path } => format!("Moving {}…", name(path)),
        PostActionWork::Running { program, seconds } => {
            format!("Running {}… {seconds} s", name(program))
        }
    }
}
