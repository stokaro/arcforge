//! A rule set checked and ready to run.

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use super::super::clock::local_zone;
use super::pattern::{Expression, Glob, Matcher, Patterns, SetError, glob_regex, literal_regex};
use super::rules::{
    DateRule, DateTest, FILTER_VERSION, FilterError, FilterKind, FilterRule, FilterRules,
    MAX_FILTER_DEPTH, MAX_FILTER_RULES, MAX_PATTERN_BYTES, SizeRule, SizeTest, TextRule, TextTest,
};

/// The clock a filter reads dates with. One run uses one moment, so every
/// entry is compared with the same "now".
#[derive(Clone, Debug)]
pub struct FilterClock {
    now: Timestamp,
    zone: TimeZone,
}

impl FilterClock {
    /// This moment, on this computer's clock.
    pub fn system() -> Self {
        Self::new(Timestamp::now(), local_zone())
    }

    pub fn new(now: Timestamp, zone: TimeZone) -> Self {
        Self { now, zone }
    }

    /// `time` in seconds since the Unix epoch. MS-DOS fields are read on
    /// this clock, as the list shows them.
    pub(super) fn seconds(&self, time: super::super::ModifiedTime) -> Option<i64> {
        super::super::inputs::archive_seconds(time, &self.zone)
    }
}

/// Which of an entry's texts a rule looks at, as a bit of [`Facts::own`].
type Bit = u128;

#[derive(Debug)]
enum Test {
    Everything,
    Text(Bit),
    Kind(FilterKind),
    Size(SizeTest, u64),
    Modified { before: bool, moment: Moment },
    All(Vec<Test>),
    Any(Vec<Test>),
    None(Vec<Test>),
}

#[derive(Clone, Debug)]
enum Moment {
    Instant(i64),
    Clock(DateTime),
    /// Seconds before now.
    Ago(i64),
}

/// Compiled rules. They can run over any document.
#[derive(Debug)]
pub struct FilterProgram {
    include: Test,
    exclude: Option<Test>,
    names: Patterns,
    /// The bit of each name pattern, by its position in `names`.
    name_bits: Vec<PatternBit>,
    paths: Patterns,
    path_bits: Vec<PatternBit>,
    /// Whether a rule looks at what kind of entry it has.
    uses_kind: bool,
    pub(super) uses_dates: bool,
}

#[derive(Clone, Copy, Debug)]
struct PatternBit {
    bit: Bit,
    folders_only: bool,
}

#[derive(Default)]
struct Compiler {
    rules: usize,
    texts: u32,
    names: Vec<(Expression, PatternBit, Place)>,
    paths: Vec<(Expression, PatternBit, Place)>,
    uses_kind: bool,
    uses_dates: bool,
}

/// Where a pattern came from, for an error found after all were read.
struct Place {
    rule: String,
    text: String,
}

impl FilterProgram {
    pub fn compile(rules: &FilterRules) -> Result<Self, FilterError> {
        if rules.version != FILTER_VERSION {
            return Err(FilterError::NewerVersion {
                version: rules.version.into(),
            });
        }
        let mut compiler = Compiler::default();
        let include = compiler.rule(&rules.include, "include", 0)?;
        let exclude = rules
            .exclude
            .as_ref()
            .map(|rule| compiler.rule(rule, "exclude", 0))
            .transpose()?;
        let (names, name_bits) = compiled(compiler.names)?;
        let (paths, path_bits) = compiled(compiler.paths)?;
        Ok(Self {
            include,
            exclude,
            names,
            name_bits,
            paths,
            path_bits,
            uses_kind: compiler.uses_kind,
            uses_dates: compiler.uses_dates,
        })
    }

    /// Whether the rules leave something out that they include.
    pub(super) fn excludes(&self) -> bool {
        self.exclude.is_some()
    }

    /// The rules ready for one run at `clock`.
    pub(super) fn run<'a>(&'a self, clock: &'a FilterClock) -> Run<'a> {
        Run {
            program: self,
            clock,
            names: self.names.matcher(),
            paths: self.paths.matcher(),
        }
    }
}

fn compiled(
    patterns: Vec<(Expression, PatternBit, Place)>,
) -> Result<(Patterns, Vec<PatternBit>), FilterError> {
    let mut expressions = Vec::with_capacity(patterns.len());
    let mut bits = Vec::with_capacity(patterns.len());
    let mut places = Vec::with_capacity(patterns.len());
    for (expression, bit, place) in patterns {
        expressions.push(expression);
        bits.push(bit);
        places.push(place);
    }
    match Patterns::compile(&expressions) {
        Ok(patterns) => Ok((patterns, bits)),
        Err(SetError::Pattern(index, reason)) => {
            let Place { rule, text } = places.swap_remove(index);
            Err(FilterError::Rule { rule, text, reason })
        }
        Err(SetError::TooLarge) => Err(FilterError::TooLarge {
            reason: "its patterns together need too much memory; use fewer or simpler ones".into(),
        }),
    }
}

impl Compiler {
    fn rule(&mut self, rule: &FilterRule, place: &str, depth: usize) -> Result<Test, FilterError> {
        self.rules += 1;
        if self.rules > MAX_FILTER_RULES {
            return Err(FilterError::TooLarge {
                reason: format!("it has more than {MAX_FILTER_RULES} rules"),
            });
        }
        if let Some((name, rules)) = rule.group() {
            if depth == MAX_FILTER_DEPTH {
                return Err(FilterError::TooLarge {
                    reason: format!("its groups are more than {MAX_FILTER_DEPTH} deep"),
                });
            }
            let place = format!("{place}.{name}");
            // An empty `all` or `none` would be true of every entry.
            if rules.is_empty() {
                return Err(FilterError::Rule {
                    rule: place,
                    text: name.into(),
                    reason: "a group needs at least one rule".into(),
                });
            }
            let tests = rules
                .iter()
                .enumerate()
                .map(|(index, rule)| self.rule(rule, &format!("{place}[{}]", index + 1), depth + 1))
                .collect::<Result<_, _>>()?;
            return Ok(match rule {
                FilterRule::All(_) => Test::All(tests),
                FilterRule::Any(_) => Test::Any(tests),
                _ => Test::None(tests),
            });
        }
        Ok(match rule {
            FilterRule::Name(text) => self.text(text, false, format!("{place}.name"))?,
            FilterRule::Path(text) => self.text(text, true, format!("{place}.path"))?,
            FilterRule::Kind(kind) => {
                self.uses_kind = true;
                Test::Kind(*kind)
            }
            FilterRule::Size(SizeRule { test, value }) => Test::Size(*test, *value),
            FilterRule::Modified(date) => {
                self.uses_dates = true;
                modified(date).map_err(|reason| FilterError::Rule {
                    rule: format!("{place}.modified"),
                    text: date.value.clone(),
                    reason,
                })?
            }
            _ => Test::Everything,
        })
    }

    fn text(&mut self, rule: &TextRule, path: bool, place: String) -> Result<Test, FilterError> {
        use unicode_normalization::UnicodeNormalization as _;

        let fail = |reason: String| FilterError::Rule {
            rule: place.clone(),
            text: rule.value.chars().take(200).collect(),
            reason,
        };
        if rule.value.is_empty() {
            return Err(fail("enter the text to look for".into()));
        }
        if rule.value.len() > MAX_PATTERN_BYTES {
            return Err(fail(format!("it is longer than {MAX_PATTERN_BYTES} bytes")));
        }
        // Names are compared composed, whatever form the archive and the
        // rule are written in.
        let value: String = rule.value.nfc().collect();
        let mut folders_only = false;
        let regex = match rule.test {
            TextTest::Is if !path && value.contains('/') => {
                return Err(fail("a name has no /; use a rule for the path".into()));
            }
            TextTest::Is => format!(r"\A{}\z", literal_regex(&value)),
            TextTest::Contains => literal_regex(&value),
            TextTest::StartsWith => format!(r"\A{}", literal_regex(&value)),
            TextTest::EndsWith => format!(r"{}\z", literal_regex(&value)),
            TextTest::Glob => {
                // A path starts at the root with or without a slash.
                let glob = value
                    .strip_prefix('/')
                    .filter(|_| path)
                    .unwrap_or(value.as_str());
                let glob = match glob.strip_suffix('/') {
                    Some(folder) if !folder.ends_with('\\') => {
                        folders_only = true;
                        folder
                    }
                    _ => glob,
                };
                if glob.is_empty() {
                    return Err(fail("enter the text to look for".into()));
                }
                glob_regex(glob, if path { Glob::Path } else { Glob::Name }).map_err(&fail)?
            }
            TextTest::Regex => value,
        };
        let bit = PatternBit {
            // Fewer rules than bits: see `MAX_FILTER_RULES`.
            bit: 1 << self.texts,
            folders_only,
        };
        self.texts += 1;
        let expression = Expression {
            regex,
            match_case: rule.match_case,
        };
        let place = Place {
            rule: place,
            text: rule.value.clone(),
        };
        if path {
            &mut self.paths
        } else {
            &mut self.names
        }
        .push((expression, bit, place));
        Ok(Test::Text(bit.bit))
    }
}

fn modified(rule: &DateRule) -> Result<Test, String> {
    let (before, moment) = match rule.test {
        DateTest::Before => (true, moment(&rule.value)?),
        DateTest::Since => (false, moment(&rule.value)?),
        DateTest::OlderThan => (true, Moment::Ago(age(&rule.value)?)),
        DateTest::NewerThan => (false, Moment::Ago(age(&rule.value)?)),
    };
    Ok(Test::Modified { before, moment })
}

/// The years of a date rule. Every one of them is a moment in every zone.
const YEARS: std::ops::RangeInclusive<i16> = 1..=9998;

fn moment(text: &str) -> Result<Moment, String> {
    let text = text.trim();
    // The clock parser would drop the zone, and the rule another moment.
    if text.contains('[') {
        return Err(
            "a time zone is written as an offset, such as 2026-01-31T18:00-05:00, not as a name in brackets"
                .into(),
        );
    }
    // With an offset first: the clock parser would drop the offset.
    if let Ok(instant) = text.parse::<Timestamp>() {
        return Ok(Moment::Instant(instant.as_second()));
    }
    let time = text.parse::<DateTime>().map_err(|_| {
        "enter a date such as 2026-01-31, or a date and time such as 2026-01-31 18:00".to_owned()
    })?;
    if !YEARS.contains(&time.year()) {
        return Err(format!(
            "enter a date in the years {} to {}, such as 2026-01-31",
            YEARS.start(),
            YEARS.end()
        ));
    }
    Ok(Moment::Clock(time))
}

/// An age such as `30d`, in seconds.
fn age(text: &str) -> Result<i64, String> {
    let wrong = || "enter an age in hours, days or weeks, such as 12h, 30d or 2w".to_owned();
    let text = text.trim();
    let unit = text.chars().last().ok_or_else(wrong)?;
    let seconds: u32 = match unit {
        'h' => 60 * 60,
        'd' => 24 * 60 * 60,
        'w' => 7 * 24 * 60 * 60,
        _ => return Err(wrong()),
    };
    let count = text[..text.len() - unit.len_utf8()].trim_end();
    if count.is_empty() || !count.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(wrong());
    }
    // Ten thousand years are before every archive.
    let count: u32 = count
        .parse()
        .ok()
        .filter(|&count| count <= 100_000_000)
        .ok_or_else(|| "this age is too large".to_owned())?;
    Ok(i64::from(count) * i64::from(seconds))
}

/// What is missing for an answer, as bits.
pub(super) const NO_NAME: u8 = 1;
pub(super) const NO_SIZE: u8 = 2;
pub(super) const NO_DATE: u8 = 4;
/// The rule is about files, and the entry is a folder.
pub(super) const NOT_FOR_FOLDERS: u8 = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Truth {
    No,
    Unknown(u8),
    Yes,
}

impl Truth {
    fn of(value: bool) -> Self {
        if value { Self::Yes } else { Self::No }
    }

    fn not(self) -> Self {
        match self {
            Self::No => Self::Yes,
            Self::Yes => Self::No,
            unknown => unknown,
        }
    }

    pub(super) fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Yes, _) | (_, Self::Yes) => Self::Yes,
            (Self::Unknown(a), Self::Unknown(b)) => Self::Unknown(a | b),
            (unknown @ Self::Unknown(_), _) | (_, unknown) => unknown,
        }
    }

    fn and(self, other: Self) -> Self {
        self.not().or(other.not()).not()
    }
}

/// What the rules look at in one entry.
#[derive(Clone, Copy, Debug)]
pub(super) struct Facts {
    pub kind: FilterKind,
    /// The bits of the name and path patterns that match the entry itself.
    /// `None` when the archive's name for it cannot be read for certain.
    pub own: Option<u128>,
    /// `own` with the bits of every folder above the entry.
    pub chain: u128,
    pub size: Option<u64>,
    pub modified: Option<i64>,
}

impl Facts {
    fn is(&self, kind: FilterKind) -> bool {
        self.kind == kind || kind == FilterKind::Folder && self.kind == FilterKind::EmptyFolder
    }

    pub(super) fn is_folder(&self) -> bool {
        self.is(FilterKind::Folder)
    }
}

/// The folder a rule is tried on for an entry inside it, or the entry
/// itself.
#[derive(Clone, Copy, Debug)]
pub(super) struct Holder {
    pub kind: FilterKind,
    pub own: u128,
}

pub(super) struct Run<'a> {
    program: &'a FilterProgram,
    clock: &'a FilterClock,
    names: Matcher,
    paths: Matcher,
}

impl Run<'_> {
    /// The bits of the patterns that match `name` and `path`.
    pub fn texts(&mut self, name: &str, path: &str, folder: bool) -> u128 {
        let bits = |patterns: &[PatternBit], found: &mut dyn Iterator<Item = usize>| {
            found
                .map(|index| patterns[index])
                .filter(|pattern| folder || !pattern.folders_only)
                .fold(0, |bits, pattern| bits | pattern.bit)
        };
        bits(&self.program.name_bits, &mut self.names.found(name))
            | bits(&self.program.path_bits, &mut self.paths.found(path))
    }

    pub fn include(&self, entry: &Facts, holder: Option<Holder>) -> Truth {
        self.test(&self.program.include, true, entry, holder)
    }

    pub fn exclude(&self, entry: &Facts, holder: Option<Holder>) -> Truth {
        match &self.program.exclude {
            Some(rule) => self.test(rule, true, entry, holder),
            None => Truth::No,
        }
    }

    /// Whether a rule tried on `holder`, a folder above `entry`, can be
    /// true where it is not true of `entry` itself.
    pub fn selects_contents(&self, own: u128) -> bool {
        self.program.uses_kind || own != 0
    }

    /// Whether `test` is true of `entry` through `holder`, or through the
    /// entry itself without one. `wanted` is false inside `none`: a name or
    /// path must then be absent from the entry and every folder above it,
    /// and the kind is also checked on the entry. Otherwise "not *.txt"
    /// would be true of a folder and take the text files in it.
    fn test(&self, test: &Test, wanted: bool, entry: &Facts, holder: Option<Holder>) -> Truth {
        let kind = |kind: FilterKind| match holder {
            Some(holder) => Facts {
                kind: holder.kind,
                ..*entry
            }
            .is(kind),
            None => entry.is(kind),
        };
        match test {
            Test::Everything => Truth::Yes,
            Test::Text(bit) => match (entry.own, holder) {
                (_, Some(holder)) if wanted => Truth::of(holder.own & bit != 0),
                (None, _) => Truth::Unknown(NO_NAME),
                (Some(_), _) if !wanted => Truth::of(entry.chain & bit != 0),
                (Some(own), _) => Truth::of(own & bit != 0),
            },
            Test::Kind(wanted_kind) if wanted => Truth::of(kind(*wanted_kind)),
            Test::Kind(other) => Truth::of(kind(*other) || entry.is(*other)),
            Test::Size(..) | Test::Modified { .. } if entry.is_folder() => {
                Truth::Unknown(NOT_FOR_FOLDERS)
            }
            Test::Size(test, bytes) => match entry.size {
                None => Truth::Unknown(NO_SIZE),
                Some(size) => Truth::of(match test {
                    SizeTest::LargerThan => size > *bytes,
                    SizeTest::SmallerThan => size < *bytes,
                    SizeTest::Is => size == *bytes,
                }),
            },
            Test::Modified { before, moment } => match (entry.modified, self.instant(moment)) {
                (Some(time), Some(moment)) => Truth::of((time < moment) == *before),
                _ => Truth::Unknown(NO_DATE),
            },
            Test::All(rules) => rules.iter().fold(Truth::Yes, |truth, rule| {
                truth.and(self.test(rule, wanted, entry, holder))
            }),
            Test::Any(rules) => rules.iter().fold(Truth::No, |truth, rule| {
                truth.or(self.test(rule, wanted, entry, holder))
            }),
            Test::None(rules) => rules
                .iter()
                .fold(Truth::No, |truth, rule| {
                    truth.or(self.test(rule, !wanted, entry, holder))
                })
                .not(),
        }
    }

    fn instant(&self, moment: &Moment) -> Option<i64> {
        match moment {
            Moment::Instant(seconds) => Some(*seconds),
            Moment::Clock(time) => self
                .clock
                .zone
                .to_ambiguous_timestamp(*time)
                .compatible()
                .ok()
                .map(Timestamp::as_second),
            Moment::Ago(seconds) => self.clock.now.as_second().checked_sub(*seconds),
        }
    }
}
