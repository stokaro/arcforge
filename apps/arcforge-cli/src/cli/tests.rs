//! Walks the whole tree: every command has its page, every page shows only
//! what exists, and the text is the one in `tests/help`.
//!
//! The pages are written for all systems on each system, so a change of one
//! shows in every test run. To accept it run
//! `ARCFORGE_UPDATE_HELP=1 cargo test -p arcforge-cli the_pages_are_the_accepted_ones`
//! and read the difference.

use std::collections::BTreeSet;
use std::path::Path;

use super::help::{asked, page, value_name};
use super::style::Palette;
use super::*;

const SYSTEMS: [System; 4] = [System::Linux, System::MacOs, System::Windows, System::Other];

/// Every command a user can see, groups too, and the program itself.
fn paths(tree: &clap::Command) -> Vec<String> {
    fn walk(command: &clap::Command, path: &str, found: &mut Vec<String>) {
        found.push(path.to_owned());
        for child in command
            .get_subcommands()
            .filter(|child| !child.is_hide_set())
        {
            let path = [path, child.get_name()].join(" ");
            walk(child, path.trim(), found);
        }
    }
    let mut found = Vec::new();
    walk(tree, "", &mut found);
    found
}

fn command<'a>(tree: &'a clap::Command, path: &str) -> &'a clap::Command {
    path.split_whitespace()
        .fold(tree, |command, name| command.find_subcommand(name).unwrap())
}

fn words(line: &str) -> Vec<OsString> {
    line.split_whitespace().map(OsString::from).collect()
}

/// What the program shows for a request for help.
fn shown(line: &str, system: System) -> String {
    match read(&words(line), system) {
        Ok(Request::Show(text)) => text,
        Ok(_) => panic!("afc {line}: not a page"),
        Err(error) => panic!("afc {line}: {}", error.message),
    }
}

/// A command line as a POSIX shell reads it, with a value for each variable.
fn shell_words(line: &str) -> Vec<OsString> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for character in line.chars() {
        match (character, quote) {
            ('\'' | '"', None) => {
                quote = Some(character);
                word.get_or_insert_default();
            }
            (character, Some(open)) if character == open => quote = None,
            (' ', None) => words.extend(word.take()),
            (character, _) => word.get_or_insert_default().push(character),
        }
    }
    words.extend(word);
    assert_eq!(quote, None, "{line}");
    words
        .into_iter()
        .take_while(|word| word != ">")
        .map(|word| match word.as_str() {
            "$host" | "$report" | "$view" => ABSOLUTE.into(),
            "$plan" | "$revision" => "0123456789abcdef".repeat(4).into(),
            _ => word.into(),
        })
        .collect()
}

/// A path from the root of the system the tests run on, for the examples'
/// `$host`, `$report` and `$view`.
const ABSOLUTE: &str = if cfg!(windows) {
    r"C:\absolute\path"
} else {
    "/absolute/path"
};

#[test]
fn every_command_has_one_page_and_every_page_a_command() {
    let mut known: Vec<_> = pages::PAGES.iter().map(|page| page.path).collect();
    let count = known.len();
    known.sort_unstable();
    known.dedup();
    assert_eq!(known.len(), count, "two pages for one command");
    let all: BTreeSet<_> = SYSTEMS
        .into_iter()
        .flat_map(|system| paths(&tree(system)).into_iter().skip(1))
        .collect();
    let known: BTreeSet<_> = known.into_iter().map(str::to_owned).collect();
    assert_eq!(all, known);
}

#[test]
fn a_page_names_only_what_exists() {
    let tree = tree(System::MacOs);
    for page in pages::PAGES {
        let command = command(&tree, page.path);
        assert!(!page.about.is_empty() && !page.about.ends_with('.'));
        assert!(page.outcome.ends_with('.'), "{}", page.path);
        assert!(!page.usage.is_empty() && !page.examples.is_empty());
        for usage in page.usage {
            let start = format!("afc {}", page.path);
            assert!(usage.starts_with(&start), "{usage}");
        }
        for name in page.short {
            assert!(
                command
                    .get_arguments()
                    .chain(tree.get_arguments())
                    .any(|option| option.get_long() == Some(name)),
                "{} has no --{name}",
                page.path
            );
        }
        for topic in page.topics {
            assert!(topics::topic(topic).is_some(), "{topic}");
        }
    }
}

/// Every option has text, and each command and option that a page, a topic or
/// a usage line writes out is accepted there.
#[test]
fn every_command_in_the_help_is_accepted() {
    let mut lines: Vec<(&str, &str)> = Vec::new();
    for page in pages::PAGES {
        lines.extend(page.examples.iter().map(|line| (page.path, *line)));
    }
    for topic in topics::TOPICS {
        for block in topic.blocks {
            if let topics::Block::Code(code) = block {
                lines.extend(code.iter().map(|line| (topic.name, *line)));
            }
        }
    }
    for (place, line) in lines {
        let Some(command) = line.strip_prefix("afc ") else {
            assert_eq!(line, "mkdir -m 700 views", "{place}");
            continue;
        };
        let first = command.split_whitespace().next().unwrap();
        let system = SYSTEMS.into_iter().find(|s| s.has(first)).unwrap();
        if let Err(error) = read(&shell_words(command), system) {
            panic!("{place}: {line}: {}", error.message);
        }
        assert!(line.chars().count() <= 110, "{line} has no room");
    }
    for root in SYSTEMS.map(tree) {
        for path in paths(&root) {
            for argument in command(&root, &path).get_arguments() {
                if argument.is_hide_set() {
                    continue;
                }
                let name = argument.get_id();
                assert!(argument.get_help().is_some(), "{path}: {name} has no text");
                if argument.get_action().takes_values() {
                    let value = value_name(argument).unwrap();
                    assert!(
                        value.chars().all(|letter| letter.is_ascii_lowercase()
                            || letter.is_ascii_digit()
                            || "-=|%[]".contains(letter)),
                        "{path}: {name} shows its value as {value}"
                    );
                }
            }
        }
    }
}
/// `'afc …'` in running text is a command that exists, with options that it
/// has.
#[test]
fn every_command_in_running_text_exists() {
    for system in SYSTEMS {
        let tree = tree(system);
        let mut texts: Vec<String> = paths(&tree)
            .iter()
            .map(|path| page(&tree, path, Detail::Long, None, 10_000, Palette::PLAIN))
            .collect();
        for topic in topics::TOPICS {
            let words = [topic.name.to_owned()];
            texts.push(
                asked(&tree, &words, 10_000, &mut Palette::PLAIN.clone())
                    .unwrap_or_else(|error| panic!("{}", error.message)),
            );
        }
        for text in texts {
            for quoted in text.split("'afc ").skip(1) {
                let line = quoted.split('\'').next().unwrap();
                let mut here = &tree;
                let mut named = false;
                for word in line.split(' ').take_while(|word| !word.starts_with('<')) {
                    if let Some(option) = word.strip_prefix("--") {
                        named = true;
                        assert!(
                            ["help", "version"].contains(&option)
                                || here
                                    .get_arguments()
                                    .chain(tree.get_arguments())
                                    .any(|known| !known.is_hide_set()
                                        && known.get_long() == Some(option)),
                            "'afc {line}' on {system:?}"
                        );
                    } else if let Some(child) = here
                        .find_subcommand(word)
                        .filter(|child| !child.is_hide_set())
                    {
                        here = child;
                        named = true;
                        if word == "help" {
                            break;
                        }
                    } else {
                        assert!(named, "'afc {line}' on {system:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn help_before_and_after_the_command_is_the_same_page() {
    for system in SYSTEMS {
        for path in paths(&tree(system)) {
            let long = shown(&format!("{path} --help"), system);
            assert_eq!(shown(&format!("help {path}"), system), long, "{path}");
            assert_eq!(shown(&format!("--help {path}"), system), long, "{path}");
            let short = shown(&format!("{path} -h"), system);
            assert!(long.len() >= short.len(), "{path}");
            // Help comes before everything else that is wrong or missing.
            assert_eq!(
                shown(&format!("{path} --no-such-option -h"), system),
                short,
                "{path}"
            );
        }
        assert_eq!(shown("", system), shown("-h", system));
        // A group alone shows its commands.
        assert_eq!(shown("names", system), shown("names -h", system));
    }
}

/// What the program calls itself with, and what another system has, is in no
/// page, script or list.
#[test]
fn hidden_commands_and_options_are_in_no_page() {
    for system in SYSTEMS {
        let tree = tree(system);
        let mut texts = vec![
            script(completion::Dialect::Bash, &tree),
            script(completion::Dialect::Zsh, &tree),
            script(completion::Dialect::Fish, &tree),
            script(completion::Dialect::PowerShell, &tree),
        ];
        for path in paths(&tree) {
            texts.push(page(&tree, &path, Detail::Long, None, 80, Palette::PLAIN));
            texts.push(page(&tree, &path, Detail::Short, None, 80, Palette::PLAIN));
        }
        let mut hidden = vec!["editor-saved", "__mc-", "post-action-helper"];
        if system != System::Windows {
            hidden.push("--self-extracting");
        } else {
            hidden.push("--after-notify");
        }
        if matches!(system, System::Windows | System::Other) {
            hidden.extend(["afc mc", "mc menu", "Midnight Commander"]);
        }
        if system != System::MacOs {
            hidden.extend(["quicklook", "Quick Look"]);
        }
        if system != System::Linux {
            hidden.extend(["afc mount", "idle-seconds"]);
        }
        for text in texts {
            for word in &hidden {
                assert!(!text.contains(word), "{word} on {system:?}: {text}");
            }
        }
    }
}

#[test]
fn mounting_a_read_only_folder_is_a_linux_command() {
    for system in SYSTEMS {
        let visible = matches!(system, System::Linux);
        assert_eq!(
            paths(&tree(system)).iter().any(|name| name == "mount"),
            visible
        );
        if !visible {
            let Err(error) = read(&words("mount example.zip"), system) else {
                panic!("mount should only be available on Linux");
            };
            assert_eq!(error.reason, Reason::Unavailable);
            assert!(error.message.contains("on Linux"));
        }
    }
    for line in [
        "mount example.zip",
        "mount --idle-seconds 1 a.tar",
        "mount --json photos.zip",
        "mount --include-protected --password-stdin photos.zip",
        "mount photos.7z --include-protected --ask-password --idle-seconds 10",
        "mount --list",
        "mount --list --json",
        "mount --unmount /private/archive-AbC123",
        "mount --json --unmount /private/archive-AbC123",
    ] {
        assert!(read(&words(line), System::Linux).is_ok(), "{line}");
    }
    for line in [
        "mount",
        "mount one.zip two.zip",
        "mount example.zip --list",
        "mount example.zip --unmount /tmp/archive-AbC123",
        "mount --unmount /tmp/archive-AbC123 --list",
        "mount --unmount",
        "mount --list --idle-seconds 10",
        "mount --unmount /tmp/archive-AbC123 --idle-seconds 10",
        "mount example.zip --idle-seconds 0",
        "mount example.zip --idle-seconds 86401",
        "mount example.zip --output /somewhere",
        "mount --ask-password example.zip",
        "mount --password-stdin example.zip",
        "mount --include-protected example.zip",
        "mount --include-protected --ask-password --password-stdin example.zip",
        "mount --include-protected --ask-password --list",
        "mount --include-protected --password-stdin --unmount /tmp/archive-AbC123",
    ] {
        assert!(read(&words(line), System::Linux).is_err(), "{line}");
    }
    let help = shown("mount --help", System::Linux);
    for phrase in [
        "read-only",
        "Ctrl+C",
        "FUSE",
        "--idle-seconds",
        "--include-protected",
        "--list",
        "--unmount",
    ] {
        assert!(help.contains(phrase), "missing {phrase} in {help}");
    }
}

#[test]
fn a_command_of_another_system_says_where_it_works() {
    for (line, system, place) in [
        ("mc menu install", System::Windows, "on Linux and macOS"),
        ("mc -h", System::Other, "on Linux and macOS"),
        ("quicklook status", System::Linux, "on macOS"),
    ] {
        let Err(error) = read(&words(line), system) else {
            panic!("{line} was accepted");
        };
        assert_eq!(error.reason, Reason::Unavailable);
        assert!(error.message.contains(place), "{}", error.message);
    }
    let Err(error) = read(&words("quiklook status"), System::Windows) else {
        panic!("an unknown command was accepted");
    };
    assert_eq!(error.suggestion, None);
}

/// Options of one command are refused by the others, and each takes what its
/// page says.
#[test]
fn an_option_belongs_to_its_command() {
    for (line, option) in [
        ("list a.zip --output b", "--output"),
        ("create a.zip b --entry 1", "--entry"),
        ("delete a.zip --entry 1 -o b.zip --level 3", "--level"),
        ("extract a.zip -o b --in-place", "--in-place"),
        ("formats --ask-password", "--ask-password"),
        ("mc menu install --host /a", "--host"),
        ("list a.zip --csv --dry-run", "--dry-run"),
    ] {
        let Err(error) = read(&words(line), System::MacOs) else {
            panic!("{line} was accepted");
        };
        assert_eq!(error.reason, Reason::UnknownOption, "{line}");
        assert_eq!(error.argument.as_deref(), Some(option), "{line}");
    }
}

/// The first page answers what the program is for without scrolling.
#[test]
fn the_first_page_fits_a_small_terminal() {
    for system in SYSTEMS {
        let text = shown("", system);
        assert!(text.lines().count() <= 24, "{text}");
        assert!(text.lines().all(|line| line.chars().count() <= 80));
    }
}

#[test]
fn a_page_about_one_format_leaves_out_what_the_format_does_not_take() {
    let rar = shown("create --format rar --help", System::Linux);
    let zstd = shown("create --format zstd --help", System::Linux);
    assert!(rar.contains("--recovery-record"));
    assert!(!zstd.contains("--recovery-record"));
    assert!(zstd.contains("--level <level>"));
    let tar = shown("create --help --format tar", System::Linux);
    assert!(!tar.contains("--level <level>"), "{tar}");
    // A format that is not one shows the page for all.
    assert_eq!(
        shown("create --format nothing --help", System::Linux),
        shown("create --help", System::Linux)
    );
}

/// No line is wider than the terminal unless one word is, or in the narrowest
/// the name of an option with its value. A narrow page has the words of a wide
/// one.
#[test]
fn a_page_fits_its_width_and_loses_no_word() {
    for tree in SYSTEMS.map(tree) {
        for path in paths(&tree) {
            for detail in [Detail::Short, Detail::Long] {
                let words = |width| -> Vec<String> {
                    page(&tree, &path, detail, None, width, Palette::PLAIN)
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect()
                };
                let wide = words(120);
                for width in [40, 60, 80, 120] {
                    assert_eq!(words(width), wide, "{path} at {width}");
                    for line in page(&tree, &path, detail, None, width, Palette::PLAIN).lines() {
                        let name = line.trim_start().starts_with('-');
                        assert!(
                            line.chars().count() <= width
                                || line.split_whitespace().count() == 1
                                || name && width == 40,
                            "{path} at {width}: {line}"
                        );
                    }
                }
            }
        }
    }
}

/// Color changes how a page looks and not what it says.
#[test]
fn a_page_in_color_has_the_same_text() {
    let tree = tree(System::Linux);
    for path in paths(&tree) {
        let colored = page(&tree, &path, Detail::Long, None, 80, Palette::COLOR);
        assert!(colored.contains("\x1b[1mUsage\x1b[0m"));
        let mut plain = String::new();
        for (index, piece) in colored.split('\x1b').enumerate() {
            plain.push_str(match index {
                0 => piece,
                _ => piece.split_once('m').unwrap().1,
            });
        }
        assert_eq!(
            plain,
            page(&tree, &path, Detail::Long, None, 80, Palette::PLAIN)
        );
    }
}

fn accept(name: &str, text: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/help")
        .join(name);
    if std::env::var_os("ARCFORGE_UPDATE_HELP").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        return;
    }
    let accepted = std::fs::read_to_string(&path).unwrap_or_default();
    if accepted != text {
        let line = accepted
            .lines()
            .zip(text.lines())
            .position(|(accepted, text)| accepted != text)
            .unwrap_or_else(|| accepted.lines().count().min(text.lines().count()));
        panic!(
            "the help differs from {} at line {}:\naccepted: {:?}\nnow:      {:?}\nRun ARCFORGE_UPDATE_HELP=1 cargo test -p arcforge-cli the_pages_are_the_accepted_ones and read the difference.",
            path.display(),
            line + 1,
            accepted.lines().nth(line),
            text.lines().nth(line),
        );
    }
}

/// The lines of `there` that `here` does not have, and the other way around.
fn changed(there: &str, here: &str) -> String {
    let lines = |text: &str, other: &str, sign: &str| -> String {
        text.lines()
            .filter(|line| !other.lines().any(|known| known == *line))
            .map(|line| format!("{sign} {line}\n"))
            .collect()
    };
    lines(there, here, "-") + &lines(here, there, "+")
}

/// All pages at 80 columns for macOS, plus the extra pages and lines
/// that differ on Linux and Windows. At 60 and 120 columns the pages that a person
/// meets first; the test above holds for the others at every width.
#[test]
fn the_pages_are_the_accepted_ones() {
    let macos = tree(System::MacOs);
    let write = |line: &str, text: &str| format!("$ afc {line}\n{text}\n");
    let mut all = write("", &shown("", System::MacOs));
    for path in paths(&macos) {
        for (option, detail) in [("-h", Detail::Short), ("--help", Detail::Long)] {
            let line = format!("{path} {option}");
            all.push_str(&write(
                line.trim(),
                &page(&macos, &path, detail, None, 80, Palette::PLAIN),
            ));
        }
    }
    for topic in topics::TOPICS {
        let text = asked(
            &macos,
            &[topic.name.into()],
            80,
            &mut Palette::PLAIN.clone(),
        );
        let text = text.unwrap_or_else(|error| panic!("{}", error.message));
        all.push_str(&write(&format!("help {}", topic.name), &text));
    }
    for format in arcforge_core::archive::preset::PresetFormat::writable() {
        let name = format.name();
        all.push_str(&write(
            &format!("create --format {name} -h"),
            &page(
                &macos,
                "create",
                Detail::Short,
                Some(&name),
                80,
                Palette::PLAIN,
            ),
        ));
    }
    accept("80-columns.txt", &all);

    for width in [60, 120] {
        let mut text = write(
            "--help",
            &page(&macos, "", Detail::Long, None, width, Palette::PLAIN),
        );
        for path in paths(&macos) {
            text.push_str(&write(
                format!("{path} -h").trim(),
                &page(&macos, &path, Detail::Short, None, width, Palette::PLAIN),
            ));
        }
        for path in ["create", "extract", "mc view install"] {
            text.push_str(&write(
                &format!("{path} --help"),
                &page(&macos, path, Detail::Long, None, width, Palette::PLAIN),
            ));
        }
        accept(&format!("{width}-columns.txt"), &text);
    }

    for (system, file) in [
        (System::Linux, "linux.txt"),
        (System::Windows, "windows.txt"),
    ] {
        let tree = tree(system);
        let mut text = String::new();
        for path in paths(&tree) {
            for (option, detail) in [("-h", Detail::Short), ("--help", Detail::Long)] {
                let here = page(&tree, &path, detail, None, 80, Palette::PLAIN);
                if !System::MacOs.has(path.split_whitespace().next().unwrap_or_default()) {
                    text.push_str(&write(&format!("{path} {option}"), &here));
                    continue;
                }
                let there = page(&macos, &path, detail, None, 80, Palette::PLAIN);
                if here != there {
                    text.push_str(&write(
                        format!("{path} {option}").trim(),
                        &changed(&there, &here),
                    ));
                }
            }
        }
        accept(file, &text);
    }
}

/// A list of values in a script is the list that the command takes.
#[test]
fn a_completion_script_has_every_command_and_option() {
    for system in SYSTEMS {
        let tree = tree(system);
        for shell in completion::Dialect::ALL {
            let script = script(shell, &tree);
            for path in paths(&tree) {
                let command = command(&tree, &path);
                for option in command
                    .get_arguments()
                    .filter(|option| !option.is_hide_set())
                {
                    let Some(long) = option.get_long() else {
                        continue;
                    };
                    let written = match shell {
                        completion::Dialect::Fish => format!("-l {long}"),
                        _ => format!("--{long}"),
                    };
                    assert!(script.contains(&written), "{shell:?}: {path} --{long}");
                    for value in option.get_possible_values() {
                        if option.get_action().takes_values() && !value.is_hide_set() {
                            assert!(
                                script.contains(value.get_name()),
                                "{shell:?}: {path} --{long} {}",
                                value.get_name()
                            );
                        }
                    }
                }
                assert!(script.contains(command.get_name()));
            }
        }
    }
}

/// The commands of a shell line in a code block: `afc …` at its start, or
/// after a pipe, `&&`, `;` or `$(`, up to a redirection or the end.
fn commands_in(line: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = line.trim_start_matches("$ ");
    loop {
        let start = if rest.starts_with("afc ") {
            Some(0)
        } else {
            ["| afc ", "&& afc ", "; afc ", "$(afc "]
                .iter()
                .filter_map(|mark| rest.find(mark).map(|at| at + mark.len() - 4))
                .min()
        };
        let Some(start) = start else { break };
        rest = &rest[start + 4..];
        let end = [" |", " &&", ";", ")", " >", " 2>", " <"]
            .iter()
            .filter_map(|mark| rest.find(mark))
            .min()
            .unwrap_or(rest.len());
        found.push(rest[..end].trim().to_owned());
        rest = &rest[end..];
    }
    found
}

/// A value that the documentation leaves to the reader, such as `"$REV"` or
/// `REVIEW_ID`, in place of an option's checked value: one that the option
/// accepts.
fn placeholders(words: Vec<OsString>) -> Vec<OsString> {
    let mut previous = OsString::new();
    let mut result = Vec::new();
    for word in words {
        // A path from the root of a Unix system is not one on Windows,
        // where the tests may run.
        let word = match word.to_str() {
            Some(path) if cfg!(windows) && path.starts_with('/') => format!("C:{path}").into(),
            _ => word,
        };
        let text = word.to_string_lossy();
        let open = text.starts_with('$')
            || text.len() > 2
                && text.chars().all(|letter| {
                    letter.is_ascii_uppercase() || letter.is_ascii_digit() || letter == '_'
                });
        let value = match previous.to_str() {
            Some("--entry") if open => "0".into(),
            Some(
                "--metadata-revision"
                | "--view-revision"
                | "--expect"
                | "--expect-rewrite"
                | "--expect-plan",
            ) if open => "0123456789abcdef".repeat(4).into(),
            _ => word,
        };
        previous = value.clone();
        result.push(value);
    }
    result
}

/// Every `afc` command in a code block of the documentation is one that
/// some system accepts.
#[test]
fn every_command_in_the_docs_is_accepted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![root.join("README.md")];
    let mut folders = vec![root.join("docs")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            // Evidence of earlier runs keeps the commands that ran then.
            if path.ends_with("docs/verification") {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "md") {
                files.push(path);
            }
        }
    }
    let mut checked = 0;
    let mut refused = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let mut fenced = false;
        let mut joined = String::new();
        for line in text.lines() {
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                continue;
            }
            // A Markdown code block is fenced or indented by four spaces.
            let indented = line.starts_with("    ")
                && ["afc ", "$ afc "]
                    .iter()
                    .any(|start| line.trim_start().starts_with(start));
            if !fenced && !indented {
                continue;
            }
            if let Some(start) = line.strip_suffix('\\') {
                joined.push_str(start);
                continue;
            }
            joined.push_str(line);
            let line = std::mem::take(&mut joined);
            for command in commands_in(line.trim()) {
                checked += 1;
                let words = placeholders(shell_words(&command));
                if SYSTEMS.iter().all(|system| read(&words, *system).is_err()) {
                    let error = read(&words, System::MacOs).err().unwrap();
                    refused.push(format!(
                        "{}: afc {command}: {}",
                        file.strip_prefix(&root).unwrap_or(&file).display(),
                        error.message
                    ));
                }
            }
        }
    }
    assert!(checked > 100, "only {checked} commands found");
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

#[test]
fn self_extracting_cpu_is_optional_and_never_takes_the_destination() {
    use super::commands::SfxTarget;
    let cmd = tree(System::Windows);
    for (flag, cpu) in [
        ("--self-extracting", SfxTarget::Native),
        ("--self-extracting=native", SfxTarget::Native),
        ("--self-extracting=x64", SfxTarget::X64),
    ] {
        let matches = cmd
            .clone()
            .try_get_matches_from([
                "afc",
                "create",
                flag,
                "Notes.exe",
                "Readme",
                "--format",
                "7z",
            ])
            .unwrap();
        let create = matches.subcommand_matches("create").unwrap();
        assert_eq!(create.get_one::<SfxTarget>("self_extracting"), Some(&cpu));
        assert_eq!(
            create.get_one::<std::path::PathBuf>("archive").unwrap(),
            Path::new("Notes.exe")
        );
    }
    assert!(
        cmd.try_get_matches_from(["afc", "create", "--self-extracting=unknown", "Notes.exe"])
            .is_err()
    );
    let help = shown("create --self-extracting --help", System::Windows);
    assert!(
        help.contains("--self-extracting[=<cpu>]"),
        "missing optional CPU syntax"
    );
}

#[test]
fn windows_cpu_completion_uses_an_equals_sign() {
    let code = script(completion::Dialect::PowerShell, &tree(System::Windows));
    assert!(code.contains("'--self-extracting=x64'"));
    assert!(!code.contains("'afc;create --self-extracting' { 'native'; 'x64'"));
}
