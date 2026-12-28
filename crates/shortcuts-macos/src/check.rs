//! Test Archive: read every entry and compare it with its checksum.

use std::collections::BTreeSet;
use std::path::Path;

use arcforge_core::archive::{
    ArchiveCapability, ArchiveLimits, ArchiveSnapshot, FilenamePolicy, IntegrityMode,
    OpenProgressSink, PasswordStatus, StreamLimits, TestOutcome, builtin_registry, escape_display,
    test_archive,
};

use crate::create::count;
use crate::{Failure, Job, LISTED, Outcome, TestRequest, TestResult};

/// Open `archive` for an action. The action has no password to give, so
/// an archive that needs one is refused before any work.
pub(crate) fn open(archive: &Path, job: &Job) -> Result<ArchiveSnapshot, Failure> {
    let snapshot = builtin_registry().open_at_level(
        crate::edition().level,
        archive,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        job.token(),
        None,
        &OpenProgressSink::default(),
    )?;
    if snapshot.password_status() == PasswordStatus::Missing {
        return Err(Failure::new(
            "password_unavailable",
            format!(
                "“{}” is protected with a password. The Shortcuts actions cannot ask for one or read saved passwords yet. Open it in ArcForge instead.",
                escape_display(&file_name(archive))
            ),
        ));
    }
    Ok(snapshot)
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub(crate) fn run(request: &TestRequest, job: &Job) -> Result<Outcome, Failure> {
    let snapshot = open(&request.archive, job)?;
    snapshot.require(ArchiveCapability::Test)?;
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        job.token(),
        &mut |progress| {
            job.report(
                0,
                1,
                progress.entries_done as u64,
                progress.entries_total as u64,
            )
        },
    )?;
    let name = escape_display(&file_name(&request.archive));
    let problems: Vec<String> = report
        .problems()
        .take(LISTED)
        .map(|entry| escape_display(&entry.name))
        .collect();
    let (outcome, mut message) = match report.outcome {
        TestOutcome::Verified => (
            "verified",
            format!(
                "“{name}” is intact: {} checked.",
                count(report.verified, "entry", "entries")
            ),
        ),
        TestOutcome::Damaged if (1..=report.unreadable()).contains(&report.damaged) => (
            "damaged",
            format!(
                "“{name}” could not be read at {}{}{}.",
                count(report.damaged, "entry", "entries"),
                if problems.is_empty() { "" } else { ": " },
                problems.join(", ")
            ),
        ),
        TestOutcome::Damaged => (
            "damaged",
            format!(
                "“{name}” is damaged: {} failed the check{}{}.",
                count(report.damaged, "entry", "entries"),
                if problems.is_empty() { "" } else { ": " },
                problems.join(", ")
            ),
        ),
        TestOutcome::Unverified => (
            "unverified",
            format!(
                "Nothing in “{name}” is damaged, and {} could not be checked.",
                count(report.unverified, "entry", "entries")
            ),
        ),
        TestOutcome::Incomplete => (
            "incomplete",
            format!(
                "The test of “{name}” stopped early: {}.",
                report.stopped.as_deref().unwrap_or("a limit was reached")
            ),
        ),
    };
    if let Some(damage) = &report.archive_damage {
        message.push(' ');
        message.push_str(&crate::sentence(damage));
    }
    for warning in &report.warnings {
        message.push(' ');
        message.push_str(&crate::sentence(warning));
    }
    let mut outcome_record = Outcome::completed(message, vec![request.archive.clone()]);
    outcome_record.test = Some(TestResult {
        outcome,
        verified: report.verified as u64,
        damaged: report.damaged as u64,
        unverified: report.unverified as u64,
        not_tested: report.not_tested as u64,
        problems,
    });
    Ok(outcome_record)
}
