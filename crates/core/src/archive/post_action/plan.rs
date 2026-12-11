//! The plan: which actions follow an archive operation, and the rules a
//! plan must meet before any work starts.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::BuildVariant;

/// The version of the plan's JSON this build reads and writes.
pub const PLAN_VERSION: u32 = 1;

/// How long a program may run when the plan does not say.
pub const DEFAULT_TIME_LIMIT_SECONDS: u32 = 10 * 60;
/// The longest time limit a plan can set: seven days.
pub const MAX_TIME_LIMIT_SECONDS: u32 = 7 * 24 * 60 * 60;

/// The largest plan file that is read.
pub const MAX_PLAN_BYTES: usize = 256 * 1024;
const MAX_PROGRAMS: usize = 16;
const MAX_ARGUMENTS: usize = 256;
const MAX_ARGUMENT_BYTES: usize = 32 * 1024;

/// What follows a successful archive operation.
///
/// The default does nothing. The actions always run in this order, whatever
/// the order in a file: the programs, the sources, reveal, notify. So a
/// program finds the sources where they were, and a program that fails
/// keeps them there.
///
/// In JSON the plan has a `version`. A plan of a newer version, or with a
/// field this build does not know, is refused instead of being read in part.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PostActionPlan {
    /// Programs to run, in order. After one fails, the next do not run.
    pub programs: Vec<ProgramAction>,
    /// What happens to the files the archive was made of, or to the archive
    /// that was extracted.
    pub sources: SourceAction,
    /// Show the result in the platform's file manager.
    pub reveal: bool,
    /// Show a system notification when everything is finished.
    pub notify: bool,
}

/// What happens to the sources once the result is verified.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
#[serde(try_from = "StoredSources")]
pub enum SourceAction {
    /// They stay where they are.
    #[default]
    Keep,
    /// Move them to the Trash, or the Recycle Bin on Windows. They are never
    /// deleted for good.
    Trash,
    /// Move them into a folder. Nothing in that folder is replaced.
    Move {
        #[serde(serialize_with = "super::path::serialize")]
        folder: PathBuf,
    },
}

/// [`SourceAction`] as it is read: serde ignores the extra fields of a
/// variant without any, and a folder beside `trash` is a mistake.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSources {
    action: String,
    #[serde(default)]
    folder: Option<StoredPath>,
}

#[derive(Deserialize)]
#[serde(transparent)]
struct StoredPath(#[serde(with = "super::path")] PathBuf);

impl TryFrom<StoredSources> for SourceAction {
    type Error = String;

    fn try_from(stored: StoredSources) -> Result<Self, String> {
        match (stored.action.as_str(), stored.folder) {
            ("keep", None) => Ok(Self::Keep),
            ("trash", None) => Ok(Self::Trash),
            ("move", Some(StoredPath(folder))) => Ok(Self::Move { folder }),
            ("move", None) => Err("moving the sources needs a folder".into()),
            ("keep" | "trash", Some(_)) => Err(format!("{} takes no folder", stored.action)),
            (other, _) => Err(format!(
                "the action for the sources is keep, trash or move, not {other:?}"
            )),
        }
    }
}

/// A program to run with an argument array. There is no shell: nothing in
/// an argument is expanded or split.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProgramAction {
    /// The full path of the program. It is not looked up in `PATH`.
    #[serde(with = "super::path")]
    pub program: PathBuf,
    #[serde(default)]
    pub arguments: Vec<ProgramArgument>,
    /// The program and everything it started end after this time.
    #[serde(default = "default_time_limit")]
    pub time_limit_seconds: u32,
}

fn default_time_limit() -> u32 {
    DEFAULT_TIME_LIMIT_SECONDS
}

impl ProgramAction {
    /// `program` without arguments and with the default time limit.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            arguments: Vec::new(),
            time_limit_seconds: DEFAULT_TIME_LIMIT_SECONDS,
        }
    }
}

/// One argument. Its text form, in JSON and on the command line, is the
/// argument itself, or a placeholder such as `{archive}` that is the whole
/// argument. Text that only looks like a placeholder is written with two
/// opening braces: `{{archive}` is the text `{archive}`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProgramArgument {
    Text(String),
    Placeholder(Placeholder),
}

/// A value ArcForge puts in as exactly one argument. The paths are full
/// paths, so a file name that starts with `-` is never read as an option.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Placeholder {
    /// The archive that was written, or the one that was extracted; the
    /// first file of a set.
    Archive,
    /// The archive that was written, or the folder an extraction wrote to.
    Result,
    /// `create`, `update`, `edit` or `extract`.
    Operation,
}

impl Placeholder {
    pub const ALL: [Self; 3] = [Self::Archive, Self::Result, Self::Operation];

    /// The placeholder as it is written, such as `{archive}`.
    pub const fn text(self) -> &'static str {
        match self {
            Self::Archive => "{archive}",
            Self::Result => "{result}",
            Self::Operation => "{operation}",
        }
    }
}

impl ProgramArgument {
    /// Read the text form. Text in one pair of braces that names no
    /// placeholder is refused, so a typing error does not reach a program.
    pub fn parse(text: &str) -> Result<Self, PlanError> {
        if let Some(placeholder) = Placeholder::ALL
            .into_iter()
            .find(|placeholder| placeholder.text() == text)
        {
            return Ok(Self::Placeholder(placeholder));
        }
        if let Some(rest) = text.strip_prefix("{{") {
            return Ok(Self::Text(format!("{{{rest}")));
        }
        if is_braced_word(text) {
            return Err(PlanError::invalid(format!(
                "{text} is not a placeholder. The placeholders are {}; write {{{text} for the text itself",
                Placeholder::ALL.map(Placeholder::text).join(", ")
            )));
        }
        Ok(Self::Text(text.to_owned()))
    }

    /// The text form [`Self::parse`] reads back.
    pub fn text(&self) -> String {
        match self {
            Self::Placeholder(placeholder) => placeholder.text().to_owned(),
            Self::Text(text) if text.starts_with("{{") || is_braced_word(text) => {
                format!("{{{text}")
            }
            Self::Text(text) => text.clone(),
        }
    }
}

/// `{word}`, which can only be meant as a placeholder.
fn is_braced_word(text: &str) -> bool {
    text.strip_prefix('{')
        .and_then(|text| text.strip_suffix('}'))
        .is_some_and(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'-'))
        })
}

impl Serialize for ProgramArgument {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text())
    }
}

impl<'de> Deserialize<'de> for ProgramArgument {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// The archive operation a plan follows.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PostActionOperation {
    /// A new archive, or one for each selected item.
    Create,
    /// Files added to an archive that exists.
    Update,
    /// Any other saved change of an archive: rename, delete, comment.
    Edit,
    Extract,
}

/// What an operation's sources are.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// The files and folders that were put into the archive.
    Inputs,
    /// The archive that was extracted, with every volume of its set.
    Archive,
}

impl PostActionOperation {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Edit => "edit",
            Self::Extract => "extract",
        }
    }

    /// The sources a plan can move after this operation. An edit has none:
    /// its archive holds what the edit left out.
    pub const fn sources(self) -> Option<SourceKind> {
        match self {
            Self::Create | Self::Update => Some(SourceKind::Inputs),
            Self::Extract => Some(SourceKind::Archive),
            Self::Edit => None,
        }
    }
}

/// One action of a plan, as a report and a retry name it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum PostActionStep {
    /// The program at this place in [`PostActionPlan::programs`].
    Program {
        index: usize,
    },
    Sources,
    Reveal,
    Notify,
}

/// Why a plan cannot be used. Nothing was run.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlanError {
    /// Not a plan: not JSON, a missing or unknown field, a wrong value.
    Malformed {
        reason: String,
    },
    /// Written by a newer version of ArcForge.
    NewerVersion {
        version: u64,
    },
    TooLarge,
    /// A plan that can be read but not run.
    Invalid {
        reason: String,
    },
}

impl PlanError {
    pub(super) fn invalid(reason: impl Into<String>) -> Self {
        Self::Invalid {
            reason: reason.into(),
        }
    }
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed { reason } => write!(f, "this is not a post-action plan: {reason}"),
            Self::NewerVersion { version } => write!(
                f,
                "this post-action plan has version {version}, and this ArcForge reads version {PLAN_VERSION}"
            ),
            Self::TooLarge => write!(
                f,
                "a post-action plan is at most {} KiB",
                MAX_PLAN_BYTES / 1024
            ),
            Self::Invalid { reason } => f.write_str(reason),
        }
    }
}

impl std::error::Error for PlanError {}

/// The JSON form, after its version was checked.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    #[serde(default)]
    programs: Vec<ProgramAction>,
    #[serde(default)]
    sources: SourceAction,
    #[serde(default)]
    reveal: bool,
    #[serde(default)]
    notify: bool,
}

impl Serialize for PostActionPlan {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Document {
            version: PLAN_VERSION,
            programs: self.programs.clone(),
            sources: self.sources.clone(),
            reveal: self.reveal,
            notify: self.notify,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PostActionPlan {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Self::from_value(value).map_err(serde::de::Error::custom)
    }
}

impl PostActionPlan {
    /// Whether the plan does nothing.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The actions in the order they run.
    pub fn steps(&self) -> Vec<PostActionStep> {
        let mut steps: Vec<_> = (0..self.programs.len())
            .map(|index| PostActionStep::Program { index })
            .collect();
        if self.sources != SourceAction::Keep {
            steps.push(PostActionStep::Sources);
        }
        if self.reveal {
            steps.push(PostActionStep::Reveal);
        }
        if self.notify {
            steps.push(PostActionStep::Notify);
        }
        steps
    }

    /// Read a plan file. Reading a plan runs nothing.
    pub fn from_json(bytes: &[u8]) -> Result<Self, PlanError> {
        if bytes.len() > MAX_PLAN_BYTES {
            return Err(PlanError::TooLarge);
        }
        let value = serde_json::from_slice(bytes).map_err(|error| PlanError::Malformed {
            reason: error.to_string(),
        })?;
        Self::from_value(value)
    }

    /// The plan as a file.
    pub fn to_json(&self) -> String {
        // A plan holds only text, numbers and paths, which always have a
        // JSON form.
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    fn from_value(value: serde_json::Value) -> Result<Self, PlanError> {
        let malformed = |reason: String| PlanError::Malformed { reason };
        let version = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| malformed("it has no version number".into()))?;
        if version > u64::from(PLAN_VERSION) {
            return Err(PlanError::NewerVersion { version });
        }
        if version != u64::from(PLAN_VERSION) {
            return Err(malformed(format!("there is no version {version}")));
        }
        let document: Document =
            serde_json::from_value(value).map_err(|error| malformed(error.to_string()))?;
        Ok(Self {
            programs: document.programs,
            sources: document.sources,
            reveal: document.reveal,
            notify: document.notify,
        })
    }

    /// Check the rules that need no look at the disk: what can follow
    /// `operation`, and what a program may be given.
    pub fn check(&self, operation: PostActionOperation) -> Result<(), PlanError> {
        if !self.programs.is_empty() && !BuildVariant::CURRENT.runs_programs() {
            return Err(PlanError::invalid(
                "this edition of ArcForge does not run programs",
            ));
        }
        if self.programs.len() > MAX_PROGRAMS {
            return Err(PlanError::invalid(format!(
                "a plan runs at most {MAX_PROGRAMS} programs"
            )));
        }
        for program in &self.programs {
            program.check()?;
        }
        if self.sources != SourceAction::Keep && operation.sources().is_none() {
            return Err(PlanError::invalid(
                "after an edit the original archive cannot be moved: the saved one does not hold everything it holds",
            ));
        }
        if let SourceAction::Move { folder } = &self.sources
            && !folder.is_absolute()
        {
            return Err(PlanError::invalid(format!(
                "the folder for the sources needs its full path, and “{}” is not one",
                shown(folder)
            )));
        }
        Ok(())
    }
}

impl ProgramAction {
    fn check(&self) -> Result<(), PlanError> {
        let name = shown(&self.program);
        if !self.program.is_absolute() {
            return Err(PlanError::invalid(format!(
                "a program needs its full path, and “{name}” is not one"
            )));
        }
        if !(1..=MAX_TIME_LIMIT_SECONDS).contains(&self.time_limit_seconds) {
            return Err(PlanError::invalid(format!(
                "the time limit of “{name}” must be from 1 to {MAX_TIME_LIMIT_SECONDS} seconds"
            )));
        }
        if self.arguments.len() > MAX_ARGUMENTS {
            return Err(PlanError::invalid(format!(
                "a program gets at most {MAX_ARGUMENTS} arguments"
            )));
        }
        for argument in &self.arguments {
            if let ProgramArgument::Text(text) = argument {
                if text.contains('\0') {
                    return Err(PlanError::invalid(
                        "an argument cannot have a NUL character",
                    ));
                }
                if text.len() > MAX_ARGUMENT_BYTES {
                    return Err(PlanError::invalid(format!(
                        "an argument has at most {} KiB",
                        MAX_ARGUMENT_BYTES / 1024
                    )));
                }
            }
        }
        self.check_interpreter()
    }

    /// Refuse a plan that would hand a program the archive, or its path, as
    /// something to run: no archive may start a program.
    fn check_interpreter(&self) -> Result<(), PlanError> {
        let extension = lowercase(self.program.extension());
        if matches!(extension.as_str(), "bat" | "cmd") {
            return Err(PlanError::invalid(format!(
                "“{}” is a batch file, which the Windows shell runs, and a file name could then run a command. Choose a program",
                shown(&self.program)
            )));
        }
        let Some(first) = self
            .arguments
            .iter()
            .position(|argument| matches!(argument, ProgramArgument::Placeholder(_)))
        else {
            return Ok(());
        };
        let text = |argument: &ProgramArgument| match argument {
            ProgramArgument::Text(text) => Some(text.to_ascii_lowercase()),
            ProgramArgument::Placeholder(_) => None,
        };
        let before: Vec<String> = self.arguments[..first].iter().filter_map(text).collect();
        let stem = lowercase(self.program.file_stem());
        // `python3.12` and `ruby3.4` are interpreters too.
        let interpreter = stem.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        let refused = match interpreter {
            // Everything after /c is one command line.
            "cmd" => true,
            // Without -File, the arguments are the command.
            "powershell" | "pwsh" => !before
                .iter()
                .any(|argument| matches!(argument.as_str(), "-file" | "-f" | "/file" | "/f")),
            "sh" | "ash" | "bash" | "dash" | "fish" | "ksh" | "mksh" | "zsh" | "csh" | "tcsh"
            | "busybox" | "env" | "python" | "pythonw" | "py" | "pypy" | "perl" | "ruby"
            | "node" | "deno" | "bun" | "php" | "lua" | "tclsh" | "java" | "javaw"
            | "osascript" | "wscript" | "cscript" | "mshta" | "rundll" | "regsvr" | "msiexec" => {
                // The script, module or command comes first, so it must be
                // the plan's own text.
                !before.iter().any(|argument| !argument.starts_with('-'))
            }
            _ => false,
        };
        if refused {
            return Err(PlanError::invalid(format!(
                "“{}” would run {} as a command or a script. Put a script of your own before it",
                shown(&self.program),
                self.arguments[first].text()
            )));
        }
        Ok(())
    }
}

fn lowercase(text: Option<&std::ffi::OsStr>) -> String {
    text.map(|text| text.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// A path in a message: no control character of a name reaches a terminal.
/// Windows shows its separator once, so it stays single there.
pub fn shown(path: &Path) -> String {
    let text = crate::archive::escape_display(&path.to_string_lossy());
    if cfg!(windows) {
        text.replace("\\\\", "\\")
    } else {
        text
    }
}
