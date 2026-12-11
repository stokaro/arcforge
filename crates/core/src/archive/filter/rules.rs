//! The rules of a filter, as files and settings store them.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};

/// The version this ArcForge writes, and the newest it reads.
pub const FILTER_VERSION: u32 = 1;
/// Most rules of one filter, groups included.
pub const MAX_FILTER_RULES: usize = 128;
/// Most groups inside each other.
pub const MAX_FILTER_DEPTH: usize = 16;
/// Longest pattern of one rule, in bytes.
pub const MAX_PATTERN_BYTES: usize = 4096;
/// Longest filter file, in bytes.
pub const MAX_FILTER_BYTES: usize = 256 * 1024;

/// Which entries an operation takes: those `include` is true of, without
/// those `exclude` may be true of. See the module documentation for what a
/// rule is true of.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FilterRules {
    pub version: u32,
    pub include: FilterRule,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude: Option<FilterRule>,
}

/// One test, or a group of rules.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterRule {
    /// True of every entry. A filter that only excludes includes this.
    Everything,
    /// The last component of the path.
    Name(TextRule),
    /// The whole path from the archive's root, without a slash at either
    /// end.
    Path(TextRule),
    Kind(FilterKind),
    /// The uncompressed size. A folder has none.
    Size(SizeRule),
    /// The modification time. A folder's is not looked at: it says when the
    /// folder's list changed, not the files in it.
    Modified(DateRule),
    /// Every rule of the group is true.
    All(Vec<FilterRule>),
    /// At least one rule of the group is true.
    Any(Vec<FilterRule>),
    /// No rule of the group is true.
    None(Vec<FilterRule>),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextRule {
    pub test: TextTest,
    pub value: String,
    /// Capital and small letters are different. They are not by default.
    #[serde(default, skip_serializing_if = "is_false")]
    pub match_case: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextTest {
    /// The whole text.
    Is,
    Contains,
    StartsWith,
    EndsWith,
    /// `*`, `?`, `[a-z]`, `{jpg,png}`, and `**` between the slashes of a
    /// path. The whole text must match. A `/` at the end makes the pattern
    /// match folders only.
    Glob,
    /// Found anywhere in the text, unless `^` and `$` say otherwise.
    Regex,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    /// A regular file, also one stored as a hard link or a copy.
    File,
    Folder,
    /// A symbolic link or a junction.
    Link,
    /// A folder that holds only folders, or nothing.
    EmptyFolder,
    /// A device, a pipe or a socket.
    Special,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeRule {
    pub test: SizeTest,
    /// Bytes.
    pub value: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeTest {
    LargerThan,
    SmallerThan,
    Is,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DateRule {
    pub test: DateTest,
    /// A date for `before` and `since`: `2026-01-31`, `2026-01-31 18:00`, on
    /// this computer's clock, or `2026-01-31T18:00Z` with an offset. The name
    /// of a time zone in brackets is refused, and so is a year outside 1 to
    /// 9998. An age for `older_than` and `newer_than`: a number of hours, days
    /// or weeks, such as `12h`, `30d` or `2w`.
    pub value: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateTest {
    /// Earlier than this moment.
    Before,
    /// At this moment or later.
    Since,
    /// Earlier than this long before now.
    OlderThan,
    /// This long before now or later.
    NewerThan,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// Why a filter cannot be used. Nothing is selected by it then.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FilterError {
    /// Not a filter, or one with a word this version does not know.
    Invalid { reason: String },
    /// Written by a newer ArcForge, whose rules this one could misread.
    NewerVersion { version: u64 },
    /// One rule is wrong. `rule` says where it is, such as `include.any[2]`,
    /// and `text` is its pattern, date or name.
    Rule {
        rule: String,
        text: String,
        reason: String,
    },
    /// More rules or deeper groups than one filter may have.
    TooLarge { reason: String },
}

impl fmt::Display for FilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid { reason } => write!(f, "this is not a filter: {reason}"),
            Self::NewerVersion { version } => write!(
                f,
                "this filter has version {version}, from a newer ArcForge; this one reads version {FILTER_VERSION}"
            ),
            Self::Rule { rule, text, reason } => {
                let text = super::super::escape_display(text);
                write!(f, "the rule “{text}” ({rule}) is not valid: {reason}")
            }
            Self::TooLarge { reason } => write!(f, "this filter is too large: {reason}"),
        }
    }
}

impl std::error::Error for FilterError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    #[serde(rename = "version")]
    _version: u32,
    include: FilterRule,
    #[serde(default)]
    exclude: Option<FilterRule>,
}

#[derive(Deserialize)]
struct Versioned {
    version: u64,
}

impl FilterRules {
    pub fn new(include: FilterRule, exclude: Option<FilterRule>) -> Self {
        Self {
            version: FILTER_VERSION,
            include,
            exclude,
        }
    }

    /// Read a filter file. Every word of it must be known: a rule that was
    /// skipped would change what the filter selects.
    pub fn from_json(bytes: &[u8]) -> Result<Self, FilterError> {
        if bytes.len() > MAX_FILTER_BYTES {
            return Err(FilterError::TooLarge {
                reason: format!("a filter file has at most {} KiB", MAX_FILTER_BYTES / 1024),
            });
        }
        let invalid = |error: serde_json::Error| FilterError::Invalid {
            reason: error.to_string(),
        };
        // The version comes first: what a newer version adds must not be
        // reported as a mistake in the file.
        Self::check_version(
            serde_json::from_slice::<Versioned>(bytes)
                .map_err(invalid)?
                .version,
        )?;
        Self::check(serde_json::from_slice(bytes).map_err(invalid)?)
    }

    /// Read a filter that is part of another document, such as the settings.
    pub fn from_value(value: &serde_json::Value) -> Result<Self, FilterError> {
        let invalid = |error: serde_json::Error| FilterError::Invalid {
            reason: error.to_string(),
        };
        Self::check_version(Versioned::deserialize(value).map_err(invalid)?.version)?;
        Self::check(Body::deserialize(value).map_err(invalid)?)
    }

    fn check_version(version: u64) -> Result<(), FilterError> {
        match version {
            0 => Err(FilterError::Invalid {
                reason: "the version must be 1 or more".into(),
            }),
            version if version > u64::from(FILTER_VERSION) => {
                Err(FilterError::NewerVersion { version })
            }
            _ => Ok(()),
        }
    }

    fn check(body: Body) -> Result<Self, FilterError> {
        let rules = Self::new(body.include, body.exclude);
        // A file with a wrong pattern is refused when it is read, not when
        // the filter is first used.
        super::FilterProgram::compile(&rules)?;
        Ok(rules)
    }

    pub fn to_json(&self) -> String {
        let mut text =
            serde_json::to_string_pretty(self).expect("a filter has only strings and numbers");
        text.push('\n');
        text
    }
}

impl<'de> Deserialize<'de> for FilterRules {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Self::from_value(&value).map_err(serde::de::Error::custom)
    }
}

impl FilterRule {
    /// The rules of a group, with the group's name.
    pub(super) fn group(&self) -> Option<(&'static str, &[FilterRule])> {
        match self {
            Self::All(rules) => Some(("all", rules)),
            Self::Any(rules) => Some(("any", rules)),
            Self::None(rules) => Some(("none", rules)),
            _ => None,
        }
    }
}
