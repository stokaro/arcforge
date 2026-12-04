//! `test` and `hash`: a verdict for every entry, sha256sum lists of entry
//! contents, and checking such a list against the archive (#45).
//!
//! The report goes to stdout whatever the outcome; the exit code says what
//! it found. Lines about files left out of a list go to stderr, so stdout
//! stays a list `sha256sum --check` can read.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::{self, Write};

use arcforge_core::archive::{
    ArchiveError, ArchiveSnapshot, CancellationToken, ChecksumResult, EntryId, EntryVerdict,
    IntegrityMode, ListedChecksum, TestOutcome, TestReport, checksum_list, escape_display,
    list_line, test_archive, test_limits, verify_checksums,
};

use crate::{Output, Remaining, archive_error};

/// The exit codes of an outcome other than success.
pub(crate) const DAMAGED: u8 = 10;
pub(crate) const UNVERIFIED: u8 = 11;
pub(crate) const INCOMPLETE: u8 = 12;

const SCAN_NOTE: &str = "These entries were found by Scan for Entries. Each was checked \
                         against its own header; no directory confirms the archive.";

fn exit_code(outcome: TestOutcome) -> u8 {
    match outcome {
        TestOutcome::Verified => 0,
        TestOutcome::Damaged => DAMAGED,
        TestOutcome::Unverified => UNVERIFIED,
        TestOutcome::Incomplete => INCOMPLETE,
    }
}

/// The limits of a test, held to what the script's read and time limits
/// left after the open.
fn limits(
    snapshot: &ArchiveSnapshot,
    remaining: Remaining,
) -> arcforge_core::archive::StreamLimits {
    // A file that cannot be measured fails when the test opens it.
    let length = std::fs::metadata(snapshot.path()).map_or(0, |metadata| metadata.len());
    remaining.bound(test_limits(length))
}

/// Write the report to stdout and return the exit code, with `notes` for
/// stderr.
fn emit(stdout: &mut dyn Write, report: &str, code: u8, notes: String) -> Output {
    match stdout.write_all(report.as_bytes()) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
        Err(error) => {
            return Output {
                code: 1,
                text: format!("arcforge-cli: output failed: {error}\n"),
            };
        }
    }
    if code == 0 {
        // main sends a successful Output to stdout; the report is there.
        debug_assert!(notes.is_empty());
        return Output {
            code,
            text: String::new(),
        };
    }
    Output { code, text: notes }
}

fn json_text(value: &serde_json::Value) -> String {
    match serde_json::to_string_pretty(value) {
        Ok(text) => format!("{text}\n"),
        // A Value of strings and numbers always serializes.
        Err(error) => format!("{{\"kind\":\"error\",\"data\":{{\"error\":\"{error}\"}}}}\n"),
    }
}

fn label(verdict: &EntryVerdict) -> &'static str {
    match verdict {
        EntryVerdict::Verified { .. } => "OK",
        EntryVerdict::Damaged { .. } => "Damaged",
        EntryVerdict::Encrypted => "Encrypted",
        EntryVerdict::WrongPassword { .. } => "Wrong password",
        EntryVerdict::Unsupported { .. } => "Unsupported",
        EntryVerdict::Skipped { .. } => "Skipped",
        EntryVerdict::Unreadable { .. } => "Unreadable",
        EntryVerdict::NotTested => "Not tested",
    }
}

/// One line per entry that did not pass.
fn problem_lines(report: &TestReport) -> String {
    let mut text = String::new();
    if let Some(damage) = &report.archive_damage {
        let _ = writeln!(text, "damaged\tarchive\t{}", escape_display(damage));
    }
    for entry in report.problems() {
        let reason = entry.verdict.reason().unwrap_or_default();
        let _ = writeln!(
            text,
            "{}\tentry {}\t{}: {}",
            label(&entry.verdict),
            entry.entry_id,
            escape_display(&entry.name),
            escape_display(&reason),
        );
    }
    text
}

/// The closing line: never "verified" unless every entry was.
pub(crate) fn summary(report: &TestReport) -> String {
    let total = report.entries.len();
    let scope = if report.whole_archive {
        "archive"
    } else {
        "selection"
    };
    match report.outcome {
        TestOutcome::Verified => format!(
            "Verified {scope} ({total} entries, {} bytes).",
            report.bytes_verified
        ),
        TestOutcome::Unverified if report.recovered && report.unverified == 0 => format!(
            "All {total} recovered entries match their headers ({} bytes). The archive is \
             not verified: its directory is missing.",
            report.bytes_verified
        ),
        TestOutcome::Damaged if report.damaged == 0 && report.archive_damage.is_some() => format!(
            "Damaged: {}. The {total} entries before the damage: {} verified, {} not checked.",
            report.archive_damage.as_deref().unwrap_or_default(),
            report.verified,
            report.unverified + report.not_tested
        ),
        TestOutcome::Damaged => format!(
            "Damaged: {} of {total} entries failed; {} verified, {} not checked.",
            report.damaged,
            report.verified,
            report.unverified + report.not_tested
        ),
        TestOutcome::Unverified => format!(
            "Not verified: {} of {total} entries could not be checked; {} verified.",
            report.unverified, report.verified
        ),
        TestOutcome::Incomplete => format!(
            "Incomplete: {}. {} of {total} entries verified, {} not tested.",
            report.stopped.as_deref().unwrap_or("a limit was reached"),
            report.verified,
            report.not_tested
        ),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the test and hash command, with what is left of its budget"
)]
pub(crate) fn report(
    snapshot: &ArchiveSnapshot,
    selected: &BTreeSet<EntryId>,
    mode: IntegrityMode,
    expected_sha256: Option<&str>,
    remaining: Remaining,
    cancel: &CancellationToken,
    json: bool,
    stdout: &mut dyn Write,
) -> Output {
    let report = match test_archive(
        snapshot,
        selected,
        mode,
        &limits(snapshot, remaining),
        cancel,
        &mut |_| {},
    ) {
        Ok(report) => report,
        Err(error) => return archive_error(error, json),
    };
    if let Some(expected) = expected_sha256
        && let Some(entry) = report.entries.first()
        && let Some(actual) = entry.sha256.as_deref()
        && actual != expected
    {
        return archive_error(
            ArchiveError::HashMismatch {
                entry_id: entry.entry_id,
                expected_sha256: expected.into(),
                actual_sha256: actual.into(),
            },
            json,
        );
    }
    let mut code = exit_code(report.outcome);
    let (mut list, mut left_out) = checksum_list(snapshot, &report);
    if expected_sha256.is_some() {
        // --expect asks about one entry's digest, not for a list to check
        // later: its line is printed whatever its path is.
        left_out.clear();
        list = report
            .entries
            .first()
            .and_then(|entry| Some(list_line(&entry.name, entry.sha256.as_deref()?)))
            .unwrap_or_default();
    }
    if mode == IntegrityMode::Sha256 && !left_out.is_empty() && code == 0 {
        code = UNVERIFIED;
    }
    if json {
        let mut data = serde_json::json!({
            "snapshot_id": snapshot.id,
            "metadata_revision": snapshot.metadata_revision,
            "report": report,
        });
        let kind = match mode {
            IntegrityMode::Test => "test",
            IntegrityMode::Sha256 => {
                data["algorithm"] = "sha256".into();
                data["byte_domain"] = "uncompressed_entry".into();
                if let Some(expected) = expected_sha256 {
                    // The digest's own comparison: a recovered listing can
                    // match and still exit with 11.
                    let actual = report
                        .entries
                        .first()
                        .and_then(|entry| entry.sha256.as_deref());
                    data["expected_sha256"] = expected.into();
                    data["matches_expected"] = (actual == Some(expected)).into();
                }
                if !left_out.is_empty() {
                    // Why the exit code is 11 although every entry read
                    // was verified: these have no line a list could carry.
                    data["left_out"] = left_out
                        .iter()
                        .map(|(path, reason)| serde_json::json!({"path": path, "reason": reason}))
                        .collect();
                }
                "hash"
            }
        };
        let text = json_text(&serde_json::json!({"kind": kind, "data": data}));
        return emit(stdout, &text, code, String::new());
    }
    match mode {
        IntegrityMode::Test => {
            let mut text = format!(
                "Snapshot: {}\nMetadata revision: {}\n",
                snapshot.id, snapshot.metadata_revision
            );
            text.push_str(&problem_lines(&report));
            text.push_str(&summary(&report));
            text.push('\n');
            if report.recovered {
                text.push_str(SCAN_NOTE);
                text.push('\n');
            }
            emit(stdout, &text, code, String::new())
        }
        IntegrityMode::Sha256 => {
            // A match is exit 0; stdout stays a list sha256sum can read.
            let mut notes = String::new();
            for entry in report.problems() {
                // A digest nothing in the archive confirms is listed, and
                // said to be unconfirmed.
                let place = if entry.sha256.is_some()
                    && !left_out.iter().any(|(path, _)| *path == entry.name)
                {
                    "unconfirmed"
                } else {
                    "not in the list"
                };
                let _ = writeln!(
                    notes,
                    "arcforge-cli: {place}: {} (entry {}): {}",
                    escape_display(&entry.name),
                    entry.entry_id,
                    escape_display(&entry.verdict.reason().unwrap_or_default()),
                );
            }
            for (path, reason) in &left_out {
                let _ = writeln!(
                    notes,
                    "arcforge-cli: not in the list: {}: {}",
                    escape_display(path),
                    escape_display(reason),
                );
            }
            if report.recovered && code != 0 {
                let _ = writeln!(notes, "arcforge-cli: {SCAN_NOTE}");
            }
            if code != 0 && report.outcome == TestOutcome::Verified {
                // Only the paths left out keep this from exit 0.
                let _ = writeln!(
                    notes,
                    "arcforge-cli: every entry read was verified, but the list leaves out {} of them.",
                    left_out.len()
                );
            } else if code != 0 {
                let _ = writeln!(notes, "arcforge-cli: {}", summary(&report));
            }
            emit(stdout, &list, code, notes)
        }
    }
}

pub(crate) fn check(
    snapshot: &ArchiveSnapshot,
    listed: &[ListedChecksum],
    remaining: Remaining,
    cancel: &CancellationToken,
    json: bool,
    stdout: &mut dyn Write,
) -> Output {
    let report = match verify_checksums(
        snapshot,
        listed,
        &limits(snapshot, remaining),
        cancel,
        &mut |_| {},
    ) {
        Ok(report) => report,
        Err(error) => return archive_error(error, json),
    };
    let code = exit_code(report.outcome);
    if json {
        let text = json_text(&serde_json::json!({"kind": "hash_check", "data": {
            "snapshot_id": snapshot.id,
            "metadata_revision": snapshot.metadata_revision,
            "algorithm": "sha256",
            "byte_domain": "uncompressed_entry",
            "report": report,
        }}));
        return emit(stdout, &text, code, String::new());
    }
    let mut text = String::new();
    for check in &report.checks {
        let result = match &check.result {
            ChecksumResult::Matches => "OK".to_owned(),
            ChecksumResult::Differs { .. } => "FAILED".to_owned(),
            ChecksumResult::Missing => "MISSING: no such file in the archive".to_owned(),
            ChecksumResult::Ambiguous => "AMBIGUOUS: more than one file has this path".to_owned(),
            ChecksumResult::NotRead { verdict } => {
                format!("NOT READ: {}", verdict.reason().unwrap_or_default())
            }
        };
        let _ = writeln!(
            text,
            "{}: {}",
            escape_display(&check.path),
            escape_display(&result)
        );
    }
    let mut notes = String::new();
    if report.differs > 0 {
        let _ = writeln!(
            notes,
            "arcforge-cli: {} of {} listed files did not match",
            report.differs,
            report.checks.len()
        );
    }
    if report.missing + report.not_read > 0 {
        let _ = writeln!(
            notes,
            "arcforge-cli: {} listed files were not checked",
            report.missing + report.not_read
        );
    }
    if let Some(stopped) = &report.stopped {
        let _ = writeln!(notes, "arcforge-cli: the check stopped: {stopped}");
    }
    if report.recovered {
        let _ = writeln!(notes, "arcforge-cli: {SCAN_NOTE}");
    }
    emit(
        stdout,
        &text,
        code,
        if code == 0 { String::new() } else { notes },
    )
}
