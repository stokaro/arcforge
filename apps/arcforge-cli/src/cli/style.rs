//! How the program shows text: color, the width of a line, and what
//! `--quiet`, `--verbose` and `--no-progress` change.

use std::cell::Cell;
use std::io::{self, IsTerminal as _};

use super::args::{Color, Global};

/// The narrowest and widest page that help is wrapped to.
const WIDTHS: std::ops::RangeInclusive<usize> = 40..=120;

#[derive(Clone, Copy, Debug, Default)]
struct Manner {
    quiet: bool,
    verbose: bool,
    no_progress: bool,
    color: Color,
}

thread_local! {
    /// What the global options of the command on this thread say.
    static MANNER: Cell<Manner> = const {
        Cell::new(Manner {
            quiet: false,
            verbose: false,
            no_progress: false,
            color: Color::Auto,
        })
    };
}

pub(crate) fn set_color(color: Color) {
    MANNER.set(Manner {
        color,
        ..Manner::default()
    });
}

pub(crate) fn set(global: &Global) {
    MANNER.set(Manner {
        quiet: global.quiet,
        verbose: global.verbose,
        no_progress: global.no_progress,
        color: global.color.unwrap_or_default(),
    });
}

pub(crate) fn quiet() -> bool {
    MANNER.get().quiet
}

pub(crate) fn verbose() -> bool {
    MANNER.get().verbose
}

/// Whether a progress line is shown: on a terminal, unless an option says
/// not to.
pub(crate) fn shows_progress() -> bool {
    let manner = MANNER.get();
    !manner.quiet && !manner.no_progress && io::stderr().is_terminal()
}

/// Escape sequences for a stream, or none.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Palette(bool);

impl Palette {
    pub const PLAIN: Self = Self(false);
    #[cfg(test)]
    pub const COLOR: Self = Self(true);

    pub fn stdout() -> Self {
        Self::of(io::stdout().is_terminal())
    }

    pub fn stderr() -> Self {
        Self::of(io::stderr().is_terminal())
    }

    fn of(terminal: bool) -> Self {
        let wanted = match MANNER.get().color {
            Color::Always => true,
            Color::Never => false,
            Color::Auto => {
                terminal && !anstyle_query::no_color() && anstyle_query::term_supports_ansi_color()
            }
        };
        // An old Windows console shows the sequences as text unless it is
        // told to read them.
        if wanted && terminal && anstyle_query::windows::enable_ansi_colors() == Some(false) {
            return Self::PLAIN;
        }
        Self(wanted)
    }

    fn paint(self, code: &str, text: &str) -> String {
        if self.0 && !text.is_empty() {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    pub fn heading(self, text: &str) -> String {
        self.paint("1", text)
    }

    /// A command or an option, as it is typed.
    pub fn literal(self, text: &str) -> String {
        self.paint("36", text)
    }

    pub fn error(self, text: &str) -> String {
        self.paint("1;31", text)
    }

    /// A failure as the program writes it, with its `error:` in color.
    pub fn failure(self, text: &str) -> String {
        match text.strip_prefix("error:") {
            Some(rest) => format!("{}{rest}", self.error("error:")),
            None => text.to_owned(),
        }
    }
}

/// How many columns help has: the terminal's, or what `COLUMNS` says, or 80.
pub(crate) fn width() -> usize {
    let terminal = io::stdout()
        .is_terminal()
        .then(terminal_size::terminal_size)
        .flatten()
        .map(|(width, _)| usize::from(width.0));
    let columns = || std::env::var("COLUMNS").ok()?.parse().ok();
    terminal
        .or_else(columns)
        .filter(|width| *width > 0)
        .unwrap_or(80)
        .clamp(*WIDTHS.start(), *WIDTHS.end())
}

/// `text` in lines of at most `width` characters, broken at spaces. A word
/// that is longer has a line of its own. A command in quotes is kept whole
/// where it fits a line, so it can be copied.
pub(crate) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    let mut words = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let end = rest
            .strip_prefix("'afc ")
            .and_then(|command| command.find('\''))
            .map(|close| {
                // What follows the quote, such as a period, belongs to it.
                let close = close + "'afc ".len();
                close
                    + rest[close..]
                        .find(char::is_whitespace)
                        .unwrap_or(rest.len() - close)
            })
            .filter(|&end| rest[..end].chars().count() <= width)
            .or_else(|| rest.find(char::is_whitespace))
            .unwrap_or(rest.len());
        words.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    for word in words {
        let line = lines.last_mut().expect("there is always a line");
        let taken = line.chars().count();
        if taken == 0 {
            line.push_str(word);
        } else if taken + 1 + word.chars().count() <= width {
            line.push(' ');
            line.push_str(word);
        } else {
            lines.push(word.to_owned());
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_broken_at_spaces_and_a_long_word_keeps_its_line() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("a verylongword b", 6), ["a", "verylongword", "b"]);
        assert_eq!(wrap("", 10), [""]);
        assert_eq!(
            wrap("See 'afc help it'. Then go.", 14),
            ["See", "'afc help it'.", "Then go."]
        );
        assert_eq!(wrap("'afc help it' now", 8), ["'afc", "help it'", "now"]);
    }

    #[test]
    fn only_the_word_error_of_a_failure_has_color() {
        assert_eq!(
            Palette::COLOR.failure("error: gone.\n"),
            "\x1b[1;31merror:\x1b[0m gone.\n"
        );
        assert_eq!(Palette::PLAIN.failure("error: gone.\n"), "error: gone.\n");
        assert_eq!(
            Palette::COLOR.failure("a.txt: damaged\n"),
            "a.txt: damaged\n"
        );
    }
}
