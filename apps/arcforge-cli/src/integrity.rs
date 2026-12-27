//! `test` and `hash`: a verdict for every entry, sha256sum lists of entry
//! contents, and checking such a list against the archive (#45).
//!
//! The report goes to stdout whatever the outcome; the exit code says what
//! it found. Lines about files left out of a list go to stderr, so stdout
//! stays a list `sha256sum --check` can read.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use arcforge_core::archive::{
    ArchiveError, ArchiveSnapshot, CancellationToken, ChecksumCheckError, ChecksumChecks,
    ChecksumList, ChecksumListFile, ChecksumResult, EntryId, EntryVerdict, IntegrityMode,
    StreamLimits, TestOutcome, TestProgress, TestReport, WorkPhase, WorkProgress, check_checksums,
    checksum_list, escape_display, escape_message, list_line, test_opened_archive,
};

use crate::work_progress::WorkLine;
use crate::{Document, Output, Remaining, WithMember, archive_error, stream_json};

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

/// A test's progress, shown on `line` with the bytes it has decoded.
fn shown_on(line: &WorkLine) -> impl FnMut(TestProgress) + '_ {
    |step| {
        line.sink().report(WorkProgress::step(
            WorkPhase::Entries,
            step.entries_done as u64,
            step.entries_total as u64,
            step.bytes_done,
        ));
    }
}

/// The limits of a test: none of its own, since the user started it and
/// can stop it, held to what the script's read and time limits left after
/// the open.
fn limits(remaining: Remaining) -> StreamLimits {
    remaining.bound(StreamLimits::user_started())
}

/// Write the report to stdout and return the exit code, with `notes` for
/// stderr.
pub(crate) fn emit(stdout: &mut dyn Write, report: &str, code: u8, notes: String) -> Output {
    match stdout.write_all(report.as_bytes()) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
        Err(error) => {
            return Output {
                code: 1,
                text: format!("error: output failed: {error}\n"),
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

fn label(verdict: &EntryVerdict) -> &'static str {
    match verdict {
        EntryVerdict::Verified { .. } => "OK",
        EntryVerdict::Damaged { .. } => "Damaged",
        EntryVerdict::Encrypted => "Encrypted",
        EntryVerdict::WrongPassword { .. } => "Wrong password",
        EntryVerdict::Unsupported { .. } => "Unsupported",
        EntryVerdict::Skipped { .. } => "Skipped",
        EntryVerdict::Unreadable { .. } => "Unreadable",
        EntryVerdict::MissingFile { .. } => "Missing file",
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
        TestOutcome::Damaged => {
            let (failed, unreadable) = (report.damaged, report.unreadable());
            let mut text = if unreadable == failed {
                format!("Unreadable: the file could not be read at {failed} of {total} entries")
            } else {
                format!("Damaged: {failed} of {total} entries failed")
            };
            if (1..failed).contains(&unreadable) {
                let _ = write!(text, ", {unreadable} of them could not be read");
            }
            let _ = write!(
                text,
                "; {} verified, {} not checked.",
                report.verified,
                report.unverified + report.not_tested
            );
            text
        }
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
    let line = WorkLine::new(match mode {
        IntegrityMode::Test => "Testing the archive",
        IntegrityMode::Sha256 => "Hashing the files",
    });
    let tested = test_opened_archive(
        snapshot,
        selected,
        mode,
        &limits(remaining),
        cancel,
        &mut shown_on(&line),
    );
    line.clear();
    let report = match tested {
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
        let document = crate::tagged_json(kind, data);
        if document.code != 0 {
            return document;
        }
        return emit(stdout, &document.text, code, String::new());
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
            // What the format let the test compare, such as a package's
            // digests, and what it does not check, such as a signature.
            for check in &report.checks {
                let _ = writeln!(text, "{check}");
            }
            // The warnings of the list follow the result.
            for warning in &report.warnings {
                if snapshot.own_warnings().all(|listed| listed != warning) {
                    let _ = writeln!(text, "Warning: {}", escape_display(warning));
                }
            }
            // A file that the whole archive is based on has its own line.
            let mut hints = String::new();
            if snapshot.missing_source().is_none() {
                for (file, native) in report.missing_files() {
                    let _ = writeln!(
                        hints,
                        "If you have {}, give it with --sidecar {}.",
                        escape_display(file),
                        crate::sidecar_argument(native, file)
                    );
                }
            }
            emit(stdout, &text, code, hints)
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
                    "error: {place}: {} (entry {}): {}",
                    escape_display(&entry.name),
                    entry.entry_id,
                    escape_display(&entry.verdict.reason().unwrap_or_default()),
                );
            }
            for (path, reason) in &left_out {
                let _ = writeln!(
                    notes,
                    "error: not in the list: {}: {}",
                    escape_display(path),
                    escape_display(reason),
                );
            }
            if report.recovered && code != 0 {
                let _ = writeln!(notes, "error: {SCAN_NOTE}");
            }
            if code != 0 && report.outcome == TestOutcome::Verified {
                // Only the paths left out keep this from exit 0.
                let _ = writeln!(
                    notes,
                    "error: every entry read was verified, but the list leaves out {} of them.",
                    left_out.len()
                );
            } else if code != 0 {
                let _ = writeln!(notes, "error: {}", summary(&report));
            }
            emit(stdout, &list, code, notes)
        }
    }
}

pub(crate) fn check(
    snapshot: &ArchiveSnapshot,
    checksums: &mut (PathBuf, ChecksumList<ChecksumListFile>),
    remaining: Remaining,
    cancel: &CancellationToken,
    json: bool,
    stdout: &mut dyn Write,
) -> Output {
    let (path, list) = checksums;
    let line = WorkLine::new("Checking the listed files");
    let checked = check_checksums(
        snapshot,
        list,
        &limits(remaining),
        cancel,
        &mut shown_on(&line),
    );
    line.clear();
    let run = match checked {
        Ok(run) => run,
        Err(error) => return list_error(path, error, json),
    };
    let summary = run.summary().clone();
    let code = exit_code(summary.outcome);
    let lines = list.lines();
    // The results are written as the list is read again, one line at a
    // time, so a list of any length is reported without holding it.
    let checks = match run.checks(list, cancel) {
        Ok(checks) => checks,
        Err(error) => return list_error(path, error, json),
    };
    if json {
        let failed = RefCell::new(None);
        let streamed = StreamedChecks {
            checks: RefCell::new(Some(checks)),
            failed: &failed,
        };
        let fields = |value: serde_json::Value| match value {
            serde_json::Value::Object(map) => map,
            _ => serde_json::Map::new(),
        };
        let report = WithMember {
            fields: fields(serde_json::to_value(&summary).unwrap_or_default()),
            key: "checks",
            value: &streamed,
        };
        let data = WithMember {
            fields: fields(serde_json::json!({
                "snapshot_id": snapshot.id,
                "metadata_revision": snapshot.metadata_revision,
                "algorithm": "sha256",
                "byte_domain": "uncompressed_entry",
            })),
            key: "report",
            value: &report,
        };
        let written = stream_json(&Document::new("hash_check", data), stdout);
        if let Some(error) = failed.into_inner() {
            return list_error(path, error, json);
        }
        if written.code != 0 {
            return written;
        }
        return Output {
            code,
            text: String::new(),
        };
    }
    let mut writer = io::BufWriter::with_capacity(1 << 16, stdout);
    let mut output_failed = None;
    for check in checks {
        let check = match check {
            Ok(check) => check,
            Err(error) => {
                let _ = writer.flush();
                return list_error(path, error, json);
            }
        };
        let result = match &check.result {
            ChecksumResult::Matches => "OK".to_owned(),
            ChecksumResult::Differs { .. } => "FAILED".to_owned(),
            ChecksumResult::Missing => "MISSING: no such file in the archive".to_owned(),
            ChecksumResult::Ambiguous => "AMBIGUOUS: more than one file has this path".to_owned(),
            ChecksumResult::NotRead { verdict } => {
                format!("NOT READ: {}", verdict.reason().unwrap_or_default())
            }
        };
        if let Err(error) = writeln!(
            writer,
            "{}: {}",
            escape_display(&check.path),
            escape_display(&result)
        ) {
            output_failed = Some(error);
            break;
        }
    }
    if let Some(error) = output_failed.or_else(|| writer.flush().err())
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        return Output {
            code: 1,
            text: format!("error: output failed: {error}\n"),
        };
    }
    if code == 0 {
        return Output {
            code,
            text: String::new(),
        };
    }
    let mut notes = String::new();
    if summary.differs > 0 {
        let _ = writeln!(
            notes,
            "error: {} of {lines} listed files did not match",
            summary.differs,
        );
    }
    if summary.missing + summary.not_read > 0 {
        let _ = writeln!(
            notes,
            "error: {} listed files were not checked",
            summary.missing + summary.not_read
        );
    }
    if let Some(stopped) = &summary.stopped {
        let _ = writeln!(notes, "error: the check stopped: {stopped}");
    }
    if summary.recovered {
        let _ = writeln!(notes, "error: {SCAN_NOTE}");
    }
    Output { code, text: notes }
}

/// The checks of a JSON report, serialized as the list is read again. A
/// list that changed or could not be read stops the output where it was:
/// what was written stays on standard output as an incomplete document,
/// and the error is kept in `failed` for the command to report on standard
/// error with its exit code.
struct StreamedChecks<'c, 'r, 'a> {
    checks: RefCell<Option<ChecksumChecks<'r, 'a, ChecksumListFile>>>,
    failed: &'c RefCell<Option<ChecksumCheckError>>,
}

impl serde::Serialize for StreamedChecks<'_, '_, '_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error as _, SerializeSeq};
        let mut sequence = serializer.serialize_seq(None)?;
        let checks = self.checks.borrow_mut().take();
        for check in checks.into_iter().flatten() {
            match check {
                // A value keeps the members in the sorted order the report
                // had when it was built as one document.
                Ok(check) => sequence
                    .serialize_element(&serde_json::to_value(&check).map_err(S::Error::custom)?)?,
                Err(error) => {
                    let message = error.to_string();
                    *self.failed.borrow_mut() = Some(error);
                    return Err(S::Error::custom(message));
                }
            }
        }
        sequence.end()
    }
}

/// The output of a check that failed: the archive's error, or one about
/// the list, which changed or could not be read again (exit 4).
fn list_error(path: &Path, error: ChecksumCheckError, json: bool) -> Output {
    let error = match error {
        ChecksumCheckError::Archive(error) => return archive_error(error, json),
        ChecksumCheckError::List(error) => format!("--check {}: {error}", path.display()),
    };
    if json {
        return crate::error_output(
            4,
            serde_json::json!({"error": {"kind": "checksum_list", "detail": error}}),
        );
    }
    Output {
        code: 4,
        text: format!("error: {}\n", escape_message(&error)),
    }
}
