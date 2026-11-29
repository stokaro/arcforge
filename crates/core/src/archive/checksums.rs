//! Checksum lists of entry contents (#45), in the format of GNU
//! `sha256sum`: one line per file, the SHA-256 of its uncompressed bytes in
//! lowercase hexadecimal, two spaces and its path in the archive. A path
//! with a backslash, a line feed or a carriage return is escaped as
//! `sha256sum` does: the line starts with a backslash and those characters
//! are written as `\\`, `\n` and `\r`. `sha256sum --check` can read the
//! list against an extracted copy, and ArcForge can check it against the
//! archive without extracting it.
//!
//! A digest says the bytes are the ones listed. It says nothing about who
//! made the archive.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Serialize;

use super::integrity::{EntryVerdict, IntegrityMode, TestOutcome, TestProgress, test_archive};
use super::{
    ArchiveError, ArchiveSnapshot, CancellationToken, EntryKind, StreamLimits, TestReport,
};

/// Most bytes and lines read from a checksum list.
pub const MAX_LIST_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_LIST_LINES: usize = 100_000;

/// One line of a checksum list.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ListedChecksum {
    pub path: String,
    pub sha256: String,
}

/// Why a checksum list cannot be used, with its 1-based line.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChecksumListError {
    pub line: usize,
    pub reason: String,
}

impl std::fmt::Display for ChecksumListError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 {
            write!(formatter, "{}", self.reason)
        } else {
            write!(formatter, "line {}: {}", self.line, self.reason)
        }
    }
}

/// The checksum list for the files a Sha256 test of `snapshot` read, in
/// directory order, and the paths left out, each with the reason: more than
/// one file of the archive has the path (whether or not the test read the
/// others), so a line could not say which it means, or the path is one that
/// `parse_checksum_list` refuses (absolute, with an empty, `.` or `..`
/// part, or with a NUL), so the list could not be checked. Files without a
/// digest (damaged, encrypted, not read) are left out too; the test report
/// names them.
pub fn checksum_list(
    snapshot: &ArchiveSnapshot,
    report: &TestReport,
) -> (String, Vec<(String, String)>) {
    let mut count: HashMap<&str, usize> = HashMap::new();
    for entry in &snapshot.entries {
        if entry.kind == EntryKind::File {
            *count.entry(entry.name.display.as_str()).or_default() += 1;
        }
    }
    let mut text = String::new();
    let mut left_out: Vec<(String, String)> = Vec::new();
    for entry in &report.entries {
        let reason = if count
            .get(entry.name.as_str())
            .is_some_and(|&files| files > 1)
        {
            Some("more than one file has this path".to_owned())
        } else {
            check_path(&entry.name).err()
        };
        if let Some(reason) = reason {
            if !left_out.iter().any(|(path, _)| *path == entry.name) {
                left_out.push((entry.name.clone(), reason));
            }
        } else if let Some(digest) = &entry.sha256 {
            text.push_str(&list_line(&entry.name, digest));
        }
    }
    (text, left_out)
}

/// One line, escaped as `sha256sum` escapes it.
pub fn list_line(path: &str, sha256: &str) -> String {
    if path.contains(['\\', '\n', '\r']) {
        let escaped = path
            .replace('\\', "\\\\")
            .replace('\n', "\\n")
            .replace('\r', "\\r");
        format!("\\{sha256}  {escaped}\n")
    } else {
        format!("{sha256}  {path}\n")
    }
}

/// Read a checksum list. Each path must be relative and plain: no empty,
/// `.` or `..` part, no leading slash or drive, no NUL, and no path listed
/// twice, so a line can only name one entry and never a place outside the
/// archive. Blank lines are skipped, and a trailing carriage return is
/// taken as a Windows line end: an escaped line writes a carriage return in
/// a path as `\r`. A leading `./`, as `find . -exec sha256sum` writes it,
/// is dropped: it names the same place. A list without a checksum line is
/// refused, as `sha256sum --check` refuses it, so an empty file never
/// passes.
pub fn parse_checksum_list(text: &str) -> Result<Vec<ListedChecksum>, ChecksumListError> {
    let whole = |reason: &str| ChecksumListError {
        line: 0,
        reason: reason.into(),
    };
    if text.len() > MAX_LIST_BYTES {
        return Err(whole("the list is larger than 64 MiB"));
    }
    let mut listed = Vec::new();
    let mut seen = HashSet::new();
    for (index, raw) in text.split('\n').enumerate() {
        let line = index + 1;
        let error = |reason: String| ChecksumListError { line, reason };
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let (escaped, body) = match raw.strip_prefix('\\') {
            Some(body) => (true, body),
            None => (false, raw),
        };
        if body.trim().is_empty() {
            continue;
        }
        if listed.len() == MAX_LIST_LINES {
            return Err(whole("the list has more than 100,000 lines"));
        }
        let (digest, rest) = body
            .split_at_checked(64)
            .ok_or_else(|| error("a line must start with a 64-digit SHA-256".into()))?;
        if !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(error("a line must start with a 64-digit SHA-256".into()));
        }
        let path = rest
            .strip_prefix("  ")
            .or_else(|| rest.strip_prefix(" *"))
            .ok_or_else(|| error("the digest must be followed by two spaces and a path".into()))?;
        let path = if escaped {
            unescape(path).map_err(error)?
        } else {
            path.to_owned()
        };
        let path = relative_to_here(&path).to_owned();
        check_path(&path).map_err(error)?;
        if !seen.insert(path.clone()) {
            return Err(error(format!("“{path}” is listed twice")));
        }
        listed.push(ListedChecksum {
            path,
            sha256: digest.to_ascii_lowercase(),
        });
    }
    if listed.is_empty() {
        return Err(whole("the list has no checksum lines"));
    }
    Ok(listed)
}

fn unescape(path: &str) -> Result<String, String> {
    let mut text = String::with_capacity(path.len());
    let mut characters = path.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            text.push(character);
            continue;
        }
        match characters.next() {
            Some('\\') => text.push('\\'),
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            _ => return Err("an escaped path may contain only \\\\, \\n and \\r".into()),
        }
    }
    Ok(text)
}

/// The path without the leading `./` parts that only say "from here".
/// `./` alone stays as it is, and is refused as a path with a `.` part.
fn relative_to_here(mut path: &str) -> &str {
    while let Some(rest) = path.strip_prefix("./") {
        if rest.is_empty() {
            break;
        }
        path = rest;
    }
    path
}

fn check_path(path: &str) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("“{}” {why}", path.escape_debug()));
    if path.contains('\0') {
        return refuse("contains a NUL character");
    }
    let drive = matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    if path.starts_with(['/', '\\']) || drive {
        return refuse("is not a relative path");
    }
    if path
        .split(['/', '\\'])
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return refuse("has an empty, . or .. part");
    }
    Ok(())
}

/// What checking one listed path found.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum ChecksumResult {
    Matches,
    Differs {
        actual_sha256: String,
    },
    /// No file of that path is in the archive.
    Missing,
    /// More than one file has that path, so the line names none.
    Ambiguous,
    /// The file is there but was not read to the end.
    NotRead {
        #[serde(flatten)]
        verdict: EntryVerdict,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct ChecksumCheck {
    pub path: String,
    pub expected_sha256: String,
    #[serde(flatten)]
    pub result: ChecksumResult,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChecksumReport {
    pub outcome: TestOutcome,
    /// The archive is a listing from Scan for Entries, so it is never
    /// verified, however its files match.
    pub recovered: bool,
    pub matches: usize,
    pub differs: usize,
    pub missing: usize,
    pub not_read: usize,
    /// Files in the archive the list does not mention.
    pub not_listed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    pub checks: Vec<ChecksumCheck>,
}

/// Check each listed path against the archive's file of that path, reading
/// only those files.
pub fn verify_checksums(
    snapshot: &ArchiveSnapshot,
    listed: &[ListedChecksum],
    limits: &StreamLimits,
    cancel: &CancellationToken,
    progress: &mut dyn FnMut(TestProgress),
) -> Result<ChecksumReport, ArchiveError> {
    let mut by_path: HashMap<&str, Vec<u64>> = HashMap::new();
    for entry in &snapshot.entries {
        if entry.kind == EntryKind::File {
            by_path
                .entry(entry.name.display.as_str())
                .or_default()
                .push(entry.id);
        }
    }
    let selected: BTreeSet<u64> = listed
        .iter()
        .filter_map(|line| match by_path.get(line.path.as_str()) {
            Some(ids) if ids.len() == 1 => Some(ids[0]),
            _ => None,
        })
        .collect();
    let report = if selected.is_empty() {
        // Nothing listed is in the archive: nothing is read, but the
        // archive must still be one that can be hashed.
        snapshot.require(super::ArchiveCapability::Hash)?;
        None
    } else {
        Some(test_archive(
            snapshot,
            &selected,
            IntegrityMode::Sha256,
            limits,
            cancel,
            progress,
        )?)
    };
    let tested: HashMap<u64, &super::TestedEntry> = report
        .iter()
        .flat_map(|report| report.entries.iter())
        .map(|entry| (entry.entry_id, entry))
        .collect();
    let checks: Vec<ChecksumCheck> = listed
        .iter()
        .map(|line| {
            let result = match by_path.get(line.path.as_str()).map(Vec::as_slice) {
                None | Some([]) => ChecksumResult::Missing,
                Some([id]) => match tested.get(id) {
                    Some(entry) => match &entry.sha256 {
                        Some(actual) if *actual == line.sha256 => ChecksumResult::Matches,
                        Some(actual) => ChecksumResult::Differs {
                            actual_sha256: actual.clone(),
                        },
                        None => ChecksumResult::NotRead {
                            verdict: entry.verdict.clone(),
                        },
                    },
                    None => ChecksumResult::NotRead {
                        verdict: EntryVerdict::NotTested,
                    },
                },
                Some(_) => ChecksumResult::Ambiguous,
            };
            ChecksumCheck {
                path: line.path.clone(),
                expected_sha256: line.sha256.clone(),
                result,
            }
        })
        .collect();
    let count = |test: fn(&ChecksumResult) -> bool| {
        checks.iter().filter(|check| test(&check.result)).count()
    };
    let matches = count(|result| *result == ChecksumResult::Matches);
    let differs = count(|result| matches!(result, ChecksumResult::Differs { .. }));
    let missing =
        count(|result| matches!(result, ChecksumResult::Missing | ChecksumResult::Ambiguous));
    let damaged =
        count(|result| matches!(result, ChecksumResult::NotRead { verdict } if verdict.damaged()));
    let not_read = checks.len() - matches - differs - missing;
    let listed_paths: HashSet<&str> = listed.iter().map(|line| line.path.as_str()).collect();
    let not_listed = by_path
        .iter()
        .filter(|(path, _)| !listed_paths.contains(*path))
        .map(|(_, ids)| ids.len())
        .sum();
    let stopped = report.as_ref().and_then(|report| report.stopped.clone());
    let recovered = snapshot.capabilities().format.id == super::recovery::RECOVERED_FORMAT;
    let outcome = if differs > 0 || damaged > 0 {
        TestOutcome::Damaged
    } else if stopped.is_some() {
        TestOutcome::Incomplete
    } else if missing > 0 || not_read > 0 || recovered {
        // As in a test, no directory confirms a recovered listing.
        TestOutcome::Unverified
    } else {
        TestOutcome::Verified
    };
    Ok(ChecksumReport {
        outcome,
        recovered,
        matches,
        differs,
        missing,
        not_read,
        not_listed,
        stopped,
        checks,
    })
}
