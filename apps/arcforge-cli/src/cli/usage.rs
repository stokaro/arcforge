//! A command that was written wrong: what is wrong, and one next step. It
//! exits with 2, and nothing was opened or written.

use std::cell::RefCell;
use std::fmt::Write as _;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use serde::Serialize;
use serde_json::json;

use super::pages;
use crate::Output;
use crate::envelope;

/// What kind of mistake it is. The JSON document has the name.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reason {
    UnknownCommand,
    UnknownOption,
    /// More names or files than the command takes.
    UnexpectedArgument,
    RepeatedOption,
    MissingValue,
    InvalidValue,
    /// Options that exclude each other, or one that does nothing here.
    Conflict,
    /// An argument or an option the command cannot do without.
    MissingArgument,
    /// Something else has to be given or to exist first.
    Prerequisite,
    /// The command exists on another system.
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Usage {
    pub reason: Reason,
    /// Sentences, the first without its capital letter.
    pub message: String,
    /// The word of the command line that is wrong.
    pub argument: Option<String>,
    /// What was probably meant. It is valid in this place.
    pub suggestion: Option<String>,
    /// Lines that say what to do, instead of the hint at the help page.
    pub next: Option<String>,
}

impl Usage {
    pub fn new(reason: Reason, message: impl Into<String>) -> Self {
        Self {
            reason,
            message: message.into(),
            argument: None,
            suggestion: None,
            next: None,
        }
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(Reason::Conflict, message)
    }

    pub fn missing(message: impl Into<String>) -> Self {
        Self::new(Reason::MissingArgument, message)
    }

    pub fn prerequisite(message: impl Into<String>) -> Self {
        Self::new(Reason::Prerequisite, message)
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(Reason::InvalidValue, message)
    }

    pub fn about(mut self, argument: impl Into<String>) -> Self {
        self.argument = Some(argument.into());
        self
    }

    pub fn next(mut self, next: impl Into<String>) -> Self {
        self.next = Some(next.into());
        self
    }

    /// What clap found wrong with a command.
    pub fn from_clap(error: &clap::Error, command: &str) -> Self {
        let text = |kind| match error.get(kind) {
            Some(ContextValue::String(text)) => Some(text.clone()),
            Some(ContextValue::Strings(texts)) => texts.first().cloned(),
            _ => None,
        };
        let texts = |kind| match error.get(kind) {
            Some(ContextValue::String(text)) => vec![text.clone()],
            Some(ContextValue::Strings(texts)) => texts.clone(),
            _ => Vec::new(),
        };
        let argument = text(ContextKind::InvalidArg);
        let value = text(ContextKind::InvalidValue).unwrap_or_default();
        // `--output <dir>` without the part that is only help.
        let name = argument.as_deref().map(option_name).unwrap_or_default();
        let here = if command.is_empty() {
            "'afc'".to_owned()
        } else {
            format!("'{command}'")
        };
        match error.kind() {
            ErrorKind::InvalidSubcommand => {
                let given = text(ContextKind::InvalidSubcommand).unwrap_or_default();
                Self::unknown_command(&given, command, text(ContextKind::SuggestedSubcommand))
            }
            ErrorKind::UnknownArgument if name.starts_with('-') => Self {
                suggestion: text(ContextKind::SuggestedArg),
                ..Self::new(
                    Reason::UnknownOption,
                    format!("unknown option '{name}' for {here}"),
                )
                .about(&name)
            },
            ErrorKind::UnknownArgument => Self::new(
                Reason::UnexpectedArgument,
                format!("{here} does not take another argument, '{}'", name),
            )
            .about(&name),
            ErrorKind::ArgumentConflict => {
                let others: Vec<_> = texts(ContextKind::PriorArg)
                    .iter()
                    .map(|other| option_name(other))
                    .collect();
                if others.is_empty() || others.contains(&name) {
                    Self::new(
                        Reason::RepeatedOption,
                        format!("'{name}' was given more than once"),
                    )
                } else {
                    let others: Vec<_> = others.iter().map(|other| format!("'{other}'")).collect();
                    Self::conflict(format!(
                        "'{name}' cannot be combined with {}",
                        super::rules::listed(&others, "or")
                    ))
                }
                .about(&name)
            }
            ErrorKind::InvalidValue if value.is_empty() => Self::new(
                Reason::MissingValue,
                format!("'{name}' needs a value{}", a_value(argument.as_deref())),
            )
            .about(&name),
            ErrorKind::InvalidValue => Self {
                suggestion: text(ContextKind::SuggestedValue),
                ..Self::invalid(format!(
                    "'{name}' takes {}, not '{}'",
                    super::rules::listed(&texts(ContextKind::ValidValue), "or"),
                    value,
                ))
                .about(&name)
            },
            ErrorKind::ValueValidation => {
                use std::error::Error as _;
                let reason = error
                    .source()
                    .map_or_else(String::new, |source| format!(": {source}"));
                Self::invalid(format!("'{name}' does not accept '{}'{reason}", value)).about(&name)
            }
            ErrorKind::MissingRequiredArgument => {
                let missing = texts(ContextKind::InvalidArg);
                Self::missing(format!(
                    "{here} needs {}",
                    super::rules::listed(&missing, "and")
                ))
                .about(missing.first().cloned().unwrap_or_default())
            }
            ErrorKind::TooManyValues | ErrorKind::NoEquals => Self::invalid(format!(
                "'{name}' does not take a value, such as '{}'",
                value
            ))
            .about(&name),
            ErrorKind::WrongNumberOfValues | ErrorKind::TooFewValues => {
                Self::new(Reason::MissingValue, format!("'{name}' needs a value")).about(&name)
            }
            ErrorKind::InvalidUtf8 => {
                Self::invalid("an argument that is not a path must be valid UTF-8")
            }
            _ => Self::invalid(format!("{here} was not understood")),
        }
    }

    pub fn unknown_command(given: &str, group: &str, suggestion: Option<String>) -> Self {
        let place = if group.is_empty() {
            String::new()
        } else {
            format!(" of '{group}'")
        };
        Self {
            suggestion,
            ..Self::new(
                Reason::UnknownCommand,
                format!("unknown command '{}'{place}", given),
            )
            .about(given)
            .next(format!(
                "Run '{}' for the list of commands.",
                spoken(group, "--help")
            ))
        }
    }

    /// The answer on standard error: text, or one document with JSON
    /// requested.
    pub fn output(self) -> Output {
        let command = command();
        let next = self
            .next
            .clone()
            .unwrap_or_else(|| format!("Run '{}' for examples.", spoken(&command, "--help")));
        let mut message = one_line(&self.message);
        if !message.ends_with(['.', '?', '!']) {
            message.push('.');
        }
        if envelope::json_requested() {
            return envelope::error_output(
                2,
                json!({"error": {
                    "kind": "usage",
                    "reason": self.reason,
                    "message": message,
                    "command": command,
                    "argument": self.argument,
                    "suggestion": self.suggestion,
                    "next": next,
                }}),
            );
        }
        let mut text = format!("error: {message}");
        if let Some(suggestion) = &self.suggestion {
            let _ = write!(text, " Did you mean '{}'?", one_line(suggestion));
        }
        text.push('\n');
        if self.reason == Reason::MissingArgument
            && let Some(page) = pages::page(&command)
        {
            text.push_str("\nUsage\n");
            for usage in page.usage {
                let _ = writeln!(text, "  {usage}");
            }
            text.push('\n');
        }
        text.push_str(&next);
        text.push('\n');
        Output { code: 2, text }
    }
}

/// A sentence from somewhere that knows nothing of the command line.
impl From<String> for Usage {
    fn from(message: String) -> Self {
        Self::invalid(message)
    }
}

impl From<&str> for Usage {
    fn from(message: &str) -> Self {
        Self::invalid(message)
    }
}

/// `afc`, the command and an option, as they are typed.
pub(crate) fn spoken(command: &str, option: &str) -> String {
    ["afc", command, option]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `--output` of `--output <dir>`, and `<archive>` as it is.
fn option_name(argument: &str) -> String {
    if argument.starts_with('-') {
        argument
            .split([' ', '=', '['])
            .next()
            .unwrap_or_default()
            .to_owned()
    } else {
        argument.trim_end_matches("...").to_owned()
    }
}

/// ", <dir>" for an option whose help names its value so.
fn a_value(argument: Option<&str>) -> String {
    argument
        .filter(|argument| argument.starts_with('-'))
        .and_then(|argument| argument.split_once(' '))
        .map_or_else(String::new, |(_, value)| format!(", {value}"))
}

/// `text`, which has words of the user in it, as it can be shown: one line
/// without control characters. Backslashes stay as they are, because a name
/// in it can be escaped already.
fn one_line(text: &str) -> String {
    text.split_inclusive('\\')
        .map(|part| {
            let (text, backslash) = part
                .strip_suffix('\\')
                .map_or((part, ""), |text| (text, "\\"));
            arcforge_core::archive::escape_display(text) + backslash
        })
        .collect()
}

thread_local! {
    /// The command this thread runs, without `afc`.
    static COMMAND: RefCell<String> = const { RefCell::new(String::new()) };
}

pub(crate) fn set_command(command: &str) {
    COMMAND.with_borrow_mut(|current| command.clone_into(current));
}

pub(crate) fn command() -> String {
    COMMAND.with_borrow(Clone::clone)
}
