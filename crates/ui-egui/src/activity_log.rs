//! The activity log: what the window's archive operations did (#147).
//!
//! A job that writes or checks an archive adds one entry when it ends. The
//! entry is made from the job's own result, so it has the counts and
//! warnings of its report. The file beside the settings is written on a
//! thread of its own; the window never waits for it.
//!
//! The log holds no passwords, and no names of entries when the archive
//! keeps its list of files secret.

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Instant;

use arcforge_core::activity::{
    self, ActivityEntry, ActivityKind, ActivityOutcome, ActivityRetention,
};
use arcforge_core::archive::{
    ArchiveError, ExtractionReport, ExtractionStatus, ItemNote, LeftOut, SkipReason, TestOutcome,
    TestReport, escape_display,
};

use super::jobs::{Completed, PreparedDocument, Reply, SaveDestination, Task, Ticket};
use super::recovery::{RecoveryCompleted, RecoveryTask};
use super::{ArchiveWorkspace, extraction_report, native_path, testing};

/// Most paths one report lists, of each kind.
const MAX_PATHS: usize = 500;
#[cfg(target_os = "macos")]
const CLEARING: &str = "Clearing the saved activity log…";
const SECRET_NAMES: &str = "The archive keeps its file names secret, so none are in this log.";

/// A running job whose end goes into the log.
pub(super) struct Running {
    ticket: Ticket,
    kind: ActivityKind,
    source: Option<PathBuf>,
    destination: Option<PathBuf>,
    started: u64,
    /// For the names of a test's entries.
    document: Option<Arc<PreparedDocument>>,
    /// Whether the archive hides its names, and whether the name of the
    /// archive itself, an entry of another, is hidden too.
    secret_names: bool,
    secret_title: bool,
    #[cfg(target_os = "macos")]
    preview_only: bool,
}

/// An entry that still lacks its sentence, which is the status line the
/// window shows once the result is applied.
pub(super) struct Finished {
    entry: ActivityEntry,
    /// The status line can have a name that the archive hides.
    secret_status: bool,
}

impl Finished {
    pub(super) fn new(entry: ActivityEntry, secret_status: bool) -> Self {
        Self {
            entry,
            secret_status,
        }
    }
}

impl Running {
    /// `None` for a job that only reads for the window.
    pub(super) fn new(ticket: Ticket, task: &Task) -> Option<Self> {
        let (kind, document, source, destination) = match task {
            Task::Extract {
                document,
                destination,
                ..
            } => (
                ActivityKind::Extract,
                Some(document),
                None,
                Some(destination.clone()),
            ),
            // A solid decoder can continue directly from Show All to
            // extraction without starting another job.
            #[cfg(target_os = "macos")]
            Task::PreviewExtraction {
                document,
                destination,
                ..
            } => (
                ActivityKind::Extract,
                Some(document),
                None,
                Some(destination.clone()),
            ),
            Task::Save {
                document,
                destination,
                ..
            } => (
                ActivityKind::Save,
                Some(document),
                None,
                match destination {
                    SaveDestination::ReplaceSource => Some(document.source.path().to_owned()),
                    SaveDestination::Chosen(path) | SaveDestination::NewFile(path) => {
                        Some(path.clone())
                    }
                },
            ),
            Task::Create { destination, .. } => {
                (ActivityKind::Create, None, None, Some(destination.clone()))
            }
            Task::ConvertArchive(request) => (
                ActivityKind::Convert,
                Some(&request.document),
                None,
                Some(request.destination.clone()),
            ),
            Task::ExportListing {
                document,
                destination,
                ..
            } => (
                ActivityKind::ExportListing,
                Some(document),
                None,
                Some(destination.clone()),
            ),
            Task::ExportMessages {
                document, target, ..
            } => (
                ActivityKind::ExportMessages,
                Some(document),
                None,
                Some(target.path().clone()),
            ),
            Task::Integrity {
                document,
                hash_entry: None,
            } => (ActivityKind::Test, Some(document), None, None),
            Task::Recovery(RecoveryTask::Check { path }) | Task::TestFile { path } => {
                (ActivityKind::Test, None, Some(path.clone()), None)
            }
            Task::Recovery(RecoveryTask::Rebuild { path, folder, .. }) => (
                ActivityKind::RebuildVolumes,
                None,
                Some(path.clone()),
                Some(folder.clone()),
            ),
            Task::Recovery(RecoveryTask::Repair {
                source,
                destination,
                ..
            }) => (
                ActivityKind::Repair,
                None,
                Some(source.clone()),
                Some(destination.clone()),
            ),
            _ => return None,
        };
        let snapshot = document.map(|document| &document.source);
        let secret_title = snapshot.is_some_and(|snapshot| snapshot.inside_encrypted_layer());
        let hides_names = match task {
            Task::Create { protection, .. } => protection.hides_names(),
            #[cfg(target_os = "macos")]
            _ => document.is_some_and(|document| document.hide_progress_names),
            #[cfg(not(target_os = "macos"))]
            _ => snapshot.is_some_and(|snapshot| snapshot.names_encrypted()),
        };
        Some(Self {
            ticket,
            kind,
            source: source.or_else(|| snapshot.map(|snapshot| snapshot.path().to_owned())),
            // The output is named after the archive, whose name is hidden.
            destination: destination.filter(|_| !secret_title),
            started: activity::now(),
            secret_names: secret_title || hides_names,
            secret_title,
            #[cfg(target_os = "macos")]
            preview_only: matches!(task, Task::PreviewExtraction { .. }),
            document: document.cloned(),
        })
    }

    /// What the job's result says. `None` when the operation is not over:
    /// the window asks for something and starts it again.
    fn finish(self, result: &Result<Completed, ArchiveError>) -> Option<Finished> {
        #[cfg(target_os = "macos")]
        if self.preview_only && !matches!(result, Ok(Completed::Extraction(_))) {
            return None;
        }
        let mut warnings = Vec::new();
        let mut written = None;
        let (mut outcome, mut report) = match result {
            Ok(Completed::Extraction(report)) => {
                warnings.clone_from(&report.warnings);
                (
                    match report.status {
                        ExtractionStatus::Completed if !report.is_complete() => {
                            ActivityOutcome::Warnings
                        }
                        ExtractionStatus::Completed => ActivityOutcome::Completed,
                        ExtractionStatus::Cancelled => ActivityOutcome::Canceled,
                        ExtractionStatus::Failed => ActivityOutcome::Failed,
                    },
                    extraction_lines(report, self.secret_names),
                )
            }
            Ok(Completed::Saved { report, path, .. }) => {
                warnings.clone_from(&report.post_commit_warnings);
                written = Some(path.clone());
                (ActivityOutcome::Completed, Vec::new())
            }
            Ok(Completed::Created { report, path, .. }) => {
                warnings.clone_from(&report.post_commit_warnings);
                written = Some(path.clone());
                let mut lines: Vec<String> = report
                    .volumes
                    .iter()
                    .chain(&report.recovery_volumes)
                    .map(|path| format!("Wrote {}", native_path::display(path)))
                    .collect();
                let complete = report.is_complete();
                self.creation_lines(&mut lines, report.left_out.iter(), report.notes.iter());
                (creation_outcome(complete), lines)
            }
            Ok(Completed::Conversion(completed)) => {
                let super::conversion::Completed::Written(report) = completed.as_ref() else {
                    return None;
                };
                warnings.clone_from(&report.written.post_commit_warnings);
                if warnings.is_empty() {
                    written = Some(report.review.destination.native_path.clone());
                }
                let mut lines = vec![format!(
                    "Converted {} files and {} folders from {} to {}.",
                    report.written.files,
                    report.written.folders,
                    report.review.source.format,
                    report.review.destination.format,
                )];
                let left_out = &report.review.left_out;
                self.creation_lines(&mut lines, left_out.iter(), std::iter::empty());
                (creation_outcome(left_out.is_empty()), lines)
            }
            Ok(Completed::CreatedBatch(batch)) => {
                for report in &batch.archives {
                    warnings.extend_from_slice(&report.post_commit_warnings);
                }
                if !batch.destination_verified {
                    warnings.push("The destination folder could no longer be verified.".into());
                }
                let mut lines: Vec<String> = batch
                    .archives
                    .iter()
                    .map(|report| format!("Wrote {}", escape_display(&report.destination)))
                    .collect();
                if batch.skipped != 0 {
                    lines.push(format!(
                        "Skipped {}.",
                        super::counted(batch.skipped as u64, "item", "items")
                    ));
                }
                let complete = batch.is_complete();
                let notes = batch.archives.iter().flat_map(|report| &report.notes);
                self.creation_lines(&mut lines, batch.left_out(), notes);
                (creation_outcome(complete), lines)
            }
            Ok(Completed::ListingExported(_)) => (ActivityOutcome::Completed, Vec::new()),
            Ok(Completed::MessagesExported(report)) => {
                warnings.clone_from(&report.warnings);
                (
                    match report.status {
                        ExtractionStatus::Cancelled => ActivityOutcome::Canceled,
                        ExtractionStatus::Failed => ActivityOutcome::Failed,
                        ExtractionStatus::Completed if report.incomplete() => {
                            ActivityOutcome::Warnings
                        }
                        ExtractionStatus::Completed => ActivityOutcome::Completed,
                    },
                    // The lines have the subjects of the messages.
                    if self.secret_names {
                        Vec::new()
                    } else {
                        super::message_export::activity_lines(report)
                    },
                )
            }
            Ok(Completed::Tested(report)) => (
                match report.outcome {
                    TestOutcome::Verified => ActivityOutcome::Completed,
                    _ => ActivityOutcome::Warnings,
                },
                self.test_lines(report),
            ),
            Ok(Completed::Recovery(completed)) => match completed {
                RecoveryCompleted::Checked(check) => {
                    #[cfg(target_os = "macos")]
                    let check = check.check();
                    (
                        if check.volumes.iter().all(|volume| {
                            volume.condition == arcforge_core::archive::rar::VolumeCondition::Intact
                        }) {
                            ActivityOutcome::Completed
                        } else {
                            ActivityOutcome::Warnings
                        },
                        vec![check.summary()],
                    )
                }
                RecoveryCompleted::Rebuilt(report) => {
                    warnings.clone_from(&report.post_commit_warnings);
                    let mut lines = vec![report.check.summary()];
                    lines.extend(
                        report
                            .written
                            .iter()
                            .map(|path| format!("Wrote {}", native_path::display(path))),
                    );
                    (ActivityOutcome::Completed, lines)
                }
                RecoveryCompleted::Repaired(report) => {
                    warnings.clone_from(&report.post_commit_warnings);
                    (ActivityOutcome::Completed, vec![report.summary()])
                }
            },
            // Anything else is not the end of a job that is logged.
            Ok(_) => return None,
            Err(ArchiveError::Cancelled) => (ActivityOutcome::Canceled, Vec::new()),
            Err(ArchiveError::OutputConflicts { .. }) => return None,
            Err(ArchiveError::CreateBatchIncomplete {
                published, cause, ..
            }) => {
                let mut lines: Vec<String> = published
                    .iter()
                    .map(|report| format!("Wrote {}", escape_display(&report.destination)))
                    .collect();
                lines.push(native_path::archive_error(cause));
                (ActivityOutcome::Failed, lines)
            }
            Err(error) => (
                ActivityOutcome::Failed,
                if self.secret_names {
                    Vec::new()
                } else {
                    vec![native_path::archive_error(error)]
                },
            ),
        };
        if self.secret_names {
            if !warnings.is_empty() {
                warnings = vec![format!(
                    "{}. {SECRET_NAMES}",
                    super::counted(warnings.len() as u64, "warning", "warnings")
                )];
            }
            if outcome != ActivityOutcome::Completed {
                report.push(SECRET_NAMES.into());
            }
        }
        if outcome == ActivityOutcome::Completed && !warnings.is_empty() {
            outcome = ActivityOutcome::Warnings;
        }
        Some(Finished {
            entry: ActivityEntry {
                kind: self.kind,
                #[cfg(target_os = "macos")]
                retained: match result {
                    Ok(Completed::Extraction(report)) if !self.secret_names => {
                        report.retained.clone()
                    }
                    _ => None,
                },
                outcome,
                source: self.source,
                destination: if self.kind == ActivityKind::Convert {
                    written.filter(|_| !self.secret_title)
                } else {
                    written.filter(|_| !self.secret_title).or(self.destination)
                },
                started: self.started,
                finished: activity::now(),
                summary: String::new(),
                warnings,
                report: report.join("\n"),
            },
            secret_status: self.secret_title
                || self.secret_names && outcome == ActivityOutcome::Failed,
        })
    }

    /// What is not in a new archive, and what is there in another way than on
    /// disk.
    fn creation_lines<'a>(
        &self,
        lines: &mut Vec<String>,
        left_out: impl Iterator<Item = &'a LeftOut>,
        notes: impl Iterator<Item = &'a ItemNote>,
    ) {
        if self.secret_names {
            let count = left_out.count();
            if count > 0 {
                lines.push(format!(
                    "Left out {}.",
                    super::counted(count as u64, "item", "items")
                ));
            }
            return;
        }
        bounded(lines, left_out, |item| {
            format!("Left out: {} ({})", escape_display(&item.path), item.reason)
        });
        bounded(lines, notes, |item| {
            format!("Changed: {} ({})", escape_display(&item.path), item.note)
        });
    }

    fn test_lines(&self, report: &TestReport) -> Vec<String> {
        let mut lines = vec![format!(
            "{} intact · {} damaged · {} not checked · {} not tested",
            report.verified, report.damaged, report.unverified, report.not_tested
        )];
        lines.extend(report.stopped.iter().cloned());
        lines.extend(report.archive_damage.iter().cloned());
        lines.extend(report.checks.iter().cloned());
        lines.extend(report.warnings.iter().cloned());
        if self.secret_names {
            return lines;
        }
        let name = |id| {
            self.document
                .as_ref()
                .and_then(|document| document.entry(id))
                .map_or_else(
                    || format!("Entry {id}"),
                    |entry| super::bounded_display(&entry.name.display),
                )
        };
        bounded(&mut lines, report.problems(), |entry| {
            format!(
                "{}: {}",
                name(entry.entry_id),
                testing::verdict_text(&entry.verdict)
            )
        });
        lines
    }
}

/// A new archive without something that was asked for ends with a warning, as
/// an extraction does.
fn creation_outcome(complete: bool) -> ActivityOutcome {
    if complete {
        ActivityOutcome::Completed
    } else {
        ActivityOutcome::Warnings
    }
}

fn extraction_lines(report: &ExtractionReport, secret_names: bool) -> Vec<String> {
    let mut lines = extraction_report::counts_lines(report);
    lines.push(extraction_report::output_notice(report).into());
    if secret_names {
        return lines;
    }
    lines.extend(extraction_report::failure_lines(report));
    #[cfg(target_os = "macos")]
    if let Some(files) = &report.retained {
        for path in files
            .names()
            .take(usize::try_from(report.files_written).unwrap_or(MAX_PATHS))
        {
            lines.push(format!("Extracted {}", escape_display(path)));
        }
    }
    bounded(&mut lines, report.replaced.iter(), |output| {
        format!("Replaced: {}", escape_display(&output.path))
    });
    bounded(&mut lines, report.kept_both.iter(), |output| {
        format!(
            "Kept both: {} as {}",
            escape_display(&output.path),
            escape_display(&output.written)
        )
    });
    bounded(&mut lines, report.changed_names.iter(), |name| {
        format!("New name: {}", super::extract_into::changed_name_line(name))
    });
    bounded(&mut lines, report.guessed_names.iter(), |name| {
        format!("Used “{}”.", escape_display(&name.path))
    });
    bounded(&mut lines, report.skipped.iter(), |output| {
        format!(
            "Skipped: {} ({})",
            escape_display(&output.path),
            skip_reason(output.reason)
        )
    });
    lines
}

pub(super) fn skip_reason(reason: SkipReason) -> &'static str {
    match reason {
        SkipReason::Chosen => "chosen",
        SkipReason::NotNewer => "the existing file is as new",
        SkipReason::TimeUnknown => "the times cannot be compared",
        SkipReason::InSkippedFolder => "its folder was skipped",
        SkipReason::Layout => "left out by the extraction options",
        SkipReason::Duplicate => "another item has the same name",
        SkipReason::LinkTargetOutside => "the link points outside the destination",
        SkipReason::LinkTargetUnsupported => "the link cannot be written safely",
        SkipReason::LinkNotCreated => "the system did not create the link",
        SkipReason::UnsafePath => "its path leads out of the destination or is too long",
        SkipReason::SpecialFile => "devices and FIFOs are not created",
        SkipReason::UnknownType => "the entry type has no file to create",
        SkipReason::NotRead => "the entry could not be read. See its details for the reason",
        SkipReason::Damaged => "the data is damaged",
        SkipReason::LinkUnresolved => "the hard link names no file in the archive",
        SkipReason::Superseded => "a later entry has the same path",
        SkipReason::MacMetadataFolder => "it held only macOS metadata",
    }
}

fn bounded<T>(lines: &mut Vec<String>, items: impl Iterator<Item = T>, line: impl Fn(T) -> String) {
    let mut more = 0_u64;
    for (index, item) in items.enumerate() {
        if index < MAX_PATHS {
            lines.push(line(item));
        } else {
            more += 1;
        }
    }
    if more != 0 {
        lines.push(format!("… and {more} more"));
    }
}

/// How long quitting waits for the last entries. The lock of the log can be
/// held by another ArcForge, and its folder can be on a server that does not
/// answer.
const WRITE_ON_EXIT: std::time::Duration = super::preferences::SAVE_ON_EXIT;

/// What the writer thread does with the file.
enum Change {
    Append(Vec<ActivityEntry>, ActivityRetention),
    Trim(ActivityRetention),
    Clear,
}

enum Written {
    Loaded {
        result: std::io::Result<activity::LoadedActivity>,
        #[cfg(target_os = "macos")]
        saved: bool,
    },
    #[cfg(target_os = "macos")]
    Cleared {
        explicit: bool,
        result: std::io::Result<()>,
    },
    Saved(std::io::Result<()>),
}

struct Writer {
    changes: mpsc::Sender<Change>,
    results: mpsc::Receiver<Written>,
}

impl Writer {
    /// Read the log at `path` once, then write what comes. A log that is
    /// kept for the session only is removed instead: another window may
    /// have written it after the user chose that.
    fn start(
        path: PathBuf,
        retention: ActivityRetention,
        context: egui::Context,
    ) -> std::io::Result<Self> {
        let (changes, pending) = mpsc::channel::<Change>();
        let (reply, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("arcforge-activity".into())
            .spawn(move || {
                let send = |written| {
                    let sent = reply.send(written).is_ok();
                    context.request_repaint();
                    sent
                };
                let result = match retention {
                    ActivityRetention::Session => activity::trim(&path, retention)
                        .map(|()| activity::LoadedActivity::default()),
                    _ => activity::load(&path),
                };
                send(Written::Loaded {
                    result,
                    #[cfg(target_os = "macos")]
                    saved: activity::has_saved_history(&path),
                });
                while let Ok(change) = pending.recv() {
                    let result = match change {
                        Change::Append(entries, retention) => {
                            activity::append_all(&path, entries, retention)
                        }
                        #[cfg(target_os = "macos")]
                        Change::Clear | Change::Trim(ActivityRetention::Session) => {
                            send(Written::Cleared {
                                explicit: matches!(change, Change::Clear),
                                result: activity::clear(&path),
                            });
                            continue;
                        }
                        Change::Trim(retention) => activity::trim(&path, retention),
                        #[cfg(not(target_os = "macos"))]
                        Change::Clear => activity::clear(&path),
                    };
                    send(Written::Saved(result));
                }
            })?;
        Ok(Self { changes, results })
    }
}

impl Drop for Writer {
    /// Close the queue and wait briefly for what is in it: an entry of the
    /// last operation is not lost when the user quits right after it.
    fn drop(&mut self) {
        drop(std::mem::replace(&mut self.changes, mpsc::channel().0));
        let deadline = Instant::now() + WRITE_ON_EXIT;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            // Disconnected once the thread has finished.
            if self.results.recv_timeout(left).is_err() {
                break;
            }
        }
    }
}

/// The finished rows use stable keys. Each window keeps a read-only
/// snapshot so forms can borrow a row without holding the desktop lock.
#[derive(Clone, Default)]
struct History {
    /// The oldest first.
    entries: Vec<(u32, Arc<ActivityEntry>)>,
    next: u32,
    retention: ActivityRetention,
    revision: u64,
    #[cfg(target_os = "macos")]
    saved_history: bool,
    #[cfg(target_os = "macos")]
    clearing: bool,
    #[cfg(target_os = "macos")]
    clear_problem: Option<String>,
}

#[cfg(target_os = "macos")]
struct DesktopHistory {
    settings: Option<PathBuf>,
    settings_unreadable: bool,
    context: egui::Context,
    history: History,
    writer: Option<Writer>,
}

#[derive(Default)]
pub(super) struct ActivityLog {
    history: History,
    #[cfg(target_os = "macos")]
    pub(super) choice: Arc<super::preferences::RetentionChoice>,
    writer: Option<Writer>,
    #[cfg(target_os = "macos")]
    shared: Option<Arc<std::sync::Mutex<DesktopHistory>>>,
    running: Option<Running>,
    queued: Vec<Running>,
    /// A link from this document's status bar to its own last report.
    latest: Option<(u32, String)>,
}

impl ActivityLog {
    /// Never wait for disk while updating the shared rows. The writer
    /// only receives commands and returns results through channels.
    fn update<T>(&mut self, edit: impl FnOnce(&mut History, Option<&Writer>) -> T) -> T {
        #[cfg(target_os = "macos")]
        if let Some(shared) = &self.shared {
            let mut session = shared.lock().expect("desktop activity");
            let DesktopHistory {
                history, writer, ..
            } = &mut *session;
            let previous = history.revision;
            let result = edit(history, writer.as_ref());
            let changed = previous != history.revision;
            if self.history.revision != history.revision {
                self.history.clone_from(history);
            }
            if changed {
                // The root also wakes covered documents and their native forms.
                let context = session.context.clone();
                drop(session);
                context.request_repaint_of(egui::ViewportId::ROOT);
            }
            return result;
        }
        edit(&mut self.history, self.writer.as_ref())
    }

    pub(super) fn entries(&self) -> &[(u32, Arc<ActivityEntry>)] {
        &self.history.entries
    }

    pub(super) fn entry(&self, key: u32) -> Option<&Arc<ActivityEntry>> {
        let index = self
            .history
            .entries
            .binary_search_by_key(&key, |(entry, _)| *entry)
            .ok()?;
        Some(&self.history.entries[index].1)
    }

    pub(super) fn revision(&self) -> u64 {
        self.history.revision
    }

    pub(super) fn retention(&self) -> ActivityRetention {
        self.history.retention
    }

    /// A peer can finish or clear a report between a native table
    /// event and the next background poll. Never act on that stale row.
    #[cfg(target_os = "macos")]
    pub(super) fn refresh_rows(&mut self) {
        self.update(|_, _| ());
    }

    /// A job was submitted. One runs at a time.
    pub(super) fn running(&mut self, job: Option<Running>) {
        if job.is_some() {
            self.running = job;
        }
    }

    /// A queued operation was submitted; several may run.
    pub(super) fn queued(&mut self, job: Running) {
        self.queued.push(job);
    }

    /// The entry of the queued operation that `reply` ends.
    pub(super) fn queued_finished(&mut self, reply: &Reply) -> Option<Finished> {
        let index = self
            .queued
            .iter()
            .position(|running| running.ticket == reply.ticket)?;
        self.queued.remove(index).finish(&reply.result)
    }

    /// The entry of the job that `reply` ends, if it is logged.
    pub(super) fn job_finished(&mut self, reply: &Reply) -> Option<Finished> {
        self.running
            .take_if(|running| running.ticket == reply.ticket)?
            .finish(&reply.result)
    }

    /// The worker stopped, so nobody knows how the running job ended.
    fn job_lost(&mut self) -> Option<Finished> {
        let running = self.running.take()?;
        Some(Finished {
            secret_status: running.secret_title,
            entry: ActivityEntry {
                kind: running.kind,
                #[cfg(target_os = "macos")]
                retained: None,
                outcome: ActivityOutcome::Failed,
                source: running.source,
                destination: running.destination,
                started: running.started,
                finished: activity::now(),
                summary: String::new(),
                warnings: Vec::new(),
                report: "The worker stopped. The state of the output is unknown.".into(),
            },
        })
    }

    fn add(&mut self, finished: Finished, status: &str) {
        let Finished {
            mut entry,
            secret_status,
        } = finished;
        entry.summary = if secret_status {
            format!("{} · {}", entry.kind.label(), entry.outcome.label())
        } else {
            status.to_owned()
        };
        let entry = entry.bounded();
        let key = self.update(|history, writer| {
            if let Some(writer) = writer {
                let _ = writer
                    .changes
                    .send(Change::Append(vec![entry.clone()], history.retention));
            }
            let key = history.push(entry);
            history.trim();
            key
        });
        self.latest = Some((key, status.to_owned()));
    }

    pub(super) fn set_retention(&mut self, retention: ActivityRetention) {
        self.update(|history, writer| {
            let before = std::mem::replace(&mut history.retention, retention);
            history.trim();
            #[cfg(target_os = "macos")]
            if before != retention {
                history.revision += 1;
            }
            if let Some(writer) = writer {
                // A session-only history has no copy on disk.
                let change = if before == ActivityRetention::Session {
                    let entries = history
                        .entries
                        .iter()
                        .map(|(_, entry)| entry.as_ref().clone());
                    Change::Append(entries.collect(), retention)
                } else {
                    Change::Trim(retention)
                };
                let _ = writer.changes.send(change);
            }
        });
    }

    #[cfg(target_os = "macos")]
    pub(super) fn can_clear(&self) -> bool {
        !self.history.clearing && (self.history.saved_history || !self.history.entries.is_empty())
    }

    #[cfg(target_os = "macos")]
    pub(super) fn history_notice(&self) -> String {
        let scope = if self.history.entries.is_empty() {
            ""
        } else {
            "Copy All includes every report, even hidden rows. Reports may contain file paths."
        };
        if let Some(reason) = &self.history.clear_problem {
            return format!("{reason} {scope}").trim_end().to_owned();
        }
        if self.history.entries.is_empty() && self.can_clear() {
            return "Clear Log also removes saved copies of damaged logs.".into();
        }
        scope.into()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn session_only(&self) -> bool {
        if let Some(shared) = &self.shared {
            return shared.lock().expect("desktop activity").writer.is_none();
        }
        self.writer.is_none()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn clear_status(&self) -> &'static str {
        if self.session_only() {
            "Cleared this session’s reports. Saved history is unchanged."
        } else if self.history.clearing {
            CLEARING
        } else if self.history.saved_history {
            "The activity log writer is unavailable. Saved history may remain."
        } else {
            "The activity log was cleared."
        }
    }

    #[cfg(any(not(target_os = "macos"), test))]
    pub(super) fn clear(&mut self) {
        self.clear_reviewed(self.revision());
    }

    pub(super) fn clear_reviewed(&mut self, revision: u64) -> bool {
        let cleared = self.update(|history, writer| {
            if history.revision != revision {
                return false;
            }
            history.entries.clear();
            history.revision += 1;
            if let Some(writer) = writer {
                #[cfg(target_os = "macos")]
                {
                    history.clearing = writer.changes.send(Change::Clear).is_ok();
                    history.saved_history = true;
                    history.clear_problem = (!history.clearing).then(|| {
                        "The activity log writer is unavailable. Saved history may remain."
                            .to_owned()
                    });
                }
                #[cfg(not(target_os = "macos"))]
                let _ = writer.changes.send(Change::Clear);
            }
            true
        });
        if cleared {
            self.latest = None;
        }
        cleared
    }

    /// The latest entry, while `status` is the line it was added with.
    pub(super) fn linked(&self, status: &str) -> Option<u32> {
        let (key, line) = self.latest.as_ref()?;
        (line == status && self.entry(*key).is_some()).then_some(*key)
    }
}
impl History {
    /// A session keeps as many entries as the file at its largest.
    const SESSION_ENTRIES: usize = 1000;

    fn push(&mut self, entry: ActivityEntry) -> u32 {
        // The Mac Activity table can send a Copy or Reveal command with
        // this key before the writer has delivered the saved rows. Reserve
        // the lower keys for those rows so that no command changes owners.
        #[cfg(target_os = "macos")]
        {
            self.next = self.next.max(Self::SESSION_ENTRIES as u32);
        }
        let key = self.next;
        self.next = self.next.wrapping_add(1);
        self.entries.push((key, Arc::new(entry)));
        self.revision += 1;
        key
    }

    fn trim(&mut self) {
        let kept = match self.retention {
            ActivityRetention::Session => Self::SESSION_ENTRIES,
            retention => retention.entries(),
        };
        let extra = self.entries.len().saturating_sub(kept);
        if extra != 0 {
            self.entries.drain(..extra);
            self.revision += 1;
        }
    }

    /// Put what the file held before the entries of this session.
    #[cfg(target_os = "macos")]
    fn loaded(&mut self, stored: Vec<ActivityEntry>) {
        let skip = stored.len().saturating_sub(Self::SESSION_ENTRIES);
        let history = (0_u32..).zip(stored.into_iter().skip(skip).map(Arc::new));
        self.entries.splice(..0, history);
        self.trim();
        self.revision += 1;
    }

    #[cfg(not(target_os = "macos"))]
    fn loaded(&mut self, stored: Vec<ActivityEntry>, link: &mut Option<(u32, String)>) {
        let session = std::mem::take(&mut self.entries);
        let latest = link.take().map(|(key, line)| {
            let position = session.iter().position(|(entry, _)| *entry == key);
            (position, line)
        });
        self.next = 0;
        for entry in stored {
            self.push(entry);
        }
        for (index, (_, entry)) in session.into_iter().enumerate() {
            let key = self.next;
            self.next += 1;
            self.entries.push((key, entry));
            if let Some((Some(position), line)) = &latest
                && *position == index
            {
                *link = Some((key, line.clone()));
            }
        }
        self.trim();
        self.revision += 1;
    }
}

impl ArchiveWorkspace {
    /// Attach a new Mac document before loading its settings. The desktop
    /// owns a single writer. Stop commands and live tickets remain local.
    #[cfg(target_os = "macos")]
    pub fn share_activity_with(&mut self, owner: &mut Self, context: &egui::Context) {
        let log = &mut owner.activity;
        let shared = log.shared.get_or_insert_with(|| {
            Arc::new(std::sync::Mutex::new(DesktopHistory {
                settings: owner.settings_path.clone(),
                settings_unreadable: owner.settings_recovery.is_some(),
                context: context.clone(),
                history: log.history.clone(),
                writer: log.writer.take(),
            }))
        });
        self.activity.history = shared.lock().expect("desktop activity").history.clone();
        self.activity.shared = Some(shared.clone());
        self.activity.choice = log.choice.clone();
    }

    /// Read the log beside the settings file and keep it there. Without
    /// settings nobody knows whether the user wants a file, so the log is
    /// for the session then and the file stays as it is.
    pub(super) fn load_activity(&mut self, retention: ActivityRetention, context: &egui::Context) {
        #[cfg(target_os = "macos")]
        if let Some(shared) = &self.activity.shared {
            let session = shared.lock().expect("desktop activity");
            if session.settings_unreadable == self.settings_recovery.is_some()
                && session.settings == self.settings_path
            {
                return;
            }
            drop(session);
            self.activity = ActivityLog::default();
        }
        if self.settings_recovery.is_some() {
            self.activity.history.retention = ActivityRetention::Session;
            return;
        }
        self.activity.history.retention = retention;
        #[cfg(target_os = "macos")]
        self.activity.choice.choose(retention);
        let Some(folder) = self
            .settings_path
            .as_deref()
            .and_then(std::path::Path::parent)
        else {
            return;
        };
        let path = folder.join(activity::FILE_NAME);
        match Writer::start(path, retention, context.clone()) {
            Ok(writer) => self.activity.writer = Some(writer),
            Err(error) => {
                self.status = format!("The activity log is kept only until you quit: {error}");
            }
        }
    }

    pub(super) fn poll_activity(&mut self) {
        let status = &mut self.status;
        #[cfg(not(target_os = "macos"))]
        let mut latest = self.activity.latest.take();
        self.activity.update(|history, writer| {
            let Some(writer) = writer else { return };
            let results: Vec<Written> = writer.results.try_iter().collect();
            for result in results {
                match result {
                    // Clear was queued after the initial read. Do not put that
                    // history back into a window the user has just cleared.
                    #[cfg(target_os = "macos")]
                    Written::Loaded { .. } if history.clearing => {}
                    #[cfg(target_os = "macos")]
                    Written::Cleared { explicit, result } => {
                        if !explicit && history.clearing {
                            continue;
                        }
                        history.clearing = false;
                        history.saved_history = result.is_err();
                        history.clear_problem = result.err().map(|error| {
                            let message = format!("Could not clear the saved activity log. Try Clear Log again. {error}");
                            escape_display(&message)
                        });
                        history.revision += 1;
                    }
                    Written::Loaded {
                        result: Ok(loaded),
                        #[cfg(target_os = "macos")]
                        saved,
                    } => {
                        #[cfg(target_os = "macos")]
                        {
                            history.saved_history = saved;
                        }
                        if let Some(aside) = &loaded.set_aside {
                            *status = format!(
                                "The activity log was damaged. The old file is {}.",
                                native_path::display(aside)
                            );
                        }
                        #[cfg(target_os = "macos")]
                        history.loaded(loaded.entries);
                        #[cfg(not(target_os = "macos"))]
                        history.loaded(loaded.entries, &mut latest);
                    }
                    Written::Loaded {
                        result: Err(error), ..
                    } => {
                        #[cfg(target_os = "macos")]
                        {
                            history.saved_history = true;
                            history.revision += 1;
                        }
                        *status = format!("The activity log could not be read: {error}");
                    }
                    Written::Saved(Ok(())) => {}
                    Written::Saved(Err(error)) => {
                        eprintln!("arcforge: the activity log could not be written: {error}");
                    }
                }
            }
        });
        #[cfg(target_os = "macos")]
        if self.status == CLEARING && !self.activity.history.clearing {
            self.status = if self.activity.history.saved_history {
                "The saved log may still contain past operations."
            } else {
                "The activity log was cleared."
            }
            .into();
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.activity.latest = latest;
        }
    }

    /// Add `finished` with the sentence the status bar shows about it.
    pub(super) fn record_activity(&mut self, finished: Finished) {
        let status = self.status.clone();
        self.activity.add(finished, &status);
    }

    pub(super) fn record_lost_activity(&mut self) {
        if let Some(finished) = self.activity.job_lost() {
            self.record_activity(finished);
        }
    }

    pub(super) fn set_activity_retention(
        &mut self,
        retention: ActivityRetention,
        context: &egui::Context,
    ) {
        #[cfg(target_os = "macos")]
        self.activity.choice.choose(retention);
        self.activity.set_retention(retention);
        self.save_setting(
            super::preferences::Change::ActivityRetention(retention),
            context,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcforge_core::archive::{FilenameEncoding, GuessedName};

    #[test]
    fn guessed_filenames_in_activity_respect_the_archive_privacy_setting() {
        let mut report = crate::tests::extraction_report(ExtractionStatus::Completed);
        report.guessed_names = vec![GuessedName {
            entry_id: 0,
            path: "S¢ren.txt".into(),
            encoding: Some(FilenameEncoding::Cp437),
            two_names: false,
        }];
        let public = extraction_lines(&report, false).join("\n");
        assert!(public.contains("S¢ren.txt"), "{public}");
        let hidden = extraction_lines(&report, true).join("\n");
        assert!(!hidden.contains("S¢ren.txt"), "{hidden}");
        assert!(hidden.contains("CP437"), "{hidden}");
    }
}
