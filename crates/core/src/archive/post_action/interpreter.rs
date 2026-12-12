//! Which argument an interpreter runs as its script.
//!
//! A plan may hand the path of an archive, or of what came out of it, to any
//! program as data. An interpreter runs one of its arguments, so a plan that
//! gives it such a path needs a script of the user's own before that. To tell
//! the script from an option and its value, the options are listed here. An
//! option that is not listed is refused together with a placeholder, because
//! the argument after it could be its value or the script.
//!
//! This is about the programs whose work is to run another file. What any
//! other program does with the files it is given is up to that program.

use std::path::{Path, PathBuf};

use super::plan::{ProgramArgument, shown};

/// The options of a kind of interpreter. Letters can share an argument, as
/// in `-eu`. A whole option that ends in `*` stands for any ending. Only what
/// every program in `names` reads the same way is listed.
struct Rules {
    names: &'static [&'static str],
    runs: Runs,
    /// Letters without a value.
    flags: &'static str,
    /// Letters with a value: the rest of the argument, or else the next one.
    values: &'static str,
    /// Letters whose value is the next argument even when more letters follow.
    next: &'static str,
    /// Letters with an optional value, which is the rest of the argument.
    attached: &'static str,
    /// Letters that a number can follow.
    numbers: &'static str,
    /// Letters of options that hold the program itself, or name a module.
    code: &'static str,
    /// Letters that make it read the program from its standard input.
    stdin: &'static str,
    words: &'static [&'static str],
    word_values: &'static [&'static str],
    word_code: &'static [&'static str],
    /// Options that the script follows.
    script: &'static [&'static str],
    /// Arguments that end the options.
    ends: &'static [&'static str],
}

/// What the first argument that is no option is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Runs {
    Script,
    /// The program itself, as text.
    Code,
    /// Another program with its arguments, after this many other ones.
    Command(usize),
    /// The name of a command that is built in.
    BuiltIn,
    /// The arguments become a command line, or name what to load, in a way
    /// that cannot be told apart here.
    Anything,
}

const NONE: Rules = Rules {
    names: &[],
    runs: Runs::Script,
    flags: "",
    values: "",
    next: "",
    attached: "",
    numbers: "",
    code: "",
    stdin: "",
    words: &[],
    word_values: &[],
    word_code: &[],
    script: &[],
    ends: &["--"],
};

static RULES: [Rules; 23] = [
    Rules {
        names: &["sh", "ash", "bash", "dash", "ksh", "mksh", "zsh"],
        flags: "abefhiklmnpruvxBCEH",
        next: "oO",
        code: "c",
        stdin: "s",
        words: &[
            "--login",
            "--norc",
            "--noprofile",
            "--posix",
            "--restricted",
            "--verbose",
        ],
        word_values: &["--rcfile", "--init-file"],
        ends: &["--", "-"],
        ..NONE
    },
    Rules {
        names: &["fish"],
        flags: "ilnNP",
        code: "c",
        words: &["--login", "--interactive", "--no-config", "--private"],
        ..NONE
    },
    Rules {
        names: &["csh", "tcsh"],
        flags: "efinvxVX",
        code: "c",
        stdin: "s",
        ..NONE
    },
    Rules {
        names: &["python", "pythonw", "pypy", "py"],
        flags: "bBdEiIOPqRsSuvx",
        values: "WX",
        code: "cm",
        // The version to use, of the launcher on Windows.
        words: &["-2*", "-3*", "-V:*"],
        ..NONE
    },
    Rules {
        names: &["perl"],
        flags: "acnpstTuUwWX",
        values: "I",
        attached: "iMmF",
        numbers: "l0",
        code: "eE",
        ..NONE
    },
    Rules {
        names: &["ruby"],
        flags: "adlnpsUw",
        values: "ICEr",
        attached: "iF",
        numbers: "W0",
        code: "e",
        words: &["-W:*", "--disable-*", "--enable-*", "--yjit", "--jit"],
        ..NONE
    },
    Rules {
        names: &["node"],
        words: &[
            "--no-*",
            "--enable-source-maps",
            "--trace-warnings",
            "--trace-deprecation",
            "--trace-uncaught",
            "--throw-deprecation",
        ],
        word_values: &["-r", "--require", "--import", "-C", "--conditions"],
        word_code: &["-e", "-p", "-pe", "--eval", "--print"],
        ..NONE
    },
    Rules {
        names: &["deno"],
        words: &[
            "run",
            "-A",
            "--allow-*",
            "--deny-*",
            "--no-*",
            "-q",
            "--quiet",
        ],
        word_values: &["-c", "--config", "--import-map", "--cert"],
        word_code: &["eval", "repl"],
        ..NONE
    },
    Rules {
        names: &["bun"],
        words: &["run", "--bun", "-b", "--silent", "--smol", "--no-*"],
        word_values: &["-r", "--preload"],
        word_code: &["-e", "--eval", "-p", "--print"],
        ..NONE
    },
    Rules {
        names: &["php"],
        flags: "CHenq",
        values: "cdz",
        code: "rBRE",
        script: &["-f", "--file"],
        // Standard input is the script after `--`.
        ends: &[],
        ..NONE
    },
    Rules {
        names: &["lua", "luajit"],
        flags: "iEW",
        values: "l",
        code: "e",
        ..NONE
    },
    Rules {
        names: &["tclsh"],
        ends: &[],
        ..NONE
    },
    Rules {
        names: &["java", "javaw"],
        words: &[
            "-X*",
            "-D*",
            "-ea*",
            "-da*",
            "-esa",
            "-dsa",
            "-server",
            "-client",
            "-javaagent:*",
            "-agentlib:*",
            "-agentpath:*",
            "--enable-preview",
        ],
        word_values: &[
            "-cp",
            "-classpath",
            "--class-path",
            "-p",
            "--module-path",
            "--add-modules",
            "--add-opens",
            "--add-exports",
            "--add-reads",
        ],
        word_code: &["-m", "--module"],
        script: &["-jar"],
        ends: &[],
        ..NONE
    },
    Rules {
        names: &["osascript"],
        flags: "i",
        values: "ls",
        code: "e",
        ..NONE
    },
    Rules {
        names: &["wscript", "cscript", "mshta"],
        words: &["//*"],
        ends: &[],
        ..NONE
    },
    Rules {
        names: &["pwsh"],
        ..POWERSHELL
    },
    Rules {
        names: &["powershell"],
        runs: Runs::Code,
        ..POWERSHELL
    },
    Rules {
        names: &["env", "genv"],
        runs: Runs::Command(0),
        flags: "iv0",
        values: "uCP",
        code: "S",
        words: &["-", "--ignore-environment", "--null", "--debug"],
        word_code: &["--split-string"],
        ..NONE
    },
    Rules {
        names: &["nohup", "gnohup"],
        runs: Runs::Command(0),
        ..NONE
    },
    Rules {
        names: &["nice", "gnice", "time", "gtime"],
        runs: Runs::Command(0),
        flags: "0123456789alpvq",
        values: "nfo",
        ..NONE
    },
    Rules {
        names: &["sudo"],
        runs: Runs::Command(0),
        flags: "AbEHkKnP",
        values: "CDghpRrtTuU",
        ..NONE
    },
    Rules {
        names: &["timeout", "gtimeout"],
        runs: Runs::Command(1),
        flags: "v",
        values: "ks",
        words: &["--foreground", "--preserve-status", "--verbose"],
        ..NONE
    },
    Rules {
        names: &["busybox", "toybox"],
        runs: Runs::BuiltIn,
        ends: &[],
        ..NONE
    },
];

const POWERSHELL: Rules = Rules {
    words: &[
        "-noprofile",
        "-nop",
        "-noninteractive",
        "-noni",
        "-nologo",
        "-nol",
        "-noexit",
        "-noe",
        "-sta",
        "-mta",
        "-login",
        "-l",
    ],
    word_values: &[
        "-executionpolicy",
        "-ex",
        "-ep",
        "-exec",
        "-workingdirectory",
        "-wd",
        "-windowstyle",
        "-w",
        "-configurationname",
        "-config",
        "-inputformat",
        "-if",
        "-outputformat",
        "-of",
        "-version",
        "-v",
    ],
    word_code: &[
        "-command",
        "-c",
        "-encodedcommand",
        "-e",
        "-ec",
        "-enc",
        "-commandwithargs",
        "-cwa",
    ],
    script: &["-file", "-f"],
    ends: &[],
    ..NONE
};

static ANYTHING: Rules = Rules {
    names: &["cmd", "wsl", "ssh", "xargs", "rundll", "regsvr", "msiexec"],
    runs: Runs::Anything,
    ..NONE
};

/// The names of the standard input that holds what ArcForge tells a program.
const STANDARD_INPUT: [&str; 3] = ["-", "/dev/stdin", "/dev/fd/0"];

/// Where the arguments lead.
enum Found {
    Script(usize),
    Code,
    StandardInput,
    Unknown(usize),
    /// A placeholder stands where the script, or something before it, is.
    Placeholder,
    Nothing,
}

enum Meaning {
    Alone,
    WithNext,
    Script,
    Code,
    StandardInput,
    Unknown,
}

/// The name by which an interpreter is known: `python3.12.exe` is `python`.
fn name_of(program: &Path) -> String {
    let stem = super::plan::lowercase(program.file_stem());
    stem.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-')
        .to_owned()
}

/// Refuse arguments that would make `program` run what a placeholder stands
/// for, or the text ArcForge writes to its standard input. `file` is the real
/// path of the regular file that an argument names.
pub(super) fn check(
    program: &Path,
    arguments: &[ProgramArgument],
    file: &dyn Fn(&Path) -> Option<PathBuf>,
) -> Result<(), String> {
    let name = name_of(program);
    check_as(&name, program, arguments, file)?;
    // `tool` can be a link to an interpreter. One to a program with many
    // commands built in is the command of its own name.
    let real = file(program).map(|real| name_of(&real));
    match real {
        Some(real) if real != name && !matches!(real.as_str(), "busybox" | "toybox") => {
            check_as(&real, program, arguments, file)
        }
        _ => Ok(()),
    }
}

fn check_as(
    name: &str,
    program: &Path,
    arguments: &[ProgramArgument],
    file: &dyn Fn(&Path) -> Option<PathBuf>,
) -> Result<(), String> {
    let Some(rules) = RULES
        .iter()
        .chain([&ANYTHING])
        .find(|rules| rules.names.contains(&name))
    else {
        return Ok(());
    };
    let program = shown(program);
    let placeholder = arguments.iter().find_map(|argument| match argument {
        ProgramArgument::Placeholder(placeholder) => Some(placeholder.text()),
        ProgramArgument::Text(_) => None,
    });
    let text = |at: usize| match &arguments[at] {
        ProgramArgument::Text(text) => text.as_str(),
        ProgramArgument::Placeholder(placeholder) => placeholder.text(),
    };
    let found = rules.find(arguments);
    match (&found, rules.runs) {
        (Found::StandardInput, _) | (Found::Nothing, Runs::Script | Runs::Code) => {
            return Err(format!(
                "“{program}” would run what it gets on its standard input, which is the description of the result. Give it a script of your own"
            ));
        }
        (Found::Script(at), Runs::Command(_) | Runs::BuiltIn) => {
            check(Path::new(text(*at)), &arguments[at + 1..], file)?;
        }
        _ => {}
    }
    let Some(placeholder) = placeholder else {
        return Ok(());
    };
    if rules.runs == Runs::Anything {
        return Err(format!(
            "“{program}” makes a command of its arguments, so it cannot be given {placeholder}. Run a script of your own instead"
        ));
    }
    match found {
        Found::Script(_) if rules.runs == Runs::BuiltIn => Ok(()),
        Found::Script(at) if file(Path::new(text(at))).is_some() => Ok(()),
        Found::Script(at) => Err(format!(
            "“{program}” would run “{}”, which is not a file. Put the full path of a script of your own before {placeholder}",
            crate::archive::escape_display(text(at))
        )),
        Found::Unknown(at) => Err(format!(
            "it is not known which argument “{program}” runs after “{}”. Put a script of your own before {placeholder}, without that option",
            crate::archive::escape_display(text(at))
        )),
        Found::Code => Err(format!(
            "“{program}” gets its program as text or as the name of a module, so it cannot be given {placeholder}. Put the program into a script of your own"
        )),
        Found::Placeholder | Found::StandardInput | Found::Nothing => Err(format!(
            "“{program}” would run {placeholder} as a command or a script. Put a script of your own before it"
        )),
    }
}

impl Rules {
    fn find(&self, arguments: &[ProgramArgument]) -> Found {
        let mut options = true;
        let mut others = match self.runs {
            Runs::Command(others) => others,
            _ => 0,
        };
        let mut at = 0;
        while let Some(argument) = arguments.get(at) {
            let ProgramArgument::Text(text) = argument else {
                return Found::Placeholder;
            };
            let next = arguments.get(at + 1);
            let meaning = if options && self.ends.contains(&text.as_str()) {
                options = false;
                Meaning::Alone
            } else if options && let Some(meaning) = self.option(text) {
                meaning
            } else if STANDARD_INPUT.contains(&text.as_str()) {
                Meaning::StandardInput
            } else if matches!(self.runs, Runs::Command(_)) && text.contains('=') {
                // `env NAME=VALUE program`
                Meaning::Alone
            } else if others > 0 {
                others -= 1;
                Meaning::Alone
            } else if self.runs == Runs::Code {
                Meaning::Code
            } else {
                return Found::Script(at);
            };
            let from_input = |next: Option<&ProgramArgument>| matches!(next, Some(ProgramArgument::Text(text)) if STANDARD_INPUT.contains(&text.as_str()));
            match meaning {
                Meaning::Alone => at += 1,
                Meaning::WithNext if matches!(next, Some(ProgramArgument::Placeholder(_))) => {
                    return Found::Placeholder;
                }
                Meaning::WithNext => at += 2,
                Meaning::Script | Meaning::Code if from_input(next) => {
                    return Found::StandardInput;
                }
                Meaning::Script => {
                    return match next {
                        Some(ProgramArgument::Text(_)) => Found::Script(at + 1),
                        Some(ProgramArgument::Placeholder(_)) => Found::Placeholder,
                        None => Found::Unknown(at),
                    };
                }
                Meaning::Code => return Found::Code,
                Meaning::StandardInput => return Found::StandardInput,
                Meaning::Unknown => return Found::Unknown(at),
            }
        }
        Found::Nothing
    }

    /// What the option `text` means, or `None` when it is no option.
    fn option(&self, text: &str) -> Option<Meaning> {
        // PowerShell takes `/` and any case, and a path starts with `/` too.
        let folded = (self.script == POWERSHELL.script).then(|| {
            let name = text.trim_start_matches(['-', '/']);
            let option = text.starts_with('-') || (text.starts_with('/') && !name.contains('/'));
            if option {
                format!("-{}", name.to_ascii_lowercase())
            } else {
                text.to_owned()
            }
        });
        let text = folded.as_deref().unwrap_or(text);
        let is_in = |words: &[&str], text: &str| {
            words.iter().any(|word| match word.strip_suffix('*') {
                Some(start) => text.starts_with(start),
                None => *word == text,
            })
        };
        let (name, value) = match text.split_once('=') {
            Some((name, _)) if text.starts_with("--") => (name, true),
            _ => (text, false),
        };
        if is_in(self.word_code, name) {
            return Some(Meaning::Code);
        }
        if value || is_in(self.words, text) {
            return Some(Meaning::Alone);
        }
        if is_in(self.word_values, text) {
            return Some(Meaning::WithNext);
        }
        if is_in(self.script, text) {
            return Some(Meaning::Script);
        }
        if text.starts_with("--") {
            return Some(Meaning::Unknown);
        }
        let shell = !self.next.is_empty();
        let letters = text
            .strip_prefix('-')
            .or_else(|| text.strip_prefix('+').filter(|_| shell))
            .filter(|letters| !letters.is_empty())?;
        Some(self.letters(letters))
    }

    fn letters(&self, letters: &str) -> Meaning {
        let mut after = 0;
        let mut rest = letters.chars();
        while let Some(letter) = rest.next() {
            if self.flags.contains(letter) {
            } else if self.next.contains(letter) {
                after += 1;
            } else if self.code.contains(letter) {
                return Meaning::Code;
            } else if self.stdin.contains(letter) {
                return Meaning::StandardInput;
            } else if self.numbers.contains(letter) {
                rest = rest
                    .as_str()
                    .trim_start_matches(|c: char| c.is_ascii_digit())
                    .chars();
            } else if self.attached.contains(letter) {
                return Meaning::Alone;
            } else if self.values.contains(letter) {
                return if rest.as_str().is_empty() {
                    Meaning::WithNext
                } else {
                    Meaning::Alone
                };
            } else {
                return Meaning::Unknown;
            }
        }
        match after {
            0 => Meaning::Alone,
            1 => Meaning::WithNext,
            _ => Meaning::Unknown,
        }
    }
}
