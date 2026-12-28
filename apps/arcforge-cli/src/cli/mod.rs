//! The command line of `afc`: one tree of commands, from which parsing, help,
//! suggestions, completion and the `commands` list come. See
//! docs/decisions/cli.md.

pub(crate) mod args;
pub(crate) mod commands;
mod completion;
mod discovery;
mod help;
mod pages;
pub(crate) mod rules;
mod scan;
pub(crate) mod style;
#[cfg(test)]
mod tests;
mod topics;
pub(crate) mod usage;
pub(crate) mod values;

use std::ffi::OsString;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{CommandFactory as _, FromArgMatches as _, Parser as _};

use crate::{Output, envelope};
use args::Color;
use commands::{Cli, Command, Private};
use scan::{Detail, Scan};
use usage::{Reason, Usage};

pub(crate) use completion::script;
pub(crate) use discovery::output as discovery;

/// The system that help, completion and the commands are for. It is a value
/// so that a test can look at the pages of another system.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum System {
    Linux,
    MacOs,
    Windows,
    /// A system ArcForge is built for without any integration, such as
    /// FreeBSD.
    Other,
}

impl System {
    pub const CURRENT: Self = if cfg!(target_os = "macos") {
        Self::MacOs
    } else if cfg!(windows) {
        Self::Windows
    } else if cfg!(target_os = "linux") {
        Self::Linux
    } else {
        Self::Other
    };

    /// Where a command of this name works, or `None` for everywhere.
    fn only(command: &str) -> Option<(&'static [Self], &'static str)> {
        match command {
            "mc" => Some((&[Self::Linux, Self::MacOs], "on Linux and macOS")),
            "mount" => Some((&[Self::Linux], "on Linux")),
            "quicklook" => Some((&[Self::MacOs], "on macOS")),
            _ => None,
        }
    }

    fn has(self, command: &str) -> bool {
        Self::only(command).is_none_or(|(systems, _)| systems.contains(&self))
    }
}

/// The whole tree as it is on `system`, each command with its page. What
/// another system has is in it, hidden.
pub(crate) fn tree(system: System) -> clap::Command {
    // `mut_subcommand` and `mut_arg` would move what they change to the end.
    let root = Cli::command().mut_subcommands(|command| {
        let name = command.get_name().to_owned();
        let command = if system.has(&name) {
            command
        } else {
            command.hide(true)
        };
        match name.as_str() {
            "create" if system != System::Windows => hide(command, "self_extracting"),
            "extract" => command.mut_args(|argument| match argument.get_id().as_str() {
                "apple_double" => {
                    argument.value_parser(values::apple_double(system == System::MacOs))
                }
                _ => argument,
            }),
            _ => command,
        }
    });
    let root = if system == System::Windows {
        without_notifications(root)
    } else {
        root
    };
    with_pages(root, &mut Vec::new())
}

fn hide(command: clap::Command, option: &str) -> clap::Command {
    command.mut_args(|argument| {
        let hidden = argument.get_id() == option;
        if hidden {
            argument.hide(true)
        } else {
            argument
        }
    })
}

fn without_notifications(command: clap::Command) -> clap::Command {
    hide(command, "after_notify").mut_subcommands(without_notifications)
}

fn with_pages(command: clap::Command, path: &mut Vec<String>) -> clap::Command {
    let mut command = command;
    if let Some(page) = pages::page(&path.join(" ")) {
        command = command
            .about(page.about)
            .long_about(page.outcome)
            .override_usage(page.usage.join("\n"));
    }
    command.mut_subcommands(|child| {
        path.push(child.get_name().to_owned());
        let child = with_pages(child, path);
        path.pop();
        child
    })
}

/// What a command line asks for.
pub(crate) enum Request {
    Run(Box<Cli>),
    /// Help, already written.
    Show(String),
    /// A call from ArcForge itself.
    Private(Private),
}

impl Request {
    /// Whether this is part of the Midnight Commander integration.
    pub fn is_midnight_commander(&self) -> bool {
        match self {
            Self::Run(cli) => matches!(cli.command, Some(Command::Mc(_))),
            Self::Show(_) => false,
            Self::Private(call) => !matches!(call, Private::EditorSaved(_)),
        }
    }
}

/// Read a command line. An `Err` is a mistake in it.
pub(crate) fn read(args: &[OsString], system: System) -> Result<Request, Usage> {
    style::set_color(Color::Auto);
    usage::set_command("");
    envelope::set_json(false);
    if let Some(name) = args.first()
        && <Private as clap::Subcommand>::has_subcommand(&name.to_string_lossy())
    {
        usage::set_command(&name.to_string_lossy());
        return Private::try_parse_from(program_and(args))
            .map(Request::Private)
            .map_err(|error| Usage::from_clap(&error, &name.to_string_lossy()));
    }
    let tree = tree(system);
    let scan = Scan::new(&tree, args);
    let command = scan.command();
    usage::set_command(&command);
    envelope::set_json(scan.json || command == "inventory");
    if let Some(color) = scan.color.as_ref().and_then(|color| color.to_str()) {
        style::set_color(match color {
            "always" => Color::Always,
            "never" => Color::Never,
            _ => Color::Auto,
        });
    }
    if let Some(name) = scan.path.first()
        && let Some((systems, where_)) = System::only(name)
        && !systems.contains(&system)
    {
        usage::set_command("");
        return Err(
            Usage::new(Reason::Unavailable, format!("'{name}' works only {where_}")).about(name),
        );
    }
    let show = |detail| {
        let format = scan.format.as_ref().and_then(|format| format.to_str());
        Request::Show(help::page(
            &tree,
            &command,
            detail,
            format,
            style::width(),
            style::Palette::stdout(),
        ))
    };
    if let Some(detail) = scan.help
        && scan.unknown.is_none()
    {
        return Ok(show(detail));
    }
    if let Some(answer) = known_mistake(&scan, args) {
        return Err(answer);
    }
    let matches = match tree.clone().try_get_matches_from(program_and(args)) {
        Ok(matches) => matches,
        // A group alone shows what is in it.
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand | ErrorKind::MissingSubcommand
            ) =>
        {
            return Ok(show(Detail::Short));
        }
        Err(error) => return Err(mistake(&error, &tree, &scan)),
    };
    refuse_pipes(&matches)?;
    let cli = Cli::from_arg_matches(&matches).map_err(|error| mistake(&error, &tree, &scan))?;
    if cli.global.quiet && cli.global.verbose {
        return Err(
            Usage::conflict("'--quiet' cannot be combined with '--verbose'").about("--quiet"),
        );
    }
    style::set(&cli.global);
    match &cli.command {
        Some(_) if cli.version => Err(Usage::conflict(
            "'--version' is for afc alone, without a command",
        )
        .about("--version")),
        None if !cli.version => Ok(show(Detail::Short)),
        Some(Command::Help(asked)) => {
            let mut palette = style::Palette::stdout();
            help::asked(&tree, &asked.path, style::width(), &mut palette).map(Request::Show)
        }
        _ => Ok(Request::Run(Box::new(cli))),
    }
}

/// In other programs `-` stands for standard input or output. ArcForge reads and
/// checks files, so it would only look for one with this name (#1157).
fn refuse_pipes(matches: &clap::ArgMatches) -> Result<(), Usage> {
    const FILES: [&str; 10] = [
        "archive",
        "destination",
        "directory",
        "each",
        "file",
        "inputs",
        "into",
        "output",
        "part",
        "volume",
    ];
    let mut matches = matches;
    while let Some((_, inner)) = matches.subcommand() {
        matches = inner;
    }
    let is_pipe = |id: &&str| {
        let values = matches.try_get_raw(id).ok().flatten();
        values.is_some_and(|mut values| values.any(|value| value == "-"))
    };
    if FILES.iter().any(is_pipe) {
        return Err(Usage::invalid(
            "'-' does not stand for standard input or output here: afc reads and writes files, not pipes. Give a file name, or './-' for a file that is called -",
        )
        .about("-"));
    }
    Ok(())
}

fn program_and(args: &[OsString]) -> impl Iterator<Item = OsString> + Clone {
    std::iter::once(OsString::from("afc")).chain(args.iter().cloned())
}

/// The answer to an error of clap. A suggestion that is hidden on this
/// system is left out.
fn mistake(error: &clap::Error, tree: &clap::Command, scan: &Scan) -> Usage {
    let command = scan.command();
    let mut usage = Usage::from_clap(error, &command);
    let here = scan
        .path
        .iter()
        .try_fold(tree, |command, name| command.find_subcommand(name))
        .unwrap_or(tree);
    if usage.reason == Reason::UnknownCommand {
        let names = match error.get(ContextKind::SuggestedSubcommand) {
            Some(ContextValue::Strings(names)) => names.clone(),
            Some(ContextValue::String(name)) => vec![name.clone()],
            _ => Vec::new(),
        };
        // The closest is the last.
        usage.suggestion = names.into_iter().rev().find(|name| {
            here.find_subcommand(name)
                .is_some_and(|child| !child.is_hide_set())
        });
        if let Some(name) = usage.suggestion.take() {
            let whole = [command.as_str(), &name].join(" ");
            usage.suggestion = Some(usage::spoken(whole.trim(), ""));
        }
    }
    if usage.reason == Reason::UnknownOption
        && usage
            .argument
            .as_ref()
            .is_some_and(|name| !name.starts_with("--"))
    {
        usage.next = Some(format!(
            "A name that starts with a hyphen goes after '--'. Run '{}' for the options.",
            usage::spoken(&command, "--help")
        ));
    }
    if usage.reason == Reason::UnknownOption
        && let Some(name) = &usage.suggestion
    {
        let visible = here
            .get_arguments()
            .chain(tree.get_arguments().filter(|option| option.is_global_set()))
            .any(|option| {
                !option.is_hide_set()
                    && option
                        .get_long()
                        .is_some_and(|long| name.strip_prefix("--") == Some(long))
            });
        if !visible {
            usage.suggestion = None;
        }
    }
    usage
}

/// Mistakes with a better answer than that an option is unknown.
fn known_mistake(scan: &Scan, args: &[OsString]) -> Option<Usage> {
    let given = |option: &str| {
        args.iter()
            .take_while(|argument| *argument != "--")
            .any(|argument| {
                argument.to_str().is_some_and(|argument| {
                    argument == option
                        || argument
                            .strip_prefix(option)
                            .is_some_and(|rest| rest.starts_with('='))
                })
            })
    };
    let command = scan.command();
    match command.as_str() {
        "mc menu uninstall" | "mc view uninstall" if given("--remove") => {
            let what = if command == "mc menu uninstall" {
                "the F2 action"
            } else {
                "the rule for prepared views"
            };
            Some(
                Usage::new(
                    Reason::UnknownOption,
                    format!("'uninstall' already removes {what}. Drop '--remove'."),
                )
                .about("--remove")
                .next(format!(
                    "Preview with 'afc {command} --dry-run'.\nApply with 'afc {command}'."
                )),
            )
        }
        "inventory" if given("--json") => Some(
            Usage::new(
                Reason::UnknownOption,
                "the output of 'inventory' is always JSON. Drop '--json'.",
            )
            .about("--json"),
        ),
        "update" | "delete" | "rename" | "move" | "copy" | "mkdir" | "comment" | "password"
        | "names convert" | "cleanup"
            if given("--inner") =>
        {
            Some(
                Usage::new(
                    Reason::UnknownOption,
                    format!("'{command}' cannot change an archive inside another one"),
                )
                .about("--inner")
                .next("Extract the inner archive first, change it, and put it back with 'afc update'."),
            )
        }
        "create" | "update" if given("--list-affected") => Some(
            Usage::new(
                Reason::UnknownOption,
                format!("'{command}' shows what it takes with '--dry-run', not with '--list-affected'"),
            )
            .about("--list-affected"),
        ),
        _ => None,
    }
}

/// Help is written to standard output and always succeeds.
pub(crate) fn shown(text: String) -> Output {
    Output { code: 0, text }
}
