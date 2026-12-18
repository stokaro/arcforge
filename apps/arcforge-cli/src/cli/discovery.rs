//! What `afc commands` reports: every command of this build on this system,
//! from the tree that also parses them (#57).

use clap::{Arg, Command};
use serde::Serialize;

use super::help::{leaves, repeats, sentence, value_name};
use super::{System, pages, topics};
use crate::Output;
use crate::envelope::tagged_json;

#[derive(Serialize)]
struct Document {
    program: &'static str,
    version: &'static str,
    /// The system the list is for, as `std::env::consts::OS` names it.
    system: &'static str,
    commands: Vec<CommandRecord>,
    global_options: Vec<OptionRecord>,
    topics: Vec<TopicRecord>,
}

#[derive(Serialize)]
struct CommandRecord {
    /// The words after `afc`.
    path: String,
    group: &'static str,
    summary: &'static str,
    usage: &'static [&'static str],
    arguments: Vec<ArgumentRecord>,
    options: Vec<OptionRecord>,
}

#[derive(Serialize)]
struct ArgumentRecord {
    name: String,
    required: bool,
    repeatable: bool,
    summary: String,
    /// The words it accepts, or none when it accepts more.
    values: Vec<String>,
}

#[derive(Serialize)]
struct OptionRecord {
    name: String,
    short: Option<String>,
    /// What to write after it, or null for an option without a value.
    value: Option<String>,
    values: Vec<String>,
    required: bool,
    repeatable: bool,
    group: Option<String>,
    summary: String,
}

#[derive(Serialize)]
struct TopicRecord {
    name: &'static str,
    summary: &'static str,
}

fn values(argument: &Arg) -> Vec<String> {
    if !argument.get_action().takes_values() {
        return Vec::new();
    }
    argument
        .get_possible_values()
        .iter()
        .filter(|value| !value.is_hide_set())
        .map(|value| value.get_name().to_owned())
        .collect()
}

fn option_record(option: &Arg) -> OptionRecord {
    OptionRecord {
        name: format!("--{}", option.get_long().unwrap_or_default()),
        short: option.get_short().map(|short| format!("-{short}")),
        value: value_name(option),
        values: values(option),
        required: option.is_required_set(),
        repeatable: repeats(option),
        group: option.get_help_heading().map(str::to_owned),
        summary: sentence(option),
    }
}

fn record(path: String, command: &Command) -> CommandRecord {
    let page = pages::page(&path).expect("each command has a page");
    let visible = || {
        command
            .get_arguments()
            .filter(|argument| !argument.is_hide_set() && !argument.is_global_set())
    };
    CommandRecord {
        group: page.group.title(),
        summary: page.about,
        usage: page.usage,
        arguments: visible()
            .filter(|argument| argument.is_positional())
            .map(|argument| ArgumentRecord {
                name: value_name(argument).unwrap_or_default(),
                required: argument.is_required_set(),
                repeatable: repeats(argument),
                summary: sentence(argument),
                values: values(argument),
            })
            .collect(),
        options: visible()
            .filter(|argument| !argument.is_positional())
            .map(option_record)
            .collect(),
        path,
    }
}

/// The output of `commands`, as JSON or as one line for each command.
pub(crate) fn output(json: bool) -> Output {
    let tree = super::tree(System::CURRENT);
    let leaves = leaves(&tree);
    if json {
        return tagged_json(
            "commands",
            Document {
                program: "afc",
                version: arcforge_core::VERSION,
                system: std::env::consts::OS,
                global_options: tree
                    .get_arguments()
                    .filter(|option| !option.is_hide_set())
                    .map(option_record)
                    .collect(),
                commands: leaves
                    .into_iter()
                    .map(|(path, command)| record(path, command))
                    .collect(),
                topics: topics::TOPICS
                    .iter()
                    .map(|topic| TopicRecord {
                        name: topic.name,
                        summary: topic.about,
                    })
                    .collect(),
            },
        );
    }
    let width = leaves
        .iter()
        .map(|(path, _)| path.len())
        .max()
        .unwrap_or_default();
    let mut text = String::new();
    for (path, _) in &leaves {
        let about = pages::page(path).expect("each command has a page").about;
        text.push_str(&format!("{path:<width$}  {about}\n"));
    }
    Output { code: 0, text }
}
