//! Test: read every entry of the open archive and say which are intact
//! (#45, #190). The test runs as a queued operation of its own (#46),
//! beside the archive worker, so the window stays usable; it writes nothing
//! and can be cancelled. Its result belongs to the document generation it
//! tested: opening, reverting or saving another version drops it, and so do
//! a staged edit and a change to the file. The status line still reports
//! how it ended. The inspector's checksum runs on the worker.
//!
//! macOS presents every completed test as a native report because its idle
//! workspace has no persistent status strip. Windows and Linux keep a clean
//! result in the status bar. Damaged or unchecked entries, or a test that
//! stopped early, use a native alert on every desktop and can select the
//! entries concerned.

use std::fmt::Write as _;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::source::SidecarKind;
use arcforge_core::archive::{
    ArchiveCapability, ArchiveError, EntryId, EntryVerdict, PasswordEvidence, TestOutcome,
    TestProgress, TestReport, TestedEntry, escape_display,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use arcforge_core::jobs::{Claims, JobState};

use super::jobs::{PreparedDocument, Task, ViewMode};
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, present_alert,
};
use super::operations::Operation;
use super::{ArchiveWorkspace, PickerRepaint, RowKey, archive_label, native_path, row_key};

/// The most entries the alert's details name; the rest are counted.
const DETAIL_LINES: usize = 50;

#[derive(Default)]
pub(super) struct TestState {
    /// Some while a test runs: whether cancellation was requested.
    pub running: Option<bool>,
    pub hash_entry: Option<EntryId>,
    pub checksum_algorithm: super::ChecksumAlgorithm,
    hash_result: Option<(u64, arcforge_core::archive::TestedEntry)>,
    /// The last test's report and the generation it tested.
    result: Option<(u64, Arc<TestReport>)>,
    alert: Option<AlertStage>,
    /// Only the list requested by Select Damaged Entries may scroll to it.
    #[cfg(target_os = "macos")]
    pub reveal: Option<super::jobs::Ticket>,
}

type Answer = Pin<Box<dyn Future<Output = NativeAlertAnswer> + Send>>;

enum AlertStage {
    Ask(Box<Finding>),
    Asking {
        finding: Box<Finding>,
        future: Answer,
        waker: Waker,
    },
}

/// What the alert reports, and the entries its action selects.
#[derive(Debug)]
pub(super) struct Finding {
    pub generation: u64,
    pub alert: NativeAlert,
    pub select: Vec<EntryId>,
}

fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {many}")
    }
}

/// The platform's capitalization: sentence case on Windows, title case on
/// macOS and GNOME.
fn label(title: &'static str, sentence: &'static str) -> &'static str {
    if cfg!(target_os = "windows") {
        sentence
    } else {
        title
    }
}

/// The status bar after a test of `name`.
pub(super) fn status_line(report: &TestReport, name: &str) -> String {
    let total = report.entries.len();
    let intact = report.verified;
    let unchecked = report.unverified;
    match report.outcome {
        TestOutcome::Verified if total == 0 => format!("Tested “{name}”: it has no entries."),
        TestOutcome::Verified if total == 1 => format!("Tested “{name}”: the entry is intact."),
        TestOutcome::Verified => format!("Tested “{name}”: all {total} entries are intact."),
        TestOutcome::Unverified if report.recovered && unchecked == 0 => format!(
            "Tested “{name}”: all {} intact · The archive is still damaged: its directory is missing",
            count(total, "recovered entry is", "recovered entries are")
        ),
        TestOutcome::Damaged if report.damaged == 0 && report.archive_damage.is_some() => {
            let mut line = format!("Tested “{name}”: the archive is damaged · {intact} intact");
            if unchecked + report.not_tested > 0 {
                let _ = write!(line, " · {} not checked", unchecked + report.not_tested);
            }
            line
        }
        TestOutcome::Damaged => {
            let unreadable = report.unreadable();
            let mut line = format!("Tested “{name}”: ");
            if report.damaged > unreadable {
                line += &count(
                    report.damaged - unreadable,
                    "damaged entry",
                    "damaged entries",
                );
                line += " · ";
            }
            if unreadable > 0 {
                line += &count(unreadable, "entry", "entries");
                line += " could not be read · ";
            }
            let _ = write!(line, "{intact} intact");
            if unchecked + report.not_tested > 0 {
                let _ = write!(line, " · {} not checked", unchecked + report.not_tested);
            }
            line
        }
        TestOutcome::Unverified => format!(
            "Tested “{name}”: {} not be checked · {intact} intact",
            count(unchecked, "entry could", "entries could")
        ),
        TestOutcome::Incomplete => format!(
            "The test of “{name}” stopped before the end · {intact} intact, {} not tested",
            report.not_tested
        ),
    }
}

/// "2 encrypted entries and 1 entry stored in a way it does not read".
fn unchecked_kinds(report: &TestReport) -> String {
    let mut encrypted = 0;
    let mut unsupported = 0;
    let mut skipped = 0;
    let mut missing = 0;
    for entry in report.problems() {
        match entry.verdict {
            EntryVerdict::Encrypted | EntryVerdict::WrongPassword { .. } => encrypted += 1,
            EntryVerdict::Unsupported { .. } => unsupported += 1,
            EntryVerdict::Skipped { .. } => skipped += 1,
            EntryVerdict::MissingFile { .. } => missing += 1,
            _ => {}
        }
    }
    let parts: Vec<String> = [
        (encrypted, "encrypted entry", "encrypted entries"),
        (
            unsupported,
            "entry stored in a way it does not read",
            "entries stored in a way it does not read",
        ),
        (
            skipped,
            "entry too large to test",
            "entries too large to test",
        ),
        (
            missing,
            "entry whose data is in a missing file",
            "entries whose data is in a missing file",
        ),
    ]
    .into_iter()
    .filter(|(number, ..)| *number > 0)
    .map(|(number, one, many)| count(number, one, many))
    .collect();
    match parts.as_slice() {
        [] => "some entries".into(),
        [only] => only.clone(),
        [first, second] => format!("{first} and {second}"),
        [first, middle @ .., last] => format!("{first}, {}, and {last}", middle.join(", ")),
    }
}

/// Which files are missing, and how the user can choose them.
fn missing_files(report: &TestReport) -> String {
    let base = |entry: &TestedEntry| {
        matches!(&entry.verdict, EntryVerdict::MissingFile { needs, .. }
            if *needs == SidecarKind::BASE_WIM)
    };
    // Nothing says the name of a base.
    if report.entries.iter().any(base) {
        return " The WIM that this one is based on is missing. If you have it, choose it in Info."
            .into();
    }
    let files = report.missing_files();
    let what = match files.as_slice() {
        [] => return String::new(),
        [(file, _)] => format!("“{}” is missing", escape_display(file)),
        [(file, _), rest @ ..] => format!(
            "“{}” and {} are missing",
            escape_display(file),
            count(rest.len(), "other file", "other files")
        ),
    };
    format!(" {what}. If you have it, select one of these entries and choose Preview to locate it.")
}

/// One line per entry that did not pass, for the details.
fn problem_lines(report: &TestReport) -> String {
    let mut text = String::new();
    if let Some(damage) = &report.archive_damage {
        let _ = writeln!(text, "{}", escape_display(damage));
    }
    let problems: Vec<_> = report.problems().collect();
    // On Mac a single corrupt record is named in the alert. Reserve its
    // full line even when earlier unreadable or encrypted records fill it.
    #[cfg(target_os = "macos")]
    let problems = {
        let mut problems = problems;
        if problems.len() > DETAIL_LINES
            && let Some(index) = problems
                .iter()
                .position(|entry| matches!(entry.verdict, EntryVerdict::Damaged { .. }))
            && index >= DETAIL_LINES
        {
            problems.swap(DETAIL_LINES - 1, index);
        }
        problems
    };
    for entry in problems.iter().take(DETAIL_LINES) {
        let _ = writeln!(
            text,
            "{}: {}",
            escape_display(&entry.name),
            escape_display(&entry.verdict.reason().unwrap_or_default())
        );
    }
    if problems.len() > DETAIL_LINES {
        let _ = writeln!(text, "and {} more", problems.len() - DETAIL_LINES);
    }
    if let Some(stopped) = &report.stopped {
        let _ = writeln!(text, "The test stopped: {stopped}");
    }
    // What the format let the test compare, and what it never checks.
    for check in &report.checks {
        let _ = writeln!(text, "{check}");
    }
    text.trim_end().to_owned()
}

/// Keep the filename visible even for deep paths. Details retains the
/// complete escaped path and explanation.
#[cfg(target_os = "macos")]
fn describe_damage(detail: &mut String, entry: &TestedEntry) {
    let EntryVerdict::Damaged { reason } = &entry.verdict else {
        return;
    };
    let path = escape_display(&entry.name);
    let mut reason = escape_display(reason);
    if let Some((end, _)) = reason.char_indices().nth(144) {
        reason.truncate(end);
        reason.push('…');
    }
    let _ = match path.char_indices().rev().nth(96) {
        Some((at, ch)) => write!(detail, "\n\n…{}: {reason}", &path[at + ch.len_utf8()..]),
        None => write!(detail, "\n\n{path}: {reason}"),
    };
}

/// The platform alert for a completed test, or None when its persistent
/// status bar says enough.
pub(super) fn finding(
    report: &TestReport,
    name: &str,
    generation: u64,
    appearance: arcforge_core::settings::Appearance,
) -> Option<Finding> {
    let intact = report.verified;
    let total = report.entries.len();
    // TestReport counts read failures in damaged. In a mixed Mac report,
    // only confirmed damage belongs to Select Damaged Entries.
    let unreadable = if report.damaged > 0 {
        report.unreadable()
    } else {
        0
    };
    let damage_count = if cfg!(target_os = "macos") {
        report.damaged.saturating_sub(unreadable)
    } else {
        report.damaged
    };
    let (question, mut detail, kind, select, action) = match report.outcome {
        TestOutcome::Verified if cfg!(target_os = "macos") => (
            match total {
                0 => format!("“{name}” has no entries to test."),
                1 => format!("The entry in “{name}” is intact."),
                _ => format!("All {total} entries in “{name}” are intact."),
            },
            "ArcForge verified the entries using the archive's integrity checks.".into(),
            AlertKind::Question,
            Vec::new(),
            None,
        ),
        TestOutcome::Verified => return None,
        TestOutcome::Unverified if report.unverified == 0 => return None,
        TestOutcome::Damaged if report.damaged == 0 => (
            format!("“{name}” is damaged."),
            format!(
                "{} intact. See Details for the archive error.",
                count(intact, "entry is", "entries are")
            ),
            AlertKind::Error,
            Vec::new(),
            None,
        ),
        TestOutcome::Damaged if unreadable == report.damaged => (
            if report.damaged == 1 {
                format!("An entry in “{name}” could not be read.")
            } else {
                format!("{} entries in “{name}” could not be read.", report.damaged)
            },
            format!(
                "{} intact. Reading the archive's file failed, which says nothing about \
                 what it holds. Check the disk or the connection to it, then test again.",
                count(intact, "other entry is", "other entries are")
            ),
            AlertKind::Error,
            report
                .entries
                .iter()
                .filter(|entry| entry.verdict.damaged())
                .map(|entry| entry.entry_id)
                .collect::<Vec<_>>(),
            Some(AlertAction {
                label: label("Select Unreadable Entries", "Select unreadable entries").into(),
                access_key: 'S',
            }),
        ),
        TestOutcome::Damaged => (
            if damage_count == 1 {
                format!("“{name}” has a damaged entry.")
            } else {
                format!("“{name}” has {damage_count} damaged entries.")
            },
            format!(
                "{} intact. A file extracted from a damaged entry is incomplete or wrong.",
                count(intact, "other entry is", "other entries are")
            ),
            AlertKind::Error,
            report
                .entries
                .iter()
                .filter(|entry| {
                    if cfg!(target_os = "macos") {
                        matches!(entry.verdict, EntryVerdict::Damaged { .. })
                    } else {
                        entry.verdict.damaged()
                    }
                })
                .map(|entry| entry.entry_id)
                .collect::<Vec<_>>(),
            Some(AlertAction {
                label: label("Select Damaged Entries", "Select damaged entries").into(),
                access_key: 'S',
            }),
        ),
        TestOutcome::Unverified => (
            format!("Some entries in “{name}” could not be checked."),
            format!(
                "{} intact. ArcForge could not check {}.{}",
                count(intact, "entry is", "entries are"),
                unchecked_kinds(report),
                missing_files(report)
            ),
            AlertKind::Warning,
            report
                .problems()
                .map(|entry| entry.entry_id)
                .collect::<Vec<_>>(),
            Some(AlertAction {
                label: label("Select Unchecked Entries", "Select unchecked entries").into(),
                access_key: 'S',
            }),
        ),
        TestOutcome::Incomplete => (
            format!("The test of “{name}” stopped before the end."),
            format!(
                "ArcForge stops a test that reads far more than the archive holds. {} intact; \
                 {} not tested.",
                count(
                    intact,
                    "entry was checked and is",
                    "entries were checked and are"
                ),
                report.not_tested
            ),
            AlertKind::Warning,
            Vec::new(),
            None,
        ),
    };
    if report.outcome == TestOutcome::Damaged && report.unverified > 0 {
        let _ = write!(
            detail,
            " {} not be checked.",
            count(report.unverified, "entry could", "entries could")
        );
    }
    if report.outcome == TestOutcome::Damaged && report.stopped.is_some() {
        detail.push_str(" The test stopped before the end.");
    }
    if report.recovered {
        detail.push_str(" The archive's directory is missing, so the archive stays damaged.");
    }
    #[cfg(target_os = "macos")]
    if report.outcome == TestOutcome::Damaged && damage_count > 0 {
        if unreadable > 0 {
            let _ = write!(
                detail,
                " {} could not be read. Check the disk or connection and test again.",
                count(unreadable, "entry", "entries")
            );
        }
        if damage_count == 1
            && let Some(entry) = report
                .entries
                .iter()
                .find(|entry| matches!(entry.verdict, EntryVerdict::Damaged { .. }))
        {
            describe_damage(&mut detail, entry);
        }
    }
    Some(Finding {
        generation,
        alert: NativeAlert {
            question,
            detail,
            details: (report.outcome != TestOutcome::Verified || !report.checks.is_empty())
                .then(|| problem_lines(report)),
            actions: action.into_iter().collect(),
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind,
            dismiss: Dismiss::Ok,
            appearance,
        },
        select,
    })
}

/// The inspector's line for one entry's result.
pub(super) fn verdict_text(verdict: &EntryVerdict) -> String {
    match verdict {
        EntryVerdict::Verified { .. } => "Intact".into(),
        EntryVerdict::Damaged { reason } => format!("Damaged: {reason}"),
        EntryVerdict::Unreadable { reason } => format!("Could not be read: {reason}"),
        EntryVerdict::Encrypted => "Not checked: encrypted".into(),
        EntryVerdict::WrongPassword {
            evidence: PasswordEvidence::CheckValue,
        } => "Not checked: the password does not open it".into(),
        EntryVerdict::WrongPassword {
            evidence: PasswordEvidence::Checksum,
        } => "Not checked: wrong password or damaged data".into(),
        EntryVerdict::Unsupported { reason }
        | EntryVerdict::Skipped { reason }
        | EntryVerdict::MissingFile { reason, .. } => format!("Not checked: {reason}"),
        EntryVerdict::NotTested => "Not tested: the test stopped first".into(),
    }
}

impl ArchiveWorkspace {
    pub(super) fn can_test(&self, ready: bool) -> bool {
        ready
            && self.document.as_ref().is_some_and(|document| {
                document
                    .snapshot
                    .capabilities()
                    .supports(ArchiveCapability::Test)
                    // One test of a document at a time.
                    && self.operations.test_of(document).is_none()
            })
    }

    /// Whether Stop applies to the test of the open archive.
    pub(super) fn can_stop_test(&self) -> bool {
        self.document
            .as_ref()
            .and_then(|document| self.operations.test_of(document))
            .and_then(|id| self.operations.state(id))
            .is_some_and(|state| state != JobState::Cancelling)
    }

    /// Archive > Test Archive: read every entry of the file on disk.
    pub(super) fn start_test(&mut self, context: &egui::Context) {
        if !self.toolbar_state().can_test {
            return;
        }
        // Keep the previous report even if it is still waiting for its presenter.
        if self.testing.alert.is_some() {
            self.status = "Close the alert about the last test to test again.".into();
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        // Encrypted entries are tested with the session's password; ask
        // for it first rather than skip them.
        if super::password_prompt::needed(&document, document.snapshot.entries.iter()) {
            self.ask_password(
                super::password_prompt::Purpose::Unlock {
                    document,
                    entry: None,
                    resume: super::password_prompt::Resume::Test,
                },
                None,
            );
            return;
        }
        let name = super::nested::chain_label(&document.snapshot);
        let claims = Claims::default().read(document.snapshot.path());
        let title = format!("Test “{name}”");
        let operation = Operation::Test {
            document,
            label: name.clone(),
        };
        match self.submit_operation(operation, &title, claims, context) {
            Ok((id, _)) => {
                self.testing.result = None;
                self.error = None;
                self.status = if self.operations.state(id) == Some(JobState::Queued) {
                    format!("“{name}” waits for the operations before it. Activity lists them.")
                } else {
                    format!("Testing “{name}”…")
                };
            }
            Err(reason) => self.error = Some(reason),
        }
    }

    /// The inspector hashes saved, regular members of a provider with hashing support.
    pub(super) fn hashable_selection(&self) -> Option<EntryId> {
        let document = self.document.as_ref()?;
        let entry = self.selected_preview_entry(document)?;
        (self.archive_selection_count() == 1
            && entry.kind == arcforge_core::archive::EntryKind::File
            && !document.edits.files().replaced.contains_key(&entry.id)
            && document
                .snapshot
                .capabilities()
                .supports(ArchiveCapability::Hash))
        .then_some(entry.id)
    }

    pub(super) fn start_entry_hash(&mut self, entry: EntryId, context: &egui::Context) {
        if self.source_changed
            || self.blocks_selection
            || self.password_pending()
            || !self.workspace_idle()
            || self.hashable_selection() != Some(entry)
        {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        if super::password_prompt::needed_for(&document, entry) {
            self.ask_password(
                super::password_prompt::Purpose::Unlock {
                    document,
                    entry: Some(entry),
                    resume: super::password_prompt::Resume::HashEntry(entry),
                },
                None,
            );
            return;
        }
        self.submit_integrity(document, Some(entry), "Computing SHA-256…", context);
    }

    fn submit_integrity(
        &mut self,
        document: Arc<super::jobs::PreparedDocument>,
        hash_entry: Option<EntryId>,
        status: &str,
        context: &egui::Context,
    ) {
        let before = self.current;
        self.submit(
            Task::Integrity {
                document,
                hash_entry,
            },
            false,
            status,
            context,
        );
        // Only a new ticket means the worker took this request.
        if self.current.is_some() && self.current != before {
            self.testing.running = Some(false);
            self.testing.hash_entry = hash_entry;
            if hash_entry.is_some() {
                self.testing.hash_result = None;
            } else {
                self.testing.result = None;
            }
            self.error = None;
        }
    }

    pub(super) fn entry_hash(
        &self,
        entry: EntryId,
    ) -> Option<&arcforge_core::archive::TestedEntry> {
        let (generation, result) = self.testing.hash_result.as_ref()?;
        (*generation == self.generation
            && !self.source_changed
            && result.entry_id == entry
            && self.hashable_selection() == Some(entry))
        .then_some(result)
    }

    pub(super) fn finish_entry_hash(&mut self, entry: EntryId, report: TestReport) {
        let mut result = report
            .entries
            .into_iter()
            .find(|tested| tested.entry_id == entry);
        if let Some(tested) = &mut result
            && let Some(reason) = report.stopped
        {
            tested.sha256 = None;
            tested.verdict = EntryVerdict::Skipped { reason };
        }
        self.status = if result
            .as_ref()
            .is_some_and(|tested| tested.sha256.is_some())
        {
            "SHA-256 computed."
        } else {
            "Could not compute SHA-256."
        }
        .into();
        self.testing.hash_result = result.map(|tested| (self.generation, tested));
    }

    pub(super) fn entry_hash_failed(&mut self, error: &ArchiveError) {
        self.source_changed |= error == &ArchiveError::SourceChanged;
        self.status = if error == &ArchiveError::Cancelled {
            "SHA-256 calculation canceled."
        } else {
            "Could not compute SHA-256."
        }
        .into();
        self.error = (error != &ArchiveError::Cancelled).then(|| native_path::archive_error(error));
    }

    pub(super) fn show_test_progress(&mut self, progress: TestProgress) {
        if self.testing.running != Some(false) {
            return;
        }
        let Some(document) = &self.document else {
            return;
        };
        if let Some(id) = self.testing.hash_entry {
            let size = document
                .entry(id)
                .and_then(arcforge_core::archive::ArchiveEntry::recorded_size);
            let progress = size.map_or_else(
                || super::format_bytes(progress.bytes_done),
                |total| super::bytes_progress(progress.bytes_done, total),
            );
            self.status = format!("Computing SHA-256… {progress}");
            return;
        }
        self.status = format!(
            "Testing “{}”… {} of {} entries · {}",
            archive_label(document.snapshot.path()),
            progress.entries_done,
            progress.entries_total,
            super::bytes_progress(progress.bytes_done, document.snapshot.uncompressed_size)
        );
    }

    /// Stop the test of the open archive, a queued operation (#46).
    /// `false` without one.
    pub(super) fn cancel_test_job(&mut self) -> bool {
        if !self.can_stop_test() {
            return false;
        }
        let Some(id) = self
            .document
            .as_ref()
            .and_then(|document| self.operations.test_of(document))
        else {
            return false;
        };
        self.stop_operation(id);
        true
    }

    /// Stop the SHA-256 of an entry, which the window's worker computes.
    pub(super) fn request_test_cancel(&mut self) -> bool {
        let Some(requested) = &mut self.testing.running else {
            return false;
        };
        if let Some(worker) = &mut self.worker {
            worker.cancel();
        }
        *requested = true;
        self.status = if self.testing.hash_entry.is_some() {
            "Cancellation requested. Waiting for SHA-256 to stop…"
        } else {
            "Cancellation requested; waiting for the test to stop…"
        }
        .into();
        true
    }

    pub(super) fn finish_test(&mut self, report: TestReport) {
        let Some(document) = &self.document else {
            return;
        };
        let name = super::nested::chain_label(&document.snapshot);
        self.status = status_line(&report, &name);
        self.error = None;
        if let Some(finding) = finding(&report, &name, self.generation, self.appearance) {
            #[cfg(target_os = "macos")]
            let finding = {
                let mut finding = finding;
                let saved = finding.select.len();
                finding.select.retain(|id| document.entry(*id).is_some());
                if saved > finding.select.len() {
                    let _ = write!(
                        finding.alert.detail,
                        "\n\n{} marked for deletion. Undo the deletion to see the saved entries.",
                        count(
                            saved - finding.select.len(),
                            "affected entry is",
                            "affected entries are"
                        )
                    );
                    if finding.select.is_empty() {
                        finding.alert.actions.clear();
                    }
                }
                finding
            };
            self.testing.alert = Some(AlertStage::Ask(Box::new(finding)));
        }
        self.testing.result = Some((self.generation, Arc::new(report)));
    }

    /// A test of an archive that the window no longer shows ended without
    /// a report.
    pub(super) fn test_failed_elsewhere(&mut self, name: &str, error: &ArchiveError) {
        self.status = match error {
            ArchiveError::Cancelled => format!("The test of “{name}” was canceled."),
            ArchiveError::SourceChanged => {
                format!("The test stopped: “{name}” changed on disk.")
            }
            _ => format!("“{name}” could not be tested."),
        };
        if *error != ArchiveError::Cancelled {
            self.error = Some(native_path::archive_error(error));
        }
    }

    pub(super) fn test_failed(&mut self, error: &ArchiveError) {
        let name = self.document.as_ref().map_or_else(
            || "the archive".into(),
            |document| super::nested::chain_label(&document.snapshot),
        );
        match error {
            ArchiveError::Cancelled => {
                self.status = format!("The test of “{name}” was canceled.");
            }
            ArchiveError::SourceChanged => {
                self.source_changed = true;
                self.status = format!("The test stopped: “{name}” changed on disk.");
                self.error = Some(native_path::archive_error(error));
            }
            _ => {
                self.status = format!("“{name}” could not be tested.");
                self.error = Some(native_path::archive_error(error));
            }
        }
    }

    /// A clean result belongs to this saved generation only.
    pub(super) fn verified_test_summary(
        &self,
        document: &super::PreparedDocument,
    ) -> Option<(String, usize)> {
        let (generation, report) = self.testing.result.as_ref()?;
        (*generation == self.generation
            && !self.source_changed
            && !document.edits.is_dirty()
            && report.outcome == TestOutcome::Verified
            && report.whole_archive
            && report.stopped.is_none()
            && !report.recovered
            && !report.entries.is_empty())
        .then(|| {
            (
                status_line(report, &super::nested::chain_label(&document.snapshot)),
                report.entries.len(),
            )
        })
    }

    /// The last test's result for an entry of the current document.
    pub(super) fn test_verdict(&self, entry: EntryId) -> Option<&EntryVerdict> {
        let (generation, report) = self.testing.result.as_ref()?;
        if *generation != self.generation || self.source_changed {
            return None;
        }
        // A whole-archive Test visits snapshot entries in directory order.
        // Look up that row directly, even when the selected file is last.
        if report.whole_archive {
            return report
                .entries
                .get(usize::try_from(entry).ok()?)
                .filter(|tested| tested.entry_id == entry)
                .map(|tested| &tested.verdict);
        }
        report
            .entries
            .iter()
            .find(|tested| tested.entry_id == entry)
            .map(|tested| &tested.verdict)
    }

    /// The alert about the last test, if one is waiting or on screen.
    #[cfg(any(test, feature = "native-capture"))]
    pub(super) fn test_alert(&self) -> Option<NativeAlert> {
        match self.testing.alert.as_ref()? {
            AlertStage::Ask(finding) | AlertStage::Asking { finding, .. } => {
                Some(finding.alert.clone())
            }
        }
    }

    /// Keep the workspace modal while the native presenter waits for an answer.
    /// Some Linux compositors still deliver input to the parent in this state.
    pub(super) fn test_alert_on_screen(&self) -> bool {
        matches!(self.testing.alert, Some(AlertStage::Asking { .. }))
    }

    pub(super) fn service_test_alert<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        if matches!(self.testing.alert, Some(AlertStage::Ask(_)))
            && let Some(AlertStage::Ask(finding)) = self.testing.alert.take()
        {
            let waker = Waker::from(Arc::new(PickerRepaint(context.clone())));
            let Some(future) =
                present_alert(&mut self.native_alerts, finding.alert.clone(), parent)
            else {
                return;
            };
            self.testing.alert = Some(AlertStage::Asking {
                finding,
                future,
                waker,
            });
        }
        let answered = match &mut self.testing.alert {
            Some(AlertStage::Asking { future, waker, .. }) => {
                match future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
                    Poll::Ready(answer) => Some(answer),
                    Poll::Pending => None,
                }
            }
            _ => None,
        };
        if let Some(answer) = answered
            && let Some(AlertStage::Asking { finding, .. }) = self.testing.alert.take()
        {
            if let NativeAlertAnswer::Unavailable(reason) = &answer {
                eprintln!("arcforge: the native alert could not be shown: {reason}");
            }
            if answer == NativeAlertAnswer::Action(0) {
                self.select_tested(&finding, context);
            }
        }
    }

    /// Change the list until it shows the selected entries: end a search and
    /// the staged-changes list, open their folders in the outline, and in a
    /// view of one folder go to the folder of the first one.
    fn show_selected_entries(&mut self, document: &PreparedDocument, context: &egui::Context) {
        let shown = self.rows.iter().filter(|row| {
            let key = row_key(document, **row);
            matches!(key, RowKey::Entry(_)) && self.row_selected(&key)
        });
        if shown.count() == self.selected_entries.len() {
            return;
        }
        let mut parents = Vec::new();
        #[cfg(target_os = "macos")]
        let mut hidden = false;
        for &id in &self.selected_entries {
            if let Some(entry) = document.entry(id) {
                let name = &entry.name.display;
                #[cfg(target_os = "macos")]
                {
                    hidden |= arcforge_core::archive::is_hidden_archive_path(name);
                }
                let end = name.trim_end_matches('/').rfind('/');
                parents.push(end.map_or("", |end| &name[..=end]));
            }
        }
        #[cfg(target_os = "macos")]
        if hidden {
            self.reveal_hidden_rows();
        }
        self.query.clear();
        self.show_changes = false;
        let folder = self.folder.clone().unwrap_or_default();
        let target = match self.view_mode {
            ViewMode::Outline | ViewMode::List | ViewMode::FlatList => {
                if self.view_mode == ViewMode::Outline {
                    // The outline opens a folder by its path with the slash.
                    self.expanded_folders
                        .extend(parents.iter().flat_map(|parent| {
                            let ends = parent.match_indices('/');
                            ends.map(|(end, _)| parent[..=end].to_owned())
                        }));
                }
                let inside = parents.iter().all(|parent| parent.starts_with(&folder));
                inside.then_some(folder)
            }
            ViewMode::Columns | ViewMode::Icons => parents.first().map(|&parent| parent.to_owned()),
        };
        let target = target.filter(|folder| !folder.is_empty());
        if target == self.folder {
            self.filter(context);
        } else {
            #[cfg(target_os = "macos")]
            {
                self.folder = target;
                self.filter_and_select(
                    None,
                    context,
                    Some(super::folder_positions::Movement::Reveal),
                );
            }
            #[cfg(not(target_os = "macos"))]
            self.navigate(target, context);
        }
    }

    /// Select the entries the alert named, opening their folders in the
    /// outline so they show.
    pub(super) fn select_tested(&mut self, finding: &Finding, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        if self.source_changed {
            self.status =
                "The test result no longer applies because the archive changed on disk.".into();
            return;
        }
        if finding.generation != self.generation || self.document.is_none() {
            self.status =
                "The test result no longer applies: the archive was edited or opened again.".into();
            return;
        }
        if !self.workspace_idle() {
            self.status = "Wait for the current task to finish, then select the entries.".into();
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(document) = self.document.clone()
            && !finding.select.is_empty()
        {
            self.repaint = Some(context.clone());
            self.submit(
                Task::CheckTestSelection {
                    document,
                    entries: Arc::from(finding.select.as_slice()),
                },
                true,
                "Checking the tested archive…",
                context,
            );
        }
        #[cfg(not(target_os = "macos"))]
        self.reveal_tested(&finding.select, context);
    }

    pub(super) fn reveal_tested(&mut self, entries: &[EntryId], context: &egui::Context) {
        let Some(document) = self.document.clone() else {
            return;
        };
        // A report can replace the selection without rebuilding the list.
        // Drop the previous preview and keyboard anchor even in that case.
        #[cfg(target_os = "macos")]
        self.clear_selection();
        self.selected_entries = entries.iter().copied().collect();
        self.selected_folders.clear();
        self.selected_staged.clear();
        self.show_inspector = true;
        self.show_selected_entries(&document, context);
        // A changed search or folder cleared the inspected entry.
        self.selected = entries.first().copied();
        self.selection_anchor = self.selected.map(RowKey::Entry);
        #[cfg(target_os = "macos")]
        {
            self.testing.reveal = self.current;
            if self.current.is_none() {
                self.reveal_keyboard_row = self.keyboard_row_index(&document);
            }
        }
        let count = entries.len();
        self.status = if count == 1 {
            "Selected 1 entry from the test.".into()
        } else {
            format!("Selected {count} entries from the test.")
        };
    }
}
