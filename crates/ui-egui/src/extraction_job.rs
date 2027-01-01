//! An extraction as a queued operation (#46).
//!
//! The extraction sheet presents one extraction at a time: its check of
//! the destination, its conflict list, the review a solid archive holds its
//! decoder for, its progress and its report. That extraction runs as a job
//! of the window's queue, not on the worker that reads the open document,
//! so the window stays usable while it runs.
//!
//! Starting another extraction while the presented one writes moves the
//! first to the background: it goes on, and when it ends the status line,
//! the activity log and its actions after extraction report it. A background
//! extraction asks for any later input through Activity. An extraction that
//! still checks its destination or waits for a choice keeps the sheet until
//! it is answered or stopped.

use std::sync::Arc;

use arcforge_core::archive::{
    ArchiveError, DownloadMarkOutcome, ExtractionPhase, ExtractionProgress, ExtractionReport,
    ExtractionStatus,
};
use arcforge_core::jobs::{JobId, JobOutcome, JobState};

use super::jobs::{Completed, Ticket};
use super::{
    ArchiveWorkspace, ExtractionRequest, ExtractionState, Placement, bytes_progress, counted,
    extraction_report, format_bytes, sentences,
};

/// The status line about an extraction's report.
pub(super) fn report_status(report: &ExtractionReport) -> String {
    match &report.status {
        ExtractionStatus::Completed => {
            let mut parts = vec![
                format!(
                    "Extracted {}",
                    counted(report.files_written, "file", "files")
                ),
                format_bytes(report.bytes_written),
            ];
            let new_names = report.changed_names.len() as u64;
            if new_names > 0 {
                parts.push(counted(new_names, "new name", "new names"));
            }
            parts.extend(extraction_report::not_created(report));
            if report.unread() > 0 {
                parts.push(format!(
                    "{} could not be read",
                    counted(report.unread(), "file", "files")
                ));
            } else if report.contents_in_doubt {
                parts.push("The archive is damaged, so files may be wrong".into());
            } else if report.archive_damage.is_some() {
                parts.push("The archive is damaged, so files may be missing".into());
            } else if matches!(
                report.download_mark,
                DownloadMarkOutcome::NotStored | DownloadMarkOutcome::LeftOut
            ) {
                parts.push("Without the download mark".into());
            } else if new_names == 0 && report.left_out() == 0 {
                parts.push("Source archive unchanged".into());
            }
            parts.join(" · ")
        }
        ExtractionStatus::Cancelled if report.destination_created => {
            "Extraction canceled; the new directory retains completed and partial output.".into()
        }
        ExtractionStatus::Cancelled => {
            "Extraction canceled; files written before it remain in the folder.".into()
        }
        ExtractionStatus::Failed if report.destination_created => {
            "Extraction failed; inspect the retained output in the new directory.".into()
        }
        ExtractionStatus::Failed => {
            "Extraction failed; files written before the failure remain in the folder.".into()
        }
    }
}

impl ArchiveWorkspace {
    /// The ticket of the extraction the sheet presents.
    pub(super) fn extraction_ticket(&self) -> Option<Ticket> {
        self.extraction.job.map(|(_, ticket)| ticket)
    }

    /// Whether job `id` is the extraction the sheet presents.
    pub(super) fn presents_extraction(&self, id: JobId) -> bool {
        self.extraction.job.is_some_and(|(job, _)| job == id)
    }

    /// Stop the extraction the sheet presents. Returns whether one runs.
    pub(super) fn cancel_extraction_job(&mut self) -> bool {
        let ExtractionState::Running {
            cancel_requested, ..
        } = &mut self.extraction.state
        else {
            return false;
        };
        if !*cancel_requested {
            *cancel_requested = true;
            self.status = "Cancellation requested; waiting for the extraction result…".into();
        }
        if let Some((id, _)) = self.extraction.job {
            self.cancel_operation(id);
        }
        true
    }

    /// Move the extraction the sheet presents to the background, so that
    /// the sheet can take another. Only one that writes can go: one that
    /// checks its destination or waits for a choice needs the sheet.
    /// Returns whether the sheet is free.
    pub(super) fn detach_extraction(&mut self) -> bool {
        let Some((id, _)) = self.extraction.job else {
            return !super::ArchiveWorkspace::extraction_active(self);
        };
        if !self.can_detach_extraction() {
            self.error = Some(
                "Finish the choices of the running extraction, or stop it, then extract again."
                    .into(),
            );
            return false;
        }
        self.operations.move_to_background(id);
        self.extraction.request = None;
        self.extraction.job = None;
        self.extraction.state = ExtractionState::Editing;
        self.extraction.open = false;
        self.status = "The extraction goes on in the background. Activity lists it.".into();
        true
    }

    pub(super) fn can_detach_extraction(&self) -> bool {
        self.extraction.job.is_some_and(|(id, _)| {
            matches!(
                self.operations.state(id),
                Some(JobState::Queued | JobState::Resuming | JobState::Running)
            )
        }) && matches!(
            self.extraction.state,
            ExtractionState::Running {
                cancel_requested: false,
                ..
            }
        ) && !self.extraction.checking
            && self.extraction.held.is_none()
    }

    /// Show `sample` of the presented extraction on the sheet and in the
    /// status line.
    pub(super) fn show_extraction_progress(&mut self, sample: ExtractionProgress) {
        let ExtractionState::Running {
            progress,
            cancel_requested,
        } = &mut self.extraction.state
        else {
            return;
        };
        if !*cancel_requested {
            self.status = match sample.phase {
                ExtractionPhase::Checking => "Checking extraction names and destination…".into(),
                ExtractionPhase::ReadingMetadata => format!(
                    "Reading macOS metadata… {} of {} ._ files · {}",
                    sample.completed_entries,
                    sample.total_entries,
                    format_bytes(sample.bytes_written)
                ),
                ExtractionPhase::Extracting => format!(
                    "Extracting entries… {}",
                    bytes_progress(sample.bytes_written, sample.total_bytes)
                ),
                ExtractionPhase::Finalizing => "Verifying extraction output…".into(),
            };
        }
        *progress = Some(sample);
    }

    /// Apply the reply of the presented extraction. Returns whether the
    /// extraction is over. A password question or a dismissed review
    /// ends this attempt without a report. Memory questions keep their
    /// job in the queue and reach this function only after a final reply.
    pub(super) fn apply_extraction_result(
        &mut self,
        ticket: Ticket,
        result: Result<Completed, ArchiveError>,
    ) -> bool {
        let job = self.extraction.job.take();
        if self.end_held_extraction(ticket) {
            // The review was closed, and the sheet says so already.
            return false;
        }
        let canceled_check = self.extraction.checking
            && matches!(
                self.extraction.state,
                ExtractionState::Running {
                    cancel_requested: true,
                    ..
                }
            );
        if canceled_check {
            self.source_changed |= matches!(result, Err(ArchiveError::SourceChanged));
            self.cancel_extraction_review();
            return false;
        }
        // Stop came while the worker found the password wrong. Nothing was
        // written, and a question would come after the user gave up.
        let result = if matches!(result, Err(ArchiveError::WrongPassword { .. }))
            && matches!(
                self.extraction.state,
                ExtractionState::Running {
                    cancel_requested: true,
                    ..
                }
            ) {
            Err(ArchiveError::Cancelled)
        } else {
            result
        };
        let mut result = Some(result);
        self.extraction.job = job;
        let asked = self.apply_job_password_reply(ticket, &mut result);
        self.extraction.job = None;
        if asked {
            return false;
        }
        let Some(result) = result else {
            return false;
        };
        match result {
            Ok(Completed::Extraction(report)) => {
                if matches!(report.error, Some(ArchiveError::SourceChanged)) {
                    self.source_changed = true;
                }
                self.status = report_status(&report);
                if self.windows_workspace && self.native_alerts.is_some() {
                    self.status_announcement.begin_report(&self.status);
                }
                self.error = (!report.warnings.is_empty()).then(|| sentences(&report.warnings));
                self.hold_extraction_actions();
                self.extraction.open = true;
                self.extraction.checking = false;
                self.extraction.state = ExtractionState::Finished(Ok(report));
            }
            Ok(Completed::ExtractionPreview(preview)) => {
                self.apply_extraction_preview(*preview);
            }
            Err(ArchiveError::OutputConflicts { .. })
                if !self.extraction.checking
                    && self.extraction.placement == Placement::ExistingDirectory =>
            {
                // Nothing was written. List the items in the way on the next
                // frame, where a check can be submitted.
                self.status = "Checking which items already exist…".into();
                self.error = None;
                self.extraction.open = true;
                self.extraction.state = ExtractionState::Editing;
                self.extraction.recheck = true;
            }
            // Nobody knows what the job wrote before it stopped.
            Err(ArchiveError::Io(message)) if message == super::queue::LOST => {
                self.extraction.checking = false;
                self.extraction.open = true;
                self.extraction.state = ExtractionState::Interrupted(message);
                self.status =
                    "The extraction stopped unexpectedly; inspect the destination for retained output."
                        .into();
            }
            Err(error) => {
                if matches!(error, ArchiveError::SourceChanged) {
                    self.source_changed = true;
                }
                self.extraction.checking = false;
                self.status = match self.extraction.placement {
                    Placement::NewDirectory => "Extraction did not create a destination directory.",
                    Placement::ExistingDirectory => "Extraction wrote nothing to the folder.",
                }
                .into();
                self.extraction.open = true;
                self.extraction.state = ExtractionState::Finished(Err(error));
                self.error = None;
            }
            Ok(_) => {}
        }
        true
    }

    /// The end of an extraction in the background, which only the status
    /// line, the activity log and its actions report.
    pub(super) fn finish_background_extraction(
        &mut self,
        request: Option<&ExtractionRequest>,
        canceled: bool,
        result: &Result<Completed, ArchiveError>,
    ) -> JobOutcome {
        match result {
            Ok(Completed::Extraction(report)) => {
                self.status = report_status(report);
                let error = report.error.as_ref().filter(|error| {
                    report.status != ExtractionStatus::Cancelled
                        || !matches!(error, ArchiveError::Cancelled)
                });
                if let Some(error) = error {
                    self.error = Some(super::native_path::archive_error(error));
                } else if !report.warnings.is_empty() {
                    self.error = Some(sentences(&report.warnings));
                }
                if matches!(report.error, Some(ArchiveError::SourceChanged))
                    && request.is_some_and(|request| {
                        self.document
                            .as_ref()
                            .is_some_and(|open| Arc::ptr_eq(open, &request.document))
                    })
                {
                    self.source_changed = true;
                }
                let actions = request.and_then(|request| request.after.as_ref()?.take());
                self.hold_background_actions(actions, canceled);
                match report.status {
                    ExtractionStatus::Completed => JobOutcome::Completed,
                    ExtractionStatus::Cancelled => JobOutcome::Canceled,
                    ExtractionStatus::Failed => JobOutcome::Failed,
                }
            }
            Err(ArchiveError::Cancelled) => {
                self.status = "Extraction canceled; nothing was written.".into();
                JobOutcome::Canceled
            }
            Err(ArchiveError::OutputConflicts { .. }) => {
                self.status =
                    "The extraction wrote nothing: items exist in the folder. Extract again to choose what to do with them."
                        .into();
                JobOutcome::Failed
            }
            Err(error) => {
                self.status = "The extraction wrote nothing.".into();
                self.error = Some(super::native_path::archive_error(error));
                JobOutcome::Failed
            }
            Ok(_) => JobOutcome::Failed,
        }
    }

    /// Whether the job `id`, presented or not, was asked to stop.
    pub(super) fn operation_stopping(&self, id: JobId) -> bool {
        self.operations.state(id) == Some(JobState::Cancelling)
    }
}
