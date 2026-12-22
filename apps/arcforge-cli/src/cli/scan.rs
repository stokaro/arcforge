//! A first look at the arguments, before they are parsed: which command is
//! meant, and whether help or JSON was asked for. Both matter also when the
//! rest of the line is wrong.

use std::ffi::{OsStr, OsString};

use clap::{Arg, Command};

/// How much of a page to show.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Detail {
    /// `-h`
    Short,
    /// `--help`
    Long,
}

#[derive(Debug, Default, Eq, PartialEq)]
pub(crate) struct Scan {
    /// The commands from the first to the last that exists.
    pub path: Vec<String>,
    /// The word after them that is no command, where one has to follow.
    pub unknown: Option<OsString>,
    pub help: Option<Detail>,
    pub json: bool,
    pub format: Option<OsString>,
    pub color: Option<OsString>,
}

impl Scan {
    /// Look at `args` with the options and commands of `tree`, whose global
    /// options are those of its top.
    pub fn new(tree: &Command, args: &[OsString]) -> Self {
        let mut scan = Self::default();
        let mut command = tree;
        let mut args = args.iter().peekable();
        while let Some(argument) = args.next() {
            let bytes = argument.as_encoded_bytes();
            if bytes == b"--" {
                // What follows is a name, also when it looks like an option.
                break;
            }
            if let Some(long) = bytes.strip_prefix(b"--") {
                let (name, value) = match long.iter().position(|&byte| byte == b'=') {
                    Some(at) => (&long[..at], Some(tail(argument, 2 + at + 1))),
                    None => (long, None),
                };
                let Ok(name) = std::str::from_utf8(name) else {
                    continue;
                };
                if name == "help" {
                    scan.help.get_or_insert(Detail::Long);
                    continue;
                }
                scan.json |= name == "json";
                let find = |command: &Command| {
                    command
                        .get_arguments()
                        .find(|option| option.get_long() == Some(name))
                        .filter(|option| takes_value(option))
                        .cloned()
                };
                if let Some(option) = find(command).or_else(|| find(tree)) {
                    let value = value.or_else(|| following(&option, &mut args));
                    scan.note(name, value);
                }
            } else if bytes.len() > 1 && bytes[0] == b'-' {
                scan.cluster(command, tree, argument, &mut args);
            } else if scan.unknown.is_none() && command.has_subcommands() {
                match argument
                    .to_str()
                    .and_then(|name| command.find_subcommand(name))
                {
                    Some(child) => {
                        scan.path.push(child.get_name().to_owned());
                        command = child;
                    }
                    // What follows may still say how the error is shown.
                    None => scan.unknown = Some(argument.clone()),
                }
            }
        }
        scan
    }

    /// Short options written together, such as `-qf zip`.
    fn cluster<'a>(
        &mut self,
        command: &Command,
        tree: &Command,
        argument: &OsStr,
        args: &mut std::iter::Peekable<impl Iterator<Item = &'a OsString>>,
    ) {
        let Some(text) = argument.to_str() else {
            return;
        };
        for (at, short) in text.char_indices().skip(1) {
            if short == 'h' {
                self.help.get_or_insert(Detail::Short);
                continue;
            }
            let find = |command: &Command| {
                command
                    .get_arguments()
                    .find(|option| option.get_short() == Some(short))
                    .filter(|option| takes_value(option))
                    .cloned()
            };
            if let Some(option) = find(command).or_else(|| find(tree)) {
                let rest = &text[at + short.len_utf8()..];
                let value = if rest.is_empty() {
                    following(&option, args)
                } else {
                    Some(rest.strip_prefix('=').unwrap_or(rest).into())
                };
                self.note(option.get_long().unwrap_or_default(), value);
                return;
            }
        }
    }

    fn note(&mut self, option: &str, value: Option<OsString>) {
        match option {
            "format" => self.format = value,
            "color" => self.color = value,
            _ => {}
        }
    }

    /// The command with spaces between its words.
    pub fn command(&self) -> String {
        self.path.join(" ")
    }
}

fn takes_value(option: &Arg) -> bool {
    option.get_action().takes_values()
}

/// The next argument when it is the value of `option`: not one that looks
/// like an option, unless the option says that it takes those. `--help` in
/// this place asks for no help: a script whose value turns out to be `-h`
/// must get the error of a missing value, not a page and exit code 0.
fn following<'a>(
    option: &Arg,
    args: &mut std::iter::Peekable<impl Iterator<Item = &'a OsString>>,
) -> Option<OsString> {
    if option.is_require_equals_set() {
        return None;
    }
    let value = args.next_if(|next| {
        let bytes = next.as_encoded_bytes();
        bytes == b"-" || !bytes.starts_with(b"-") || option.is_allow_hyphen_values_set()
    });
    if value.is_none() {
        args.next_if(|next| *next == "-h" || *next == "--help");
    }
    value.cloned()
}

/// What follows the first `at` bytes, all ASCII, of an argument.
fn tail(argument: &OsStr, at: usize) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        OsStr::from_bytes(&argument.as_bytes()[at..]).to_owned()
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
        let units: Vec<u16> = argument.encode_wide().skip(at).collect();
        OsString::from_wide(&units)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{System, tree};
    use super::*;

    fn scan(args: &[&str]) -> Scan {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        Scan::new(&tree(System::MacOs), &args)
    }

    #[test]
    fn the_command_is_found_past_options_and_their_values() {
        let found = scan(&["-q", "--color", "never", "mc", "view", "install", "x"]);
        assert_eq!(found.command(), "mc view install");
        assert_eq!(found.color.unwrap(), "never");
        assert_eq!(found.unknown, None);
        // The value of an option is not a command.
        assert_eq!(scan(&["--color", "list", "info"]).command(), "info");
        let found = scan(&["names", "convrt", "--help"]);
        assert_eq!(found.command(), "names");
        assert_eq!(found.unknown.unwrap(), "convrt");
    }

    #[test]
    fn help_is_found_unless_it_is_a_value_or_a_name() {
        assert_eq!(scan(&["extract", "-h"]).help, Some(Detail::Short));
        assert_eq!(
            scan(&["extract", "a.zip", "--help"]).help,
            Some(Detail::Long)
        );
        assert_eq!(scan(&["-qh"]).help, Some(Detail::Short));
        assert_eq!(scan(&["extract", "-h", "--help"]).help, Some(Detail::Short));
        assert_eq!(scan(&["extract", "--", "--help"]).help, None);
        // --output has no value here, and that is what the answer is about.
        assert_eq!(scan(&["extract", "-o", "--help"]).help, None);
        assert_eq!(scan(&["extract", "--output", "-h"]).help, None);
        // An argument of a program may.
        let run = ["extract", "--after-run-argument", "--help"];
        assert_eq!(scan(&run).help, None);
        assert_eq!(scan(&["comment", "a", "--text=--help"]).help, None);
    }

    #[test]
    fn json_and_the_format_are_found() {
        let found = scan(&["create", "--format", "rar", "--json", "--help"]);
        assert!(found.json);
        assert_eq!(found.format.unwrap(), "rar");
        assert_eq!(scan(&["create", "--format=7z"]).format.unwrap(), "7z");
        assert_eq!(scan(&["create", "-f7z"]).format.unwrap(), "7z");
        assert!(scan(&["lsit", "a.zip", "--json"]).json);
        let found = scan(&["lsit", "list", "--color", "never"]);
        assert_eq!(found.command(), "");
        assert_eq!(found.color.unwrap(), "never");
        assert!(!scan(&["lsit", "--", "--json"]).json);
        assert!(!scan(&["list", "--", "--json"]).json);
        assert!(!scan(&["extract", "--after-run-argument", "--json"]).json);
    }
}
