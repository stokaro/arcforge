//! The help pages, written from the tree, the pages and the topics. They are
//! text for a person: wrapped to the terminal, and plain when redirected.

use std::collections::BTreeMap;

use arcforge_core::archive::preset::PresetFormat;
use clap::builder::PossibleValue;
use clap::{Arg, Command};

use super::pages::{self, Group, Page};
use super::rules;
use super::scan::Detail;
use super::style::{Palette, wrap};
use super::topics::{self, Block, Topic};
use super::usage::{Reason, Usage, spoken};

/// The order of the option groups on a page. A group without a name is the
/// command's own and comes first.
const HEADINGS: &[&str] = &[
    "Midnight Commander profile",
    "Filter",
    "Saving",
    "Output",
    "Preset",
    "Password",
    "After the work",
    "Opening the archive",
    "Archives inside the archive",
    "Filename recovery",
    "Limits",
];

/// Lists of values longer than this are shown as names alone.
const DESCRIBED_VALUES: usize = 8;

struct Writer {
    text: String,
    width: usize,
    palette: Palette,
    /// The last line is a title, which its text follows directly.
    titled: bool,
}

impl Writer {
    fn new(width: usize, palette: Palette) -> Self {
        Self {
            text: String::new(),
            width,
            palette,
            titled: false,
        }
    }

    fn line(&mut self, line: &str) {
        self.titled = false;
        self.text.push_str(line.trim_end());
        self.text.push('\n');
    }

    /// Start a part of the page: one empty line, then its title.
    fn heading(&mut self, title: &str) {
        self.gap();
        let title = self.palette.heading(title);
        self.line(&title);
        self.titled = true;
    }

    fn gap(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with("\n\n") {
            self.text.push('\n');
        }
    }

    fn paragraph(&mut self, text: &str, indent: usize) {
        for line in wrap(text, self.width.saturating_sub(indent)) {
            self.line(&format!("{:indent$}{line}", ""));
        }
    }

    /// Commands as they are typed. A long one goes on in the next line,
    /// indented, where a shell can still copy it from a wide terminal.
    fn commands(&mut self, commands: &[&str]) {
        for command in commands {
            for (index, line) in wrap_command(command, self.width.saturating_sub(2))
                .into_iter()
                .enumerate()
            {
                let indent = if index == 0 { 2 } else { 6 };
                let line = self.palette.literal(&line);
                self.line(&format!("{:indent$}{line}", ""));
            }
        }
    }

    /// `name` and its text beside it, at `column`. The name is on a line of
    /// its own when there is no room.
    fn row(&mut self, name: &str, text: &str, column: usize) {
        let taken = 2 + name.chars().count();
        let shown = self.palette.literal(name);
        let lines = wrap(text, self.width.saturating_sub(column));
        let mut lines = lines.iter();
        if taken + 2 <= column {
            let first = lines.next().map(String::as_str).unwrap_or_default();
            self.line(&format!("  {shown}{:1$}{first}", "", column - taken));
        } else {
            self.line(&format!("  {shown}"));
        }
        for line in lines {
            self.line(&format!("{:column$}{line}", ""));
        }
    }

    /// Rows with one column for all, as wide as the longest name that leaves
    /// room for text.
    fn rows<N: AsRef<str>, T: AsRef<str>>(&mut self, rows: &[(N, T)]) {
        let column = column(rows.iter().map(|(name, _)| name.as_ref()), self.width);
        for (name, text) in rows {
            self.row(name.as_ref(), text.as_ref(), column);
        }
    }
}

/// Where the text of rows starts: after the longest name and two spaces, but
/// not past the first 40% of the line.
fn column<'a>(names: impl Iterator<Item = &'a str>, width: usize) -> usize {
    let most = width * 2 / 5;
    names
        .map(|name| name.chars().count() + 4)
        .filter(|column| *column <= most)
        .max()
        .unwrap_or(most.min(12))
}

/// A usage or example line in pieces of at most `width` characters, broken
/// between arguments. Quoted text and `(… | …)` stay whole when they fit.
fn wrap_command(command: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let room = |lines: &Vec<String>| {
        if lines.len() > 1 {
            width.saturating_sub(4)
        } else {
            width
        }
    };
    for part in parts(command) {
        match lines.last_mut() {
            None => lines.push(part),
            Some(line) => {
                let taken = line.chars().count() + 1 + part.chars().count();
                if taken <= room(&lines) {
                    let line = lines.last_mut().expect("there is a line");
                    line.push(' ');
                    line.push_str(&part);
                } else if part.chars().count() <= width.saturating_sub(4) {
                    lines.push(part);
                } else {
                    // A group that is longer than a line is broken inside.
                    for word in part.split(' ') {
                        let line = lines.last_mut().expect("there is a line");
                        if line.chars().count() + 1 + word.chars().count()
                            <= width.saturating_sub(4)
                        {
                            line.push(' ');
                            line.push_str(word);
                        } else {
                            lines.push(word.to_owned());
                        }
                    }
                }
            }
        }
    }
    lines
}

/// The arguments of a command line, with quoted text and groups whole.
fn parts(command: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut depth = 0_usize;
    let mut quote = None;
    for character in command.chars() {
        match (character, quote) {
            ('\'' | '"', None) => quote = Some(character),
            (character, Some(open)) if character == open => quote = None,
            ('(' | '[', None) => depth += 1,
            (')' | ']', None) => depth = depth.saturating_sub(1),
            (' ', None) if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        parts
            .last_mut()
            .expect("there is always a part")
            .push(character);
    }
    parts
}

/// The command at `path` below `tree`.
fn find<'a>(tree: &'a Command, path: &str) -> Option<&'a Command> {
    path.split_whitespace()
        .try_fold(tree, |command, name| command.find_subcommand(name))
}

/// Every command without children, with its path, in the order of the tree.
pub(crate) fn leaves(tree: &Command) -> Vec<(String, &Command)> {
    fn walk<'a>(command: &'a Command, path: &str, found: &mut Vec<(String, &'a Command)>) {
        for child in command
            .get_subcommands()
            .filter(|child| !child.is_hide_set())
        {
            let path = [path, child.get_name()].join(" ").trim().to_owned();
            if child.has_subcommands() {
                walk(child, &path, found);
            } else {
                found.push((path, child));
            }
        }
    }
    let mut found = Vec::new();
    walk(tree, "", &mut found);
    found
}

/// The page of `path`. `format` is the value of `--format`, for a page of
/// `create` about that format.
pub(crate) fn page(
    tree: &Command,
    path: &str,
    detail: Detail,
    format: Option<&str>,
    width: usize,
    palette: Palette,
) -> String {
    let mut out = Writer::new(width, palette);
    let command = find(tree, path).expect("the path comes from the tree");
    match (path, detail) {
        ("", Detail::Short) => first_screen(&mut out, tree),
        ("", Detail::Long) => index(&mut out, tree),
        _ => {
            let page = pages::page(path).expect("each command has a page");
            let format = format
                .filter(|_| path == "create")
                .and_then(PresetFormat::parse)
                .filter(|format| format.writes());
            if command.has_subcommands() {
                group(&mut out, command, page, detail);
            } else if detail == Detail::Short {
                short(&mut out, command, page, format);
            } else {
                long(&mut out, tree, command, page, format);
            }
        }
    }
    out.text
}

/// `afc help …`: the page of a command, or a topic.
pub(crate) fn asked(
    tree: &Command,
    words: &[String],
    width: usize,
    palette: &mut Palette,
) -> Result<String, Usage> {
    if let [word] = words
        && let Some(topic) = topics::topic(word)
        && find(tree, word).is_none_or(|command| command.is_hide_set())
    {
        return Ok(topic_page(topic, width, *palette));
    }
    let mut command = tree;
    let mut path = Vec::new();
    for word in words {
        let child = command
            .find_subcommand(word)
            .filter(|child| !child.is_hide_set());
        let Some(child) = child else {
            let group = path.join(" ");
            return Err(unknown_page(tree, command, &group, word));
        };
        path.push(word.as_str());
        command = child;
    }
    Ok(page(
        tree,
        &path.join(" "),
        Detail::Long,
        None,
        width,
        *palette,
    ))
}

fn unknown_page(tree: &Command, command: &Command, group: &str, word: &str) -> Usage {
    // clap has the measure of likeness, so the answer is the one that the
    // command itself would get.
    let typed = group
        .split_whitespace()
        .chain([word])
        .map(std::ffi::OsString::from);
    let suggestion = tree
        .clone()
        .try_get_matches_from(std::iter::once("afc".into()).chain(typed))
        .err()
        .and_then(
            |error| match error.get(clap::error::ContextKind::SuggestedSubcommand) {
                Some(clap::error::ContextValue::Strings(names)) => names.last().cloned(),
                Some(clap::error::ContextValue::String(name)) => Some(name.clone()),
                _ => None,
            },
        )
        .filter(|name| {
            command
                .find_subcommand(name)
                .is_some_and(|child| !child.is_hide_set())
        })
        .map(|name| spoken("help", [group, &name].join(" ").trim()));
    let message = if group.is_empty() {
        format!("there is no command or topic '{word}'")
    } else if command.has_subcommands() {
        format!("'{group}' has no command '{word}'")
    } else {
        format!("'{group}' is a command without commands of its own")
    };
    Usage {
        suggestion,
        ..Usage::new(Reason::UnknownCommand, message)
    }
    .about(word)
    .next("Run 'afc --help' for all commands and topics.")
}

/// `afc` and `afc -h`.
fn first_screen(out: &mut Writer, tree: &Command) {
    let has = |name: &str| {
        tree.find_subcommand(name)
            .is_some_and(|command| !command.is_hide_set())
    };
    out.paragraph("ArcForge — create, inspect and extract archives", 0);
    out.heading("Usage");
    out.commands(&["afc <command> [options] [arguments]"]);
    out.heading("Examples");
    out.commands(&[
        "afc create photos.zip photos/",
        "afc list photos.zip",
        "afc extract photos.zip -o restored",
    ]);
    out.heading("Common commands");
    let common: Vec<_> = ["create", "extract", "list", "info", "test", "convert"]
        .into_iter()
        .map(|name| (name, pages::page(name).expect("a page").about))
        .collect();
    // One column for both parts of the page.
    const COLUMN: usize = 12;
    for (name, about) in common {
        out.row(name, about, COLUMN);
    }
    out.heading("More");
    let names = |names: &[&str]| {
        names
            .iter()
            .copied()
            .filter(|name| has(name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for (name, commands) in [
        (
            "Edit",
            names(&["update", "delete", "rename", "move", "copy"]),
        ),
        (
            "Tools",
            names(&[
                "hash",
                "split",
                "join",
                "repair",
                "preset",
                "formats",
                "mc",
                "mount",
                "quicklook",
            ]),
        ),
    ] {
        out.row(name, &commands, COLUMN);
    }
    out.gap();
    out.paragraph(
        "Run 'afc --help' for all commands or 'afc help <command>' for examples.",
        0,
    );
}

/// `afc --help` and `afc help`: every command, the global options and the
/// topics.
fn index(out: &mut Writer, tree: &Command) {
    out.paragraph("ArcForge — create, inspect and extract archives", 0);
    out.heading("Usage");
    out.commands(&["afc <command> [options] [arguments]"]);
    out.heading("Examples");
    out.commands(&[
        "afc create photos.zip photos/",
        "afc list photos.zip",
        "afc extract photos.zip -o restored",
    ]);
    let leaves = leaves(tree);
    let column = column(leaves.iter().map(|(path, _)| path.as_str()), out.width);
    for group in Group::ALL {
        let rows: Vec<_> = leaves
            .iter()
            .filter_map(|(path, _)| pages::page(path))
            .filter(|page| page.group == group)
            .collect();
        if rows.is_empty() {
            continue;
        }
        out.heading(group.title());
        for page in rows {
            out.row(page.path, page.about, column);
        }
    }
    let globals: Vec<_> = tree
        .get_arguments()
        .filter(|option| shown(option))
        .collect();
    out.heading("Global options");
    let rows: Vec<_> = globals
        .iter()
        .map(|option| (spec(option), sentence(option)))
        .collect();
    out.rows(&rows);
    out.heading("Topics");
    let rows: Vec<_> = topics::TOPICS
        .iter()
        .map(|topic| (format!("help {}", topic.name), topic.about))
        .collect();
    out.rows(&rows);
    out.heading("Writing a command");
    out.paragraph("The archive comes first. --name value and --name=value are the same, and the second form takes a value that starts with a hyphen. After -- everything is a name, also -photos.zip. Names of commands and options are never completed or corrected for you.", 2);
    out.gap();
    out.paragraph(
        "Run 'afc <command> -h' for a short page and 'afc help <command>' for all of it.",
        0,
    );
}

/// The page of a command that only has other commands.
fn group(out: &mut Writer, command: &Command, page: &Page, detail: Detail) {
    out.paragraph(page.outcome, 0);
    out.heading("Usage");
    out.commands(page.usage);
    out.heading("Commands");
    let mut rows = Vec::new();
    list(command, &mut String::new(), &mut rows);
    out.rows(&rows);
    out.heading("Examples");
    out.commands(page.examples);
    // The difference between the two parts matters before the first command,
    // so a short page has it too.
    if detail == Detail::Long || page.path == "mc" {
        for text in page.detail {
            out.gap();
            out.paragraph(text, 0);
        }
    }
    if detail == Detail::Long {
        see_also(out, page);
    }
    out.gap();
    out.paragraph(
        &format!(
            "Run 'afc help {} <command>' for the page of a command.",
            page.path
        ),
        0,
    );
}

/// The commands below a group, with their words after the group's.
fn list(command: &Command, path: &mut String, rows: &mut Vec<(String, String)>) {
    for child in command
        .get_subcommands()
        .filter(|child| !child.is_hide_set())
    {
        let length = path.len();
        if !path.is_empty() {
            path.push(' ');
        }
        path.push_str(child.get_name());
        if child.has_subcommands() {
            list(child, path, rows);
        } else {
            rows.push((
                path.clone(),
                child
                    .get_about()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
            ));
        }
        path.truncate(length);
    }
}

fn short(out: &mut Writer, command: &Command, page: &Page, format: Option<PresetFormat>) {
    out.paragraph(page.outcome, 0);
    out.heading("Usage");
    out.commands(page.usage);
    out.heading("Examples");
    out.commands(page.examples);
    let rows: Vec<_> = page
        .short
        .iter()
        .filter(|name| format.is_none_or(|format| rules::applies(name, format)))
        .filter_map(|name| option(command, name))
        .filter(|option| shown(option))
        .map(|option| (spec(option), sentence(option)))
        .collect();
    if !rows.is_empty() {
        out.gap();
        // The options are what the page is about, so they may take half of it.
        let longest = rows
            .iter()
            .map(|(name, _)| name.chars().count() + 4)
            .filter(|column| *column <= out.width / 2)
            .max()
            .unwrap_or(10);
        for (name, text) in &rows {
            out.row(name, text, longest);
        }
    }
    out.gap();
    out.paragraph(
        &format!(
            "Run '{}' for all options{}.",
            spoken(page.path, "--help"),
            page.more
        ),
        0,
    );
}

fn long(
    out: &mut Writer,
    tree: &Command,
    command: &Command,
    page: &Page,
    format: Option<PresetFormat>,
) {
    out.paragraph(page.outcome, 0);
    out.heading("Usage");
    out.commands(page.usage);
    out.heading("Examples");
    out.commands(page.examples);
    for text in page.detail {
        // That page is this one.
        if format.is_some() && text.contains("--format rar --help") {
            continue;
        }
        out.gap();
        out.paragraph(text, 0);
    }
    if let Some(format) = format {
        out.gap();
        out.paragraph(
            &format!(
                "This page is about {}. Options that only other formats take are left out.",
                format.label()
            ),
            0,
        );
    }
    let arguments: Vec<_> = command
        .get_positionals()
        .filter(|argument| shown(argument))
        .collect();
    if !arguments.is_empty() {
        out.heading("Arguments");
        for argument in arguments {
            explain(out, argument, format);
        }
    }
    let mut groups: BTreeMap<usize, (&str, Vec<&Arg>)> = BTreeMap::new();
    let own = command
        .get_arguments()
        .filter(|option| !option.is_positional() && !option.is_global_set())
        .filter(|option| shown(option))
        .filter(|option| {
            let name = option.get_long().unwrap_or_default();
            format.is_none_or(|format| rules::applies(name, format))
        });
    for option in own {
        let heading = option.get_help_heading();
        let (order, title) = match heading {
            None => (0, "Options"),
            Some(heading) => (
                1 + HEADINGS
                    .iter()
                    .position(|known| *known == heading)
                    .expect("each group of options has a place on the page"),
                heading,
            ),
        };
        groups
            .entry(order)
            .or_insert_with(|| (title, Vec::new()))
            .1
            .push(option);
    }
    for (title, options) in groups.into_values() {
        out.heading(title);
        for option in options {
            explain(out, option, format);
        }
    }
    out.heading("Global options");
    let globals: Vec<_> = tree
        .get_arguments()
        .filter(|option| option.is_global_set() && shown(option))
        .map(|option| (spec(option), sentence(option)))
        .collect();
    out.rows(&globals);
    see_also(out, page);
}

fn see_also(out: &mut Writer, page: &Page) {
    if page.topics.is_empty() {
        return;
    }
    out.heading("See also");
    let rows: Vec<_> = page
        .topics
        .iter()
        .map(|name| {
            let topic = topics::topic(name).expect("a page names only topics that exist");
            (format!("afc help {name}"), topic.about)
        })
        .collect();
    out.rows(&rows);
}

/// An argument on the long page: its name, all of its text, and its values.
fn explain(out: &mut Writer, argument: &Arg, format: Option<PresetFormat>) {
    let name = if argument.is_positional() {
        positional(argument)
    } else {
        spec(argument)
    };
    let name = out.palette.literal(&name);
    out.line(&format!("  {name}"));
    let indent = 10;
    let text = match (argument.get_long(), format) {
        (Some("level"), Some(format)) => {
            let levels = rules::levels(format).unwrap_or_default();
            format!("How hard to compress. {levels}.")
        }
        _ => full_text(argument),
    };
    let values: Vec<_> = argument
        .get_possible_values()
        .into_iter()
        .filter(|value| !value.is_hide_set())
        .collect();
    let described =
        values.len() <= DESCRIBED_VALUES && values.iter().any(|value| value.get_help().is_some());
    let mut text = text;
    if argument.is_required_set() && !argument.is_positional() {
        text.push_str(" Required.");
    }
    if !values.is_empty() && argument.get_action().takes_values() && !described {
        let names: Vec<_> = values
            .iter()
            .map(|value| value.get_name().to_owned())
            .collect();
        // The text of --color and others names the values already.
        if !names.iter().all(|name| text.contains(name.as_str())) {
            text.push_str(&format!(" One of {}.", names.join(", ")));
        }
    }
    out.paragraph(&text, indent);
    if described {
        values_table(out, &values, indent);
    }
}

fn values_table(out: &mut Writer, values: &[PossibleValue], indent: usize) {
    let column = indent
        + 4
        + values
            .iter()
            .map(|value| value.get_name().chars().count())
            .max()
            .unwrap_or_default();
    for value in values {
        let help = value
            .get_help()
            .map(ToString::to_string)
            .unwrap_or_default();
        let name = format!("{:1$}{2}", "", indent - 2, value.get_name());
        out.row(&name, &help, column);
    }
}

fn shown(argument: &Arg) -> bool {
    !argument.is_hide_set()
}

fn option<'a>(command: &'a Command, long: &str) -> Option<&'a Arg> {
    command
        .get_arguments()
        .find(|option| option.get_long() == Some(long))
}

/// `-o, --output <dir>`, with room for the short form where there is none.
pub(crate) fn spec(option: &Arg) -> String {
    let mut spec = match option.get_short() {
        Some(short) => format!("-{short}, "),
        None => "    ".into(),
    };
    if let Some(long) = option.get_long() {
        spec.push_str("--");
        spec.push_str(long);
    }
    if let Some(value) = value_name(option) {
        if option.is_require_equals_set() {
            if option
                .get_num_args()
                .is_some_and(|count| count.min_values() == 0)
            {
                spec.push_str(&format!("[=<{value}>]"));
            } else {
                spec.push_str(&format!("=<{value}>"));
            }
        } else {
            spec.push_str(&format!(" <{value}>"));
        }
    }
    spec
}

/// `<input>...`
fn positional(argument: &Arg) -> String {
    let name = value_name(argument).unwrap_or_default();
    if repeats(argument) {
        format!("<{name}>...")
    } else {
        format!("<{name}>")
    }
}

pub(crate) fn value_name(argument: &Arg) -> Option<String> {
    argument.get_action().takes_values().then(|| {
        argument
            .get_value_names()
            .and_then(|names| names.first())
            .map_or_else(|| argument.get_id().to_string(), ToString::to_string)
    })
}

/// Whether the argument can be given more than once.
pub(crate) fn repeats(argument: &Arg) -> bool {
    matches!(argument.get_action(), clap::ArgAction::Append)
}

/// The first paragraph of an argument's help, as a sentence.
pub(crate) fn sentence(argument: &Arg) -> String {
    ended(
        argument
            .get_help()
            .map(ToString::to_string)
            .unwrap_or_default(),
    )
}

/// All of it.
fn full_text(argument: &Arg) -> String {
    let text = argument
        .get_long_help()
        .or_else(|| argument.get_help())
        .map(ToString::to_string)
        .unwrap_or_default();
    text.split("\n\n")
        .map(|paragraph| ended(paragraph.split_whitespace().collect::<Vec<_>>().join(" ")))
        .collect::<Vec<_>>()
        .join(" ")
}

fn ended(mut text: String) -> String {
    if !text.is_empty() && !text.ends_with(['.', '?', '!', ':']) {
        text.push('.');
    }
    text
}

fn topic_page(topic: &Topic, width: usize, palette: Palette) -> String {
    let mut out = Writer::new(width, palette);
    out.paragraph(&ended(topic.about.to_owned()), 0);
    for block in topic.blocks {
        match block {
            Block::Title(title) => out.heading(title),
            Block::Text(text) => {
                if !out.titled {
                    out.gap();
                }
                out.paragraph(text, 0);
            }
            Block::Code(lines) => {
                out.gap();
                out.commands(lines);
            }
            Block::Items(items) => {
                if !out.titled {
                    out.gap();
                }
                out.rows(items);
            }
            Block::NewArchiveFormats => out.rows(&topics::new_archive_formats()),
        }
    }
    out.gap();
    out.paragraph("Run 'afc --help' for all commands and topics.", 0);
    out.text
}
