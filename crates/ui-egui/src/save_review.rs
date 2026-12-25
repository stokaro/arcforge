//! A native review for the private stage owned by the active Save job.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::task::{Context as TaskContext, Poll, Waker};
use std::time::{Duration, Instant};

use arcforge_core::archive::{
    ArchiveError, CancellationToken, Publication, RewriteAttribute, RewriteAttributeAction,
    RewriteDownloadMark, RewriteEntryMetadata, RewriteMetadataPreview, RewriteReviewDecision,
    RewriteStreamChange, ZipReplacementPermissions,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::jobs::{JobProgress, Ticket};
use super::lifecycle::{
    AlertAction, AlertKind, AlertParent, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
};
use super::{Appearance, ArchiveWorkspace, PickerRepaint, bounded_display, native_path};

type Answer = Result<(), ArchiveError>;

pub(super) const REVIEW_TIME_LIMIT: &str = "time to review the save";

pub(super) struct Request {
    report: RewriteMetadataPreview,
    warn: bool,
    answer: SyncSender<Answer>,
    close_requested: Arc<AtomicBool>,
}

/// Keep the exclusive worker ticket and its verified stage until a decision.
/// The wait owns no workspace state and never blocks the UI thread.
/// `warn` asks about an archive that another program relies on even if
/// nothing else needs a decision: the user has not been told yet.
pub(super) fn request(
    report: &RewriteMetadataPreview,
    warn: bool,
    cancel: &CancellationToken,
    deadline: Option<Instant>,
    progress: &mut dyn FnMut(JobProgress),
) -> Result<RewriteReviewDecision, ArchiveError> {
    let warn = warn && report.change_warning.is_some();
    if !warn && !report.needs_confirmation() {
        return Ok(RewriteReviewDecision::Proceed);
    }
    super::jobs::check_cancel(cancel)?;
    let (answer, incoming) = mpsc::sync_channel(1);
    let close_requested = Arc::<AtomicBool>::default();
    progress(JobProgress::SaveReview(Box::new(Request {
        report: report.clone(),
        warn,
        answer,
        close_requested: close_requested.clone(),
    })));
    let result = wait_for_answer(&incoming, cancel, deadline);
    close_requested.store(true, Ordering::Release);
    result.map(|()| RewriteReviewDecision::Approved)
}

/// Wait for the answer until `deadline`, or without a time limit.
fn wait_for_answer(
    incoming: &mpsc::Receiver<Answer>,
    cancel: &CancellationToken,
    deadline: Option<Instant>,
) -> Answer {
    const POLL: Duration = Duration::from_millis(100);
    let expired = || deadline.is_some_and(|deadline| Instant::now() >= deadline);
    loop {
        super::jobs::check_cancel(cancel)?;
        if expired() {
            return Err(ArchiveError::LimitExceeded(REVIEW_TIME_LIMIT.into()));
        }
        let wait = deadline.map_or(POLL, |deadline| {
            deadline.saturating_duration_since(Instant::now()).min(POLL)
        });
        match incoming.recv_timeout(wait) {
            Ok(decision) => {
                super::jobs::check_cancel(cancel)?;
                if expired() {
                    return Err(ArchiveError::LimitExceeded(REVIEW_TIME_LIMIT.into()));
                }
                return decision;
            }
            Err(RecvTimeoutError::Disconnected) => return Err(ArchiveError::Cancelled),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

pub(super) struct Review {
    ticket: Ticket,
    /// The label of the archive format being saved, such as ZIP or RAR.
    format: String,
    report: RewriteMetadataPreview,
    /// The user has not been told yet what the change can do to the app that
    /// the archive belongs to.
    warn: bool,
    answer: Option<SyncSender<Answer>>,
    close_requested: Arc<AtomicBool>,
    page: usize,
    alert: Option<(NativeAlertFuture, Waker)>,
}

impl Drop for Review {
    fn drop(&mut self) {
        self.close_requested.store(true, Ordering::Release);
    }
}

impl Review {
    fn pages(&self, scroll: bool) -> usize {
        let path = self.report.destination_path();
        let path_rows = windows_destination(&native_path::display(path))
            .map_or(0, |destination| destination.path_rows.len());
        self.pages_with_path_rows(scroll, path_rows)
    }

    fn pages_with_path_rows(&self, scroll: bool, path_rows: usize) -> usize {
        let file = &self.report.file_metadata;
        let count = self.report.entries.len()
            + self
                .report
                .stream
                .as_ref()
                .map_or(0, |stream| stream.changes.len())
            + file.attributes.as_ref().map_or(0, Vec::len)
            + file.stage_warnings.len()
            + path_rows;
        count.div_ceil(page_size(scroll)).max(1)
    }

    fn native_alert(&self, appearance: Appearance, scroll: bool) -> NativeAlert {
        let report = &self.report;
        let (question, action) = match report.publication {
            Publication::NewFile => (format!("Save this {} copy?", self.format), "Save Copy"),
            Publication::ReplaceSource => ("Save these archive changes?".into(), "Save"),
            Publication::ReplaceExisting => ("Replace this file?".into(), "Replace File"),
        };
        let path = report.destination_path();
        let target = native_path::display(path);
        let windows_target = windows_destination(&target);
        let path_rows = windows_target
            .as_ref()
            .map_or(&[][..], |target| target.path_rows.as_slice());
        let long_target = windows_target.as_ref().map_or_else(
            || native_path::bounded_label(&target) != target,
            |_| !path_rows.is_empty(),
        );
        let mut detail = if long_target {
            let name = path.file_name().map_or(path, std::path::Path::new);
            let name = native_path::display(name);
            let name = if cfg!(windows) {
                wrap_task_dialog_path(&name)
            } else {
                name
            };
            format!("Destination file\n{name}")
        } else {
            let path = windows_target
                .as_ref()
                .map_or(target.as_str(), |target| target.path.as_str());
            format!("Destination\n{path}")
        };
        if report.publication == Publication::ReplaceExisting {
            detail.push_str("\n\nThis save replaces the existing file at this location.");
        }
        let file = &report.file_metadata;
        if let Some(mode) = &file.mode
            && mode.original != mode.output
        {
            let _ = write!(
                detail,
                "\nArchive file permissions change from {:04o} to {:04o}.",
                mode.original, mode.output
            );
        }
        if let Some(comment) = &report.archive_comment {
            let _ = write!(
                detail,
                "\nArchive comment changes from {} to {} bytes.",
                comment.original_bytes, comment.output_bytes
            );
        }
        if let Some(encryption) = &report.encryption {
            let _ = write!(detail, "\nEncryption · {}", encryption.summary());
        }
        if file.attributes.is_none() {
            detail.push_str("\nArchive file attributes could not be fully inventoried.");
        }
        match file.download_mark {
            RewriteDownloadMark::NotPresent => {}
            RewriteDownloadMark::CarryFromSource => {
                detail.push_str("\nDownload mark source · Opened archive");
            }
            RewriteDownloadMark::CarryFromReplacedFile => {
                detail.push_str("\nDownload mark source · File being replaced");
            }
            RewriteDownloadMark::Unverified => {
                detail.push_str("\nArcForge could not verify the download mark.");
            }
        }
        for warning in &report.input_warnings {
            let _ = write!(detail, "\n\n{warning}");
        }
        // A save over the opened file had its own alert.
        if let Some(warning) = &report.change_warning
            && (self.warn || report.publication != Publication::ReplaceSource)
        {
            let _ = write!(detail, "\n\n{}", warning.before(report.publication));
        }
        let mut actions = vec![AlertAction {
            label: action.into(),
            access_key: action.chars().next().unwrap_or('S'),
        }];
        let pages = self.pages_with_path_rows(scroll, path_rows.len());
        if pages > 1 {
            let _ = write!(detail, "\n\nPage {} of {pages}", self.page + 1);
            actions.push(if self.page + 1 == pages {
                AlertAction {
                    label: "First Page".into(),
                    access_key: 'F',
                }
            } else {
                AlertAction {
                    label: "Next Page".into(),
                    access_key: 'N',
                }
            });
        }
        let size = page_size(scroll);
        let rows = path_rows
            .iter()
            .map(|row| Row::Destination(row))
            .chain(
                file.stage_warnings
                    .iter()
                    .map(|warning| Row::Warning(warning)),
            )
            .chain(
                report
                    .stream
                    .iter()
                    .flat_map(|stream| &stream.changes)
                    .map(Row::Stream),
            )
            .chain(report.entries.iter().map(Row::Entry))
            .chain(file.attributes.iter().flatten().map(Row::Attribute))
            .skip(self.page * size)
            .take(size)
            .map(Row::text)
            .collect::<Vec<_>>()
            .join("\n\n");
        let details = if scroll {
            if long_target && self.page == 0 {
                Some(format!("Full destination path\n{target}\n\n{rows}"))
            } else {
                (!rows.is_empty()).then_some(rows)
            }
        } else {
            if long_target && windows_target.is_none() {
                let _ = write!(detail, "\n\nFull destination path\n{target}");
            }
            if !rows.is_empty() {
                let _ = write!(detail, "\n\n{rows}");
            }
            None
        };
        let alert = NativeAlert {
            question,
            detail,
            details,
            actions,
            loses_data: true,
            destructive: Some(0),
            document_close: false,
            kind: AlertKind::Warning,
            dismiss: Dismiss::Cancel,
            appearance,
            close_requested: Some(self.close_requested.clone()),
        };
        #[cfg(test)]
        super::alert_inventory::record_offered(&alert, scroll);
        alert
    }
}

struct WindowsDestination {
    path: String,
    path_rows: Vec<String>,
}

fn windows_destination(value: &str) -> Option<WindowsDestination> {
    cfg!(windows).then(|| task_dialog_destination(value))
}

fn task_dialog_destination(value: &str) -> WindowsDestination {
    let path = wrap_task_dialog_path(value);
    let lines: Vec<_> = path.lines().collect();
    let path_rows = if lines.len() <= 6 {
        Vec::new()
    } else {
        let chunks = lines.chunks(3);
        let total = chunks.len();
        chunks
            .enumerate()
            .map(|(index, lines)| {
                format!(
                    "Full destination path · Part {} of {total}\n{}",
                    index + 1,
                    lines.join("\n")
                )
            })
            .collect()
    };
    WindowsDestination { path, path_rows }
}

fn path_columns(grapheme: &str) -> usize {
    if grapheme.is_ascii() {
        grapheme.len()
    } else {
        2
    }
}

/// TaskDialog can ellipsize one long path run. Prefer breaks after native
/// separators, and split a long component only across grapheme boundaries.
fn wrap_task_dialog_path(value: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation as _;

    const LINE_COLUMNS: usize = 32;
    let mut display = String::with_capacity(value.len());
    let mut columns = 0;
    for component in value.split_inclusive(['/', '\\']) {
        let component_columns = component.graphemes(true).map(path_columns).sum::<usize>();
        if columns != 0 && columns + component_columns > LINE_COLUMNS {
            display.push('\n');
            columns = 0;
        }
        for grapheme in component.graphemes(true) {
            let width = path_columns(grapheme);
            if columns + width > LINE_COLUMNS {
                display.push('\n');
                columns = 0;
            }
            display.push_str(grapheme);
            columns += width;
        }
    }
    display
}

fn page_size(scroll: bool) -> usize {
    if scroll { 64 } else { 4 }
}

enum Row<'a> {
    Destination(&'a str),
    Warning(&'a str),
    Stream(&'a RewriteStreamChange),
    Entry(&'a RewriteEntryMetadata),
    Attribute(&'a RewriteAttribute),
}

impl Row<'_> {
    fn text(self) -> String {
        match self {
            Self::Destination(path) => path.to_owned(),
            Self::Warning(warning) => bounded_display(warning),
            Self::Stream(change) => format!("Compressed stream · {}", change.detail),
            Self::Entry(entry) => {
                let action = if entry.copy { "Copy" } else { "Entry" };
                let mut row = format!("{action} · {}", bounded_display(&entry.output_path));
                if let Some(replacement) = &entry.replacement {
                    let _ = write!(
                        row,
                        "\nDisk modification time · {}",
                        replacement.input.modification_time
                    );
                    match replacement.output.permissions {
                        ZipReplacementPermissions::UnixMode { mode } => {
                            let _ = write!(row, "\nStored ZIP mode {mode:04o}");
                        }
                        ZipReplacementPermissions::ReadOnlyFlag { read_only } => {
                            row.push_str(if read_only {
                                "\nSets the read-only flag"
                            } else {
                                "\nClears the read-only flag"
                            });
                        }
                    }
                }
                for (header, fields) in [("Local", &entry.local), ("Central", &entry.central)] {
                    if fields.utf8 == Some(true) {
                        let _ = write!(row, "\n{header} header uses UTF-8");
                    }
                    let mut counts = std::collections::BTreeMap::<_, usize>::new();
                    for id in &fields.removed_extra_fields {
                        *counts.entry(id).or_default() += 1;
                    }
                    if !counts.is_empty() {
                        let _ = write!(row, "\n{header} header drops fields");
                        for (id, count) in counts {
                            let _ = write!(row, " {id:#06x}");
                            if count > 1 {
                                let _ = write!(row, " (×{count})");
                            }
                        }
                    }
                }
                if let Some(comment) = &entry.comment {
                    let _ = write!(
                        row,
                        "\nEntry comment changes from {} to {} bytes",
                        comment.original_bytes, comment.output_bytes
                    );
                }
                row
            }
            Self::Attribute(attribute) => {
                let name = attribute.raw_name_hex.as_ref().map_or_else(
                    || bounded_display(&attribute.name),
                    |bytes| format!("0x{}", bounded_display(bytes)),
                );
                let action = match attribute.action {
                    RewriteAttributeAction::LeaveOnSource => "stays on the source",
                    RewriteAttributeAction::PreserveIfSupported => "carried where supported",
                    RewriteAttributeAction::SystemManaged => "system managed",
                };
                format!("Archive file attribute · {name} · {action}")
            }
        }
    }
}

impl ArchiveWorkspace {
    #[cfg(feature = "native-capture")]
    pub(super) fn capture_save_review_alert(&self) -> Option<NativeAlert> {
        let review = self.save_review.as_ref()?;
        review.alert.as_ref()?;
        Some(review.native_alert(self.appearance, self.native_input_review.is_some()))
    }

    pub(super) fn receive_save_review(&mut self, ticket: Ticket, request: Request) {
        if self.current != Some(ticket)
            || self.saving != Some(false)
            || self.save_review.is_some()
            || request.close_requested.load(Ordering::Acquire)
        {
            return;
        }
        let format = self.document.as_ref().map_or_else(
            || "archive".to_owned(),
            |document| document.snapshot.capabilities().format.label.clone(),
        );
        self.status = format!("Review the {format} metadata before saving.");
        self.save_review = Some(Review {
            ticket,
            format,
            report: request.report,
            warn: request.warn,
            answer: Some(request.answer),
            close_requested: request.close_requested,
            page: 0,
            alert: None,
        });
    }

    /// Revoke approval and wait for the platform to acknowledge dismissal.
    pub(super) fn finish_save_review(&mut self) {
        if let Some(review) = &mut self.save_review {
            review.answer = None;
            review.close_requested.store(true, Ordering::Release);
            if review.alert.is_none() {
                self.save_review = None;
            }
        }
    }

    pub(super) fn service_save_review<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(review) = &mut self.save_review else {
            return;
        };
        let scroll = self.native_input_review.is_some();
        if review.alert.is_none() {
            if review.close_requested.load(Ordering::Acquire) {
                self.save_review = None;
                return;
            }
            let presenter = if scroll {
                &mut self.native_input_review
            } else {
                &mut self.native_alerts
            };
            let alert = review.native_alert(self.appearance, scroll);
            let Some(present) = presenter.as_mut() else {
                self.answer_save_review(
                    NativeAlertAnswer::Unavailable("a native save review is unavailable".into()),
                    context,
                );
                return;
            };
            let future = present(alert, AlertParent::of(parent));
            review.alert = Some((
                future,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let (future, waker) = review.alert.as_mut().expect("review is presented");
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            self.answer_save_review(answer, context);
        }
    }

    pub(super) fn answer_save_review(
        &mut self,
        answer: NativeAlertAnswer,
        context: &egui::Context,
    ) {
        let Some(mut review) = self.save_review.take() else {
            return;
        };
        if self.current != Some(review.ticket)
            || self.saving != Some(false)
            || review.close_requested.load(Ordering::Acquire)
        {
            return;
        }
        let Some(respond) = review.answer.take() else {
            return;
        };
        let pages = review.pages(self.native_input_review.is_some());
        let decision = match answer {
            NativeAlertAnswer::Action(0) => Ok(()),
            NativeAlertAnswer::Action(1) if pages > 1 => {
                review.page = (review.page + 1) % pages;
                review.answer = Some(respond);
                review.alert = None;
                self.save_review = Some(review);
                context.request_repaint();
                return;
            }
            NativeAlertAnswer::Unavailable(reason) => Err(ArchiveError::Io(format!(
                "Could not show the native save review: {reason}"
            ))),
            _ => Err(ArchiveError::Cancelled),
        };
        let approved = decision.is_ok();
        if approved && review.report.change_warning.is_some() {
            self.change_warning_shown();
        }
        if respond.try_send(decision).is_ok() && approved {
            self.status = format!("Publishing the verified {}…", review.format);
        }
        context.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_dialog_path_breaks_preserve_every_destination_character() {
        use unicode_segmentation::UnicodeSegmentation as _;

        let destination = r"C:\Work\project-folder-0123456789\docs\save-review-target.zip";
        let lines = wrap_task_dialog_path(destination);
        assert!(lines.contains("\nsave-review-target.zip"));
        assert_eq!(lines.lines().collect::<String>(), destination);

        let destination = format!(r"\\server\share\{}.zip", "文件🗃".repeat(25));
        let lines = wrap_task_dialog_path(&destination);
        assert_eq!(lines.lines().collect::<String>(), destination);
        assert!(
            lines
                .lines()
                .all(|line| line.graphemes(true).map(path_columns).sum::<usize>() <= 32)
        );
    }

    #[test]
    fn long_task_dialog_paths_use_numbered_rows_and_keep_graphemes_together() {
        let component = format!("{}e\u{301}", "a".repeat(31));
        let destination = format!(r"C:\{}", vec![component; 20].join("\\"));
        let label = task_dialog_destination(&destination);
        assert_eq!(label.path.lines().collect::<String>(), destination);
        assert!(label.path.lines().all(|line| !line.starts_with('\u{301}')));
        assert!(label.path_rows.len() > 4);
        assert_eq!(
            label
                .path_rows
                .iter()
                .flat_map(|part| part.lines().skip(1))
                .collect::<String>(),
            destination
        );
        assert!(label.path_rows.iter().all(|part| part.lines().count() <= 4));
    }

    /// The user has seen the alert about the app, but not what is said about
    /// the files of this save.
    #[test]
    fn a_warning_about_an_added_file_asks_and_is_shown() {
        use arcforge_core::archive::{
            ArchiveEdits, ArchiveLimits, FilenamePolicy, NewFolders, Renames, SaveTarget,
            StagedFiles, StreamLimits, Utf8Conversions, open_archive, preview_archive_rewrite,
        };

        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/asar/app.asar");
        let cancel = CancellationToken::new();
        let snapshot = open_archive(
            &fixture,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
        )
        .unwrap();
        let main = snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == "main.js");
        let removed = [main.unwrap().id].into();
        let mut report = preview_archive_rewrite(
            &snapshot,
            ArchiveEdits {
                removed: &removed,
                renamed: &Renames::new(),
                utf8: &Utf8Conversions::new(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &StagedFiles::new(),
            },
            SaveTarget::ReplaceSource,
            &StreamLimits::user_started(),
            &cancel,
        )
        .unwrap();
        let mut asked = 0;
        for warning in [None, Some("“big.bin” is 2 GiB or larger.")] {
            report.input_warnings = warning.map(str::to_owned).into_iter().collect();
            let result = request(&report, false, &cancel, None, &mut |progress| {
                let JobProgress::SaveReview(request) = progress else {
                    panic!("only the review is reported");
                };
                asked += 1;
                let review = Review {
                    ticket: Ticket {
                        generation: 0,
                        request: 0,
                    },
                    format: "ASAR".into(),
                    report: request.report.clone(),
                    warn: request.warn,
                    answer: None,
                    close_requested: request.close_requested.clone(),
                    page: 0,
                    alert: None,
                };
                let alert = review.native_alert(Appearance::default(), true);
                assert_eq!(alert.question, "Save these archive changes?");
                assert!(alert.detail.ends_with("\n\n“big.bin” is 2 GiB or larger."));
                assert!(!alert.detail.contains("belongs to an app"));
                request.answer.send(Ok(())).unwrap();
            });
            let decision = if warning.is_some() {
                RewriteReviewDecision::Approved
            } else {
                RewriteReviewDecision::Proceed
            };
            assert_eq!(result, Ok(decision));
        }
        assert_eq!(asked, 1);
    }

    #[test]
    fn a_ready_approval_cannot_win_after_the_review_deadline() {
        let (send, incoming) = mpsc::sync_channel(1);
        send.send(Ok(())).unwrap();
        let result = wait_for_answer(&incoming, &CancellationToken::new(), Some(Instant::now()));
        assert_eq!(
            result,
            Err(ArchiveError::LimitExceeded(REVIEW_TIME_LIMIT.into()))
        );
    }
}
