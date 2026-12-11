//! Filter patterns as one automaton.
//!
//! Every pattern of a rule set becomes a regular expression, and the
//! expressions of one kind of text are compiled together. A name is then
//! scanned once for all of them, in time linear in its length: the engine
//! has no backtracking, so no pattern can make it slow. The size of the
//! automaton and of its cache are bounded.

use regex_automata::meta::{self, Regex};
use regex_automata::util::syntax;
use regex_automata::{Input, MatchKind, PatternSet};

/// Most bytes of the automaton of one kind of text.
const MAX_PROGRAM_BYTES: usize = 2 * 1024 * 1024;
/// What one pattern may take of it. `\w{30}` fits; `\w{500}` does not.
const MAX_PATTERN_PROGRAM_BYTES: usize = 512 * 1024;
/// The states kept while matching. When they do not fit, they are built
/// again, which costs time and no memory.
const CACHE_BYTES: usize = 2 * 1024 * 1024;
/// Groups inside each other in one regular expression.
const MAX_NESTING: u32 = 64;

/// What `*`, `?` and the rest mean.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Glob {
    /// One component of a path.
    Name,
    /// A whole path.
    Path,
    /// A line of a `.gitignore` file: braces mean themselves, and `**` next
    /// to other characters is `*`.
    Ignore,
}

/// The regular expression that matches the same whole texts as `glob`.
pub(super) fn glob_regex(glob: &str, kind: Glob) -> Result<String, String> {
    let characters: Vec<char> = glob.chars().collect();
    let mut regex = String::from(r"\A(?:");
    let mut at = 0;
    // The `{` of a list that is still open.
    let mut list: Option<usize> = None;
    let mut commas = 0;
    while let Some(&character) = characters.get(at) {
        match character {
            '*' => {
                let start = at;
                while characters.get(at) == Some(&'*') {
                    at += 1;
                }
                if at - start == 1 || kind == Glob::Name {
                    regex.push_str("[^/]*");
                    continue;
                }
                let component = (start == 0 || characters[start - 1] == '/')
                    && characters.get(at).is_none_or(|&next| next == '/')
                    && list.is_none()
                    && (at - start == 2 || kind == Glob::Ignore);
                match (component, characters.get(at)) {
                    (true, Some(_)) => {
                        // `**/`: any folders, or none.
                        regex.push_str("(?:.*/)?");
                        at += 1;
                    }
                    // `/**` at the end: what the folder holds, not itself.
                    (true, None) => regex.push_str(if start == 0 { ".*" } else { ".+" }),
                    (false, _) if kind == Glob::Ignore => regex.push_str("[^/]*"),
                    (false, _) => {
                        return Err(
                            "** must stand alone between slashes, such as docs/**/*.txt".into()
                        );
                    }
                }
                continue;
            }
            '?' => regex.push_str("[^/]"),
            '[' => {
                at = class(&characters, at, &mut regex)?;
                continue;
            }
            '{' if kind != Glob::Ignore => {
                if list.is_some() {
                    return Err("a {list} cannot contain another one".into());
                }
                list = Some(at);
                commas = 0;
                regex.push_str("(?:");
            }
            ',' if list.is_some() => {
                commas += 1;
                regex.push('|');
            }
            '}' if kind != Glob::Ignore => {
                if list.take().is_none() {
                    return Err(format!(
                        "}} at character {} has no {{ before it; write \\}} for the character",
                        at + 1
                    ));
                }
                if commas == 0 {
                    return Err(
                        "a {list} needs a comma, as in {jpg,png}; write \\{ for the character"
                            .into(),
                    );
                }
                regex.push(')');
            }
            '\\' => {
                at += 1;
                let Some(&escaped) = characters.get(at) else {
                    return Err("the \\ at the end has no character after it".into());
                };
                push_literal(&mut regex, escaped);
            }
            '/' if kind == Glob::Name => {
                return Err("a name has no /; use a rule for the path".into());
            }
            literal => push_literal(&mut regex, literal),
        }
        at += 1;
    }
    if let Some(open) = list {
        return Err(format!("the {{ at character {} is not closed", open + 1));
    }
    regex.push_str(r")\z");
    Ok(regex)
}

/// Translate the `[...]` at `open` and return the position after it.
fn class(characters: &[char], open: usize, regex: &mut String) -> Result<usize, String> {
    let unclosed = || format!("the [ at character {} is not closed", open + 1);
    let mut at = open + 1;
    let mut set = String::new();
    let negated = matches!(characters.get(at), Some('!' | '^'));
    at += usize::from(negated);
    let first = at;
    loop {
        let &character = characters.get(at).ok_or_else(unclosed)?;
        if character == ']' && at > first {
            break;
        }
        if character == '['
            && characters.get(at + 1) == Some(&':')
            && let Some(length) = characters[at + 2..]
                .windows(2)
                .position(|pair| pair == [':', ']'])
        {
            let name: String = characters[at + 2..at + 2 + length].iter().collect();
            if !matches!(
                name.as_str(),
                "alnum"
                    | "alpha"
                    | "blank"
                    | "cntrl"
                    | "digit"
                    | "graph"
                    | "lower"
                    | "print"
                    | "punct"
                    | "space"
                    | "upper"
                    | "xdigit"
            ) {
                return Err(format!("[:{name}:] is not a class of characters"));
            }
            set.push_str("[:");
            set.push_str(&name);
            set.push_str(":]");
            at += length + 4;
            continue;
        }
        let (low, next) = class_member(characters, at).ok_or_else(unclosed)?;
        at = next;
        let range = characters.get(at) == Some(&'-')
            && characters.get(at + 1).is_some_and(|&next| next != ']');
        if range {
            let (high, next) = class_member(characters, at + 1).ok_or_else(unclosed)?;
            if high < low {
                return Err(format!("the range {low}-{high} is backward"));
            }
            at = next;
            push_literal(&mut set, low);
            set.push('-');
            push_literal(&mut set, high);
        } else {
            push_literal(&mut set, low);
        }
    }
    // A class never matches the separator, also not through a range.
    regex.push_str(if negated { "[[^" } else { "[[" });
    regex.push_str(&set);
    regex.push_str("]&&[^/]]");
    Ok(at + 1)
}

fn class_member(characters: &[char], at: usize) -> Option<(char, usize)> {
    match *characters.get(at)? {
        '\\' => Some((*characters.get(at + 1)?, at + 2)),
        character => Some((character, at + 1)),
    }
}

/// `text` as a regular expression that matches exactly it.
pub(super) fn literal_regex(text: &str) -> String {
    let mut regex = String::with_capacity(text.len());
    text.chars()
        .for_each(|character| push_literal(&mut regex, character));
    regex
}

fn push_literal(regex: &mut String, character: char) {
    use std::fmt::Write as _;
    if character.is_ascii_alphanumeric() || !character.is_ascii() {
        regex.push(character);
    } else {
        let _ = write!(regex, "\\x{{{:X}}}", u32::from(character));
    }
}

/// An expression and whether it tells capital from small letters.
pub(super) struct Expression {
    pub regex: String,
    pub match_case: bool,
}

/// Why a set was not compiled: one of its patterns, or all together.
pub(super) enum SetError {
    Pattern(usize, String),
    TooLarge,
}

/// Every pattern for one kind of text.
#[derive(Debug)]
pub(super) struct Patterns {
    regex: Option<Regex>,
}

/// The reusable memory of a search.
pub(super) struct Matcher {
    regex: Option<(Regex, meta::Cache, PatternSet)>,
}

impl Patterns {
    pub fn compile(expressions: &[Expression]) -> Result<Self, SetError> {
        if expressions.is_empty() {
            return Ok(Self { regex: None });
        }
        let mut parsed = Vec::with_capacity(expressions.len());
        for (index, expression) in expressions.iter().enumerate() {
            // `.` and the sets match a newline too: a name may have one.
            let config = syntax::Config::new()
                .case_insensitive(!expression.match_case)
                .dot_matches_new_line(true)
                .nest_limit(MAX_NESTING);
            let tree = syntax::parse_with(&expression.regex, &config)
                .map_err(|error| SetError::Pattern(index, syntax_reason(&error.to_string())))?;
            Regex::builder()
                .configure(config_for(MAX_PATTERN_PROGRAM_BYTES))
                .build_from_hir(&tree)
                .map_err(|error| SetError::Pattern(index, build_reason(&error)))?;
            parsed.push(tree);
        }
        let regex = Regex::builder()
            .configure(config_for(MAX_PROGRAM_BYTES))
            .build_many_from_hir(&parsed)
            .map_err(|_| SetError::TooLarge)?;
        Ok(Self { regex: Some(regex) })
    }

    pub fn matcher(&self) -> Matcher {
        Matcher {
            regex: self.regex.as_ref().map(|regex| {
                (
                    // The automaton itself is shared.
                    regex.clone(),
                    regex.create_cache(),
                    PatternSet::new(regex.pattern_len()),
                )
            }),
        }
    }
}

impl Matcher {
    /// The positions of the patterns found in `text`, in ascending order.
    pub fn found(&mut self, text: &str) -> impl DoubleEndedIterator<Item = usize> {
        let found = self.regex.as_mut().map(|(regex, cache, found)| {
            found.clear();
            regex.which_overlapping_matches_with(cache, &Input::new(text), found);
            &*found
        });
        found
            .into_iter()
            .flat_map(|found| found.iter().map(|pattern| pattern.as_usize()))
    }
}

fn config_for(program: usize) -> meta::Config {
    meta::Config::new()
        .match_kind(MatchKind::All)
        .nfa_size_limit(Some(program))
        .hybrid_cache_capacity(CACHE_BYTES)
        .onepass(false)
        .dfa(false)
        .backtrack(false)
}

/// The last line of the parser's message: the lines before it draw the
/// pattern with a mark under it, which the caller shows itself.
fn syntax_reason(message: &str) -> String {
    let reason = message.lines().last().unwrap_or_default().trim();
    reason.strip_prefix("error: ").unwrap_or(reason).to_owned()
}

fn build_reason(error: &meta::BuildError) -> String {
    match error.size_limit() {
        Some(_) => format!(
            "it needs more than {} KiB of memory; use a smaller count or a simpler pattern",
            MAX_PATTERN_PROGRAM_BYTES / 1024
        ),
        None => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(glob: &str, kind: Glob, text: &str) -> bool {
        let regex = glob_regex(glob, kind).unwrap();
        let Ok(patterns) = Patterns::compile(&[Expression {
            regex,
            match_case: true,
        }]) else {
            panic!("{glob} does not compile");
        };
        patterns.matcher().found(text).next().is_some()
    }

    #[test]
    fn globs_match_whole_texts() {
        for (glob, kind, text, expected) in [
            ("*.txt", Glob::Name, "a.txt", true),
            ("*.txt", Glob::Name, "a.txt.bak", false),
            ("a?c", Glob::Name, "abc", true),
            ("a?c", Glob::Name, "ac", false),
            ("a?c", Glob::Name, "a\nc", true),
            ("*", Glob::Name, "line\nbreak", true),
            ("[a-c]x", Glob::Name, "bx", true),
            ("[!a-c]x", Glob::Name, "bx", false),
            ("[]x]", Glob::Name, "]", true),
            ("[a-]", Glob::Name, "-", true),
            (r"\*", Glob::Name, "*", true),
            (r"\*", Glob::Name, "a", false),
            ("*.{jpg,png}", Glob::Name, "a.png", true),
            ("*.{jpg,png}", Glob::Name, "a.gif", false),
            ("a.b", Glob::Name, "axb", false),
            ("[[:digit:]]", Glob::Name, "7", true),
            ("docs/*", Glob::Path, "docs/a", true),
            ("docs/*", Glob::Path, "docs/a/b", false),
            ("docs/**", Glob::Path, "docs/a/b", true),
            ("docs/**", Glob::Path, "docs", false),
            ("**/a", Glob::Path, "a", true),
            ("**/a", Glob::Path, "x/y/a", true),
            ("x/**/a", Glob::Path, "x/a", true),
            ("x/**/a", Glob::Path, "x/y/z/a", true),
            ("x/**/a", Glob::Path, "xa", false),
            ("**", Glob::Path, "x/y", true),
            ("x[.-0]y", Glob::Path, "x/y", false),
            ("x[!a]y", Glob::Path, "x/y", false),
            ("x?y", Glob::Path, "x/y", false),
            ("a**b", Glob::Ignore, "axxb", true),
            ("a**b", Glob::Ignore, "a/b", false),
            ("{a,b}", Glob::Ignore, "{a,b}", true),
            ("x/***", Glob::Ignore, "x/y/z", true),
        ] {
            assert_eq!(matches(glob, kind, text), expected, "{glob} on {text:?}");
        }
    }

    #[test]
    fn a_wrong_glob_says_what_is_wrong() {
        for (glob, kind, reason) in [
            ("a[b", Glob::Name, "the [ at character 2 is not closed"),
            ("[z-a]", Glob::Name, "the range z-a is backward"),
            ("{a,b", Glob::Name, "the { at character 1 is not closed"),
            ("a/b", Glob::Name, "a name has no /"),
            ("a**b", Glob::Path, "** must stand alone"),
            ("a/***", Glob::Path, "** must stand alone"),
            ("{{a,b}}", Glob::Name, "cannot contain another"),
            ("{a}", Glob::Name, "needs a comma"),
            ("a}", Glob::Name, "has no { before it"),
            ("a\\", Glob::Name, "has no character after it"),
            ("[[:word:]]", Glob::Name, "is not a class of characters"),
        ] {
            let error = glob_regex(glob, kind).unwrap_err();
            assert!(error.contains(reason), "{glob}: {error}");
        }
    }

    #[test]
    fn a_literal_matches_only_itself() {
        let text = "a.b*c[d](e)\n\u{e9}&&--~~#";
        let patterns = Patterns::compile(&[Expression {
            regex: format!("^{}$", literal_regex(text)),
            match_case: true,
        }]);
        let Ok(patterns) = patterns else {
            panic!("the literal does not compile");
        };
        assert!(patterns.matcher().found(text).next().is_some());
        assert!(patterns.matcher().found("aab").next().is_none());
    }
}
