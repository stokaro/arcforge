//! Split ZIP and AppleDouble extraction capture states.

use std::path::Path;

use super::{ArchiveWorkspace, ReadyScene, Scene, WorkspaceCommand};
use crate::{ExtractionScope, ExtractionState, NativeAlertAnswer};

pub(super) const STORAGE_FOLDER: &str = "Storage scene fixtures";
pub(super) const SPLIT_READY: &str = "Complete split ZIP";
pub(super) const SPLIT_MISSING: &str = "Missing ZIP volume";
pub(super) const SPLIT_DAMAGED: &str = "Damaged split ZIP";
pub(super) const SPLIT_FIRST: &str = "Field.z01";
const APPLE_DOUBLE: &str = "Notes from macOS.tar.gz";
const EXTRACTION_FOLDER: &str = "Extracted Notes";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadySplitZip {
    pub snapshot_id: String,
    pub format: String,
    pub entries: usize,
    pub rows: Vec<(String, String)>,
    pub reasons: Vec<String>,
    pub inspector_tab: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyAppleDoubleReport {
    pub files_written: u64,
    pub modification_times_restored: u64,
    pub permissions_restored: u64,
    pub members: usize,
    pub summary: String,
}

impl ArchiveWorkspace {
    pub(super) fn prepare_split_zip_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.recovery_alert().is_some() {
            return Ok(None);
        }
        let fixture = saved_copy
            .with_file_name(STORAGE_FOLDER)
            .join(SPLIT_READY)
            .join(SPLIT_FIRST);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            return self.open_storage_fixture(&fixture, context);
        };
        self.capture_open_failure_requested = false;
        if self.selection_count() != 0 {
            self.clear_selection();
            return Ok(None);
        }
        if !self.show_inspector {
            self.show_inspector = true;
            return Ok(None);
        }
        if self.inspector_tab != 1 {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), context);
            return Ok(None);
        }
        Ok(Some(ReadyScene::SplitZip(ReadySplitZip {
            snapshot_id: document.snapshot.id.clone(),
            format: document.snapshot.capabilities().format.id.clone(),
            entries: document.snapshot.entries.len(),
            // As the Info card shows them: a list one item to a line.
            rows: document
                .properties
                .format_details
                .iter()
                .map(|detail| (detail.label.to_owned(), crate::detail_display(detail)))
                .collect(),
            reasons: crate::unavailable_reasons(document.snapshot.capabilities()),
            inspector_tab: self.inspector_tab,
        })))
    }

    pub(super) fn prepare_apple_double_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let fixture = saved_copy.with_file_name(STORAGE_FOLDER).join(APPLE_DOUBLE);
        if self
            .document
            .as_ref()
            .is_none_or(|document| document.snapshot.path() != fixture)
        {
            return self.open_storage_fixture(&fixture, context);
        }
        self.capture_open_failure_requested = false;
        if scene == Scene::AppleDoubleReport {
            let ExtractionState::Finished(result) = &self.extraction.state else {
                if self.extraction.metadata_review.is_none()
                    && matches!(self.extraction.state, ExtractionState::Editing)
                {
                    return Err("the AppleDouble review did not start extraction".into());
                }
                return Ok(None);
            };
            let report = result.as_ref().map_err(ToString::to_string)?;
            if report.status != arcforge_core::archive::ExtractionStatus::Completed
                || report.error.is_some()
            {
                return Err(format!(
                    "AppleDouble extraction did not complete: {:?}",
                    report.error
                ));
            }
            if !self.extraction_sheet_settled(context) {
                return Ok(None);
            }
            let summary = crate::extract_into::report_apple_double(report)
                .ok_or("the extraction report has no AppleDouble members")?;
            let metadata = report
                .metadata
                .as_ref()
                .ok_or("the report has no restored metadata counts")?;
            return Ok(Some(ReadyScene::AppleDoubleReport(
                ReadyAppleDoubleReport {
                    files_written: report.files_written,
                    modification_times_restored: metadata.modification_times_restored,
                    permissions_restored: metadata.permissions_restored,
                    members: report.apple_double.len(),
                    summary,
                },
            )));
        }
        if !self.extraction.open {
            let destination = saved_copy
                .with_file_name(STORAGE_FOLDER)
                .join(EXTRACTION_FOLDER);
            self.review_extraction_parent(ExtractionScope::All, destination, false);
            self.start_extraction(context);
            // The final confirmation, which writes the files, comes from
            // the verified native button after the review is captured.
            self.answer_extraction_metadata(NativeAlertAnswer::Action(1), context);
            return Ok(None);
        }
        Ok(self
            .capture_extraction_metadata_alert()
            .map(|alert| ReadyScene::AppleDoubleReview(alert.into())))
    }

    fn open_storage_fixture(
        &mut self,
        fixture: &Path,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if self.capture_open_failure_requested || self.has_unsaved_changes() {
            return Err(format!(
                "{} did not replace the clean capture document: {}",
                crate::archive_label(fixture),
                self.error.as_deref().unwrap_or(&self.status)
            ));
        }
        self.capture_open_failure_requested = true;
        self.open(fixture.to_path_buf(), context);
        Ok(None)
    }
}
