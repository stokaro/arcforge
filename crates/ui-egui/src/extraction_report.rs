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
        #[cfg(target_os = "macos")]
        ExtractionStatus::Completed if report.download_mark == DownloadMarkOutcome::NotStored => {
            "Extraction finished with a warning"
        }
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
    #[cfg(target_os = "macos")]
    if report.destination_created
        || report.files_written > 0
        || report.directories_created > 0
        || report
            .incomplete
            .as_ref()
            .is_some_and(|entry| !entry.replacing)
    {
        match report.download_mark {
            DownloadMarkOutcome::Kept if report.status == ExtractionStatus::Completed => {
                lines.push("Download mark kept.".into())
            }
            DownloadMarkOutcome::LeftOut => {
                lines.push("Download mark omitted for this extraction.".into())
            }
            // A failure to store a mark has its own warning from the worker.
            DownloadMarkOutcome::Absent
            | DownloadMarkOutcome::NotStored
            | DownloadMarkOutcome::Kept => {}
        }
    }
    #[cfg(not(target_os = "macos"))]
    if report.download_mark == DownloadMarkOutcome::LeftOut {
        lines.push("Without the archive’s download mark, as chosen in Settings.".into());
    }
    lines
}

/// What stopped an extraction, and the file it stopped in.
pub(super) fn failure_lines(report: &ExtractionReport) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(incomplete) = &report.incomplete {
        #[cfg(target_os = "macos")]
        if incomplete.replacing {
            lines.push(format!(
                "Replacement stopped for {}. ArcForge left the existing file in place.",
                escape_display(&incomplete.path)
            ));
            lines.push(format!(
                "{} bytes written to a temporary copy",
                incomplete.bytes_written
            ));
            lines.extend(report.error.as_ref().map(native_path::archive_error));
            return lines;
        }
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
    /// Only a refusal before writing can return directly to the folder
    /// panel. A low-space stop during a write has a retained-output report.
    #[cfg(target_os = "macos")]
    fn offer_other_folder(&self, error: &ArchiveError) -> bool {
        !self.extraction.background_review
            && self.extraction.request.is_some()
            && matches!(
                error,
                ArchiveError::InsufficientSpace {
                    needed: Some(_),
                    ..
                } | ArchiveError::DestinationNotWritable { .. }
                    | ArchiveError::InvalidDestination(_)
                    | ArchiveError::FolderNotGranted { .. }
            )
    }

    #[cfg(target_os = "macos")]
    fn choose_other_folder(&mut self) {
        let scope = self.extraction.scope;
        // The panel may be canceled. Keep the draft but retire the old
        // review, including all decisions about the first destination.
        let current = self.extraction.request.take().is_some_and(|request| {
            self.document
                .as_ref()
                .is_some_and(|owner| Arc::ptr_eq(owner, &request.document))
                && request.destination == self.extraction.target()
                && match (&request.selection, scope) {
                    (super::ExtractionSelection::All, super::ExtractionScope::All) => true,
                    (super::ExtractionSelection::ExactEntries(ids), _) => {
                        self.extraction.filters.active()
                            && !self.extraction.filters.editing()
                            && self.extraction.filters.ids(self) == Some(ids.as_slice())
                    }
                    (
                        super::ExtractionSelection::Entries(ids),
                        super::ExtractionScope::Selected,
                    ) => {
                        ids.iter().eq(self.selected_entries.iter())
                            && request.folders == self.selected_folders
                    }
                    _ => false,
                }
        });
        self.extraction.state = ExtractionState::Editing;
        self.extraction_form_serial = self.extraction_form_serial.wrapping_add(1);
        // The panel may be canceled, returning to this same destination.
        // Discard the old reading even if the user picks no new folder.
        self.extraction.space =
            super::extraction_space::Disclosure::new(self.extraction.space.visible());
        if current && self.can_open_extraction(scope) {
            self.request_extraction_parent(scope, super::ExtractionParent::Browse);
        } else {
            self.close_extraction_sheet();
            self.status = "Check the archive and selection before extracting again.".into();
        }
    }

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

    #[cfg(target_os = "macos")]
    fn can_show_unmarked_output(&self, report: &ExtractionReport) -> bool {
        report.status == ExtractionStatus::Completed
            && report.download_mark == DownloadMarkOutcome::NotStored
            && report.retained.is_some()
            && self.help.desktop.is_some()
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
                    #[cfg(target_os = "macos")]
                    ExtractionStatus::Completed
                        if report.download_mark == DownloadMarkOutcome::NotStored =>
                    {
                        AlertKind::Warning
                    }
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
                #[cfg(target_os = "macos")]
                if self.can_show_unmarked_output(report) {
                    alert.actions.push(report_action("Show in Finder", 'F'));
                }
            }
            ExtractionState::Finished(Err(ArchiveError::Cancelled)) => {
                // A stop after writing carries an ExtractionReport and is
                // handled above. Only this branch can promise no output.
                let new_folder = self.extraction.placement == Placement::NewDirectory;
                alert.question = "Extraction canceled".into();
                alert.detail = format!("{target}\n\n{}", before_writing_notice(new_folder));
            }
            ExtractionState::Finished(Err(error)) => {
                #[cfg(target_os = "macos")]
                if self.offer_other_folder(error) {
                    alert.question = match error {
                        ArchiveError::InsufficientSpace { .. } => "Not enough space to extract",
                        ArchiveError::InvalidDestination(_) => "Cannot use this destination",
                        _ => "Cannot write to this folder",
                    }
                    .into();
                    alert.kind = AlertKind::Warning;
                    alert.detail = format!(
                        "{target}\n\n{}\n\nChoose a different folder or cancel extraction.",
                        native_path::archive_error(error)
                    );
                    alert.dismiss = Dismiss::Cancel;
                    alert
                        .actions
                        .push(report_action("Choose Another Folder…", 'F'));
                    return Some(alert);
                }
                alert.question = "Could not extract".into();
                alert.kind = AlertKind::Error;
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
        if matches!(self.extraction.report_presentation, Presentation::Pending)
            && let Some(delay) = self
                .status_announcement
                .report_delay(&self.status, context.input(|i| i.time))
        {
            context.request_repaint_after(delay);
            return;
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
            #[cfg(target_os = "macos")]
            (ExtractionState::Finished(Ok(report)), NativeAlertAnswer::Action(index))
                if self.can_show_unmarked_output(report)
                    && index == 1 + usize::from(!report.guessed_names.is_empty()) =>
            {
                if let Some(outputs) = report.retained.clone() {
                    let folder = self.extraction.target();
                    self.close_extraction_sheet();
                    self.show_retained_output(Some(folder), outputs, context);
                }
            }
            (ExtractionState::Finished(Ok(report)), NativeAlertAnswer::Action(1))
                if !cfg!(target_os = "macos") || !report.guessed_names.is_empty() =>
            {
                self.close_extraction_sheet();
                self.begin_filename_review(
                    ReviewPurpose::Interpretation,
                    ReviewScope::Archive,
                    context,
                );
            }
            #[cfg(target_os = "macos")]
            (ExtractionState::Finished(Err(error)), NativeAlertAnswer::Action(0))
                if self.offer_other_folder(error) =>
            {
                self.choose_other_folder();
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
