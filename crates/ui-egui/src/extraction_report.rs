//! Present a finished extraction through the same owned dialog adapter as
//! the other archive reports. The in-window form still runs the extraction.

use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::{
    ArchiveError, DownloadMarkOutcome, ExtractionReport, ExtractionStatus, escape_display,
    guessed_names_text,
};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::filename_review::{ReviewPurpose, ReviewScope};
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::{
    ArchiveWorkspace, ExtractionState, PickerRepaint, Placement, counted, extract_into,
    format_bytes, native_path, sentences,
};

// Opening a Windows TaskDialog immediately takes focus from the live
// region. A single frame was insufficient for Narrator on Server 2025 x64.
const REPORT_ANNOUNCEMENT_SECONDS: f64 = 0.25;

#[derive(Default)]
pub(super) enum Presentation {
    #[default]
    Pending,
    Showing(NativeAlertFuture, Waker),
    Fallback,
}

pub(super) fn heading(report: &ExtractionReport) -> &'static str {
    match report.status {
        ExtractionStatus::Completed if report.left_out() > 0 => "Some files were not extracted",
        ExtractionStatus::Completed if report.contents_in_doubt => "Some files may be damaged",
        ExtractionStatus::Completed if !report.is_whole() => "Some files may be missing",
        ExtractionStatus::Completed => "Extraction complete",
        ExtractionStatus::Cancelled => "Extraction canceled",
        ExtractionStatus::Failed => "Extraction failed",
    }
}

pub(super) fn result_counts(report: &ExtractionReport) -> String {
    format!(
        "{} · {} · {}",
        counted(report.files_written, "file", "files"),
        counted(report.directories_created, "directory", "directories"),
        format_bytes(report.bytes_written)
    )
}

pub(super) fn planned_count(report: &ExtractionReport) -> String {
    let (finished, planned) = report.finished();
    format!("{finished} of {planned} planned entries completed")
}

/// How many files the report has no data of. The warnings say why.
fn unread_line(report: &ExtractionReport) -> Option<String> {
    let unread = report.unread();
    (unread > 0).then(|| {
        let verb = if unread == 1 { "was" } else { "were" };
        format!(
            "{} could not be read and {verb} left out",
            counted(unread, "file", "files")
        )
    })
}

/// How many entries were asked for and not created, for a reason that is not
/// in their data. Activity lists them with the reasons.
pub(super) fn not_created(report: &ExtractionReport) -> Option<String> {
    let count = report.left_out() - report.unread();
    (count > 0).then(|| {
        let verb = if count == 1 { "was" } else { "were" };
        format!("{} {verb} not created", counted(count, "item", "items"))
    })
}

/// The counts of a report. They name no entry.
pub(super) fn counts_lines(report: &ExtractionReport) -> Vec<String> {
    let mut lines = vec![result_counts(report), planned_count(report)];
    lines.extend(unread_line(report));
    lines.extend(not_created(report).map(|line| format!("{line}. Activity says why.")));
    lines.extend(extract_into::report_counts(report));
    lines.extend(guessed_names_text(&report.guessed_names));
    lines.extend(extract_into::report_apple_double(report));
    if report.download_mark == DownloadMarkOutcome::LeftOut {
        lines.push("Without the archive’s download mark, as chosen in Settings.".into());
    }
    lines
}

/// What stopped an extraction, and the file it stopped in.
pub(super) fn failure_lines(report: &ExtractionReport) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(incomplete) = &report.incomplete {
        lines.push(format!(
            "Incomplete file: {}",
            escape_display(&incomplete.path)
        ));
        lines.push(format!(
            "{} bytes written to this file",
            incomplete.bytes_written
        ));
    }
    lines.extend(report.error.as_ref().map(native_path::archive_error));
    lines
}

pub(super) fn output_notice(report: &ExtractionReport) -> &'static str {
    if report.status == ExtractionStatus::Completed {
        "The source archive is unchanged."
    } else if report.destination_created {
        "The new directory is retained. It may contain completed files and incomplete output."
    } else {
        "Files written before the stop remain in the folder, and replaced files stay replaced. The file being replaced keeps its old content."
    }
}

pub(super) fn before_writing_notice(new_folder: bool) -> &'static str {
    if new_folder {
        "No destination directory was created by this operation."
    } else {
        "Nothing was written to the folder."
    }
}

pub(super) fn error_recovery(error: &ArchiveError) -> &'static str {
    match error {
        ArchiveError::DestinationExists(_) => "Choose another name for the new folder.",
        _ => {
            "For a filename conflict or unresolved name, return to the archive and adjust Filename interpretation."
        }
    }
}

pub(super) fn destination_text(target: &std::path::Path) -> String {
    // Keep Unicode paths verbatim. Escape non-Unicode native units.
    target
        .to_str()
        .map_or_else(|| native_path::display(target), str::to_owned)
}

impl ArchiveWorkspace {
    pub(super) fn extraction_native_report_pending(&self) -> bool {
        self.extraction.open
            && self.extraction.metadata_review.is_none()
            && self.native_alerts.is_some()
            && !matches!(self.extraction.report_presentation, Presentation::Fallback)
            && matches!(
                self.extraction.state,
                ExtractionState::Finished(_) | ExtractionState::Interrupted(_)
            )
    }

    fn extraction_report_alert(&self) -> Option<NativeAlert> {
        let target = native_path::display(&self.extraction.target());
        let mut alert = NativeAlert {
            question: String::new(),
            detail: String::new(),
            details: None,
            actions: Vec::new(),
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Information,
            dismiss: Dismiss::Done,
            appearance: self.appearance,
            close_requested: None,
        };
        match &self.extraction.state {
            ExtractionState::Finished(Ok(report)) => {
                alert.question = heading(report).into();
                alert.kind = match report.status {
                    ExtractionStatus::Completed if !report.is_complete() => AlertKind::Warning,
                    ExtractionStatus::Completed => AlertKind::Information,
                    ExtractionStatus::Cancelled => AlertKind::Warning,
                    ExtractionStatus::Failed => AlertKind::Error,
                };
                let mut lines = vec![target];
                lines.extend(counts_lines(report));
                lines.push(output_notice(report).into());
                for warning in &report.warnings {
                    lines.push(sentences(std::slice::from_ref(warning)));
                }
                lines.extend(failure_lines(report));
                alert.detail = lines.join("\n");
                alert.actions.push(report_action("Copy Destination", 'C'));
                if !report.guessed_names.is_empty() {
                    alert.actions.push(report_action("Choose Encoding…", 'E'));
                }
            }
            ExtractionState::Finished(Err(error)) => {
                let cancelled = matches!(error, ArchiveError::Cancelled);
                alert.question = if cancelled {
                    "Extraction canceled"
                } else {
                    "Could not extract"
                }
                .into();
                alert.kind = if cancelled {
                    AlertKind::Warning
                } else {
                    AlertKind::Error
                };
                let new_folder = self.extraction.placement == Placement::NewDirectory;
                alert.detail = format!(
                    "{}\n\n{}\n{}",
                    native_path::archive_error(error),
                    before_writing_notice(new_folder),
                    error_recovery(error)
                );
                alert.actions.push(report_action("Edit Destination", 'E'));
            }
            ExtractionState::Interrupted(error) => {
                alert.question = "Extraction worker stopped".into();
                alert.kind = AlertKind::Error;
                alert.detail = format!(
                    "{}\n\nThe final output state is unknown. Inspect this directory for retained files:\n{target}",
                    escape_display(error)
                );
            }
            _ => return None,
        }
        Some(alert)
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn capture_extraction_report_alert(&self) -> Option<NativeAlert> {
        matches!(
            self.extraction.report_presentation,
            Presentation::Showing(..)
        )
        .then(|| self.extraction_report_alert())
        .flatten()
    }

    pub(super) fn service_extraction_report<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        // A memory question for another job can be on screen when this
        // extraction ends. Let the native alert finish before the report.
        if !self.extraction_native_report_pending() || self.memory_prompt_on_screen() {
            return;
        }
        if self.windows_workspace
            && matches!(self.extraction.report_presentation, Presentation::Pending)
            && matches!(self.extraction.state, ExtractionState::Finished(Ok(_)))
            && let Some(since) = self.status_announcement.live_status_since(&self.status)
        {
            let remaining = since + REPORT_ANNOUNCEMENT_SECONDS - context.input(|i| i.time);
            if remaining > 0.0 {
                context.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
                return;
            }
        }
        if matches!(self.extraction.report_presentation, Presentation::Pending)
            && let Some(alert) = self.extraction_report_alert()
        {
            self.extraction.report_presentation =
                match present_alert(&mut self.native_alerts, alert, parent) {
                    Some(future) => Presentation::Showing(
                        future,
                        Waker::from(Arc::new(PickerRepaint(context.clone()))),
                    ),
                    None => {
                        context.request_repaint();
                        Presentation::Fallback
                    }
                };
        }
        let Presentation::Showing(future, waker) = &mut self.extraction.report_presentation else {
            return;
        };
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        self.extraction.report_presentation = Presentation::Pending;
        match (&self.extraction.state, answer) {
            (ExtractionState::Finished(Ok(_)), NativeAlertAnswer::Action(0)) => {
                context.copy_text(destination_text(&self.extraction.target()));
            }
            (ExtractionState::Finished(Ok(_)), NativeAlertAnswer::Action(1)) => {
                self.close_extraction_sheet();
                self.begin_filename_review(
                    ReviewPurpose::Interpretation,
                    ReviewScope::Archive,
                    context,
                );
            }
            (ExtractionState::Finished(Err(_)), NativeAlertAnswer::Action(0)) => {
                self.extraction.state = ExtractionState::Editing;
            }
            (_, NativeAlertAnswer::Unavailable(reason)) => {
                eprintln!("arcforge: could not show the extraction report: {reason}");
                self.extraction.report_presentation = Presentation::Fallback;
            }
            _ => self.close_extraction_sheet(),
        }
        context.request_repaint();
    }
}

fn report_action(label: &str, access_key: char) -> AlertAction {
    AlertAction {
        label: super::new_archive::platform_case(label).into(),
        access_key,
    }
}
