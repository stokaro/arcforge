//! The report of an extraction that left out files it could not read
//! (#1035).

use std::path::Path;

use arcforge_core::archive::ExtractionStatus;

use super::storage::STORAGE_FOLDER;
use super::{ReadyInputAlert, ReadyScene, Scene};
use crate::{ArchiveWorkspace, ExtractionScope, ExtractionState, NativeAlertAnswer};

/// The harness leaves out the second numbered file of the VPK.
const FOLDER: &str = "Missing VPK file";
const FIXTURE: &str = "Field kit_dir.vpk";

/// Scene 163: the native report in front of the archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyUnreadReport {
    pub snapshot_id: String,
    pub archive_name: String,
    pub files_written: u64,
    pub unread: u64,
    pub status: String,
    pub alert: ReadyInputAlert,
}

impl ArchiveWorkspace {
    pub(crate) fn prepare_unread_report_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        let name = Scene::ExtractUnreadReport.name();
        // Once the report is there, the bar has its warnings.
        if let Some(error) = &self.error
            && !self.extraction.open
        {
            return Err(format!("{name}: {error}"));
        }
        if self.current.is_some() || self.transition.is_some() {
            return Ok(None);
        }
        let folder = saved_copy.with_file_name(STORAGE_FOLDER).join(FOLDER);
        let fixture = folder.join(FIXTURE);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            return self.open_storage_fixture(&fixture, context);
        };
        self.capture_open_failure_requested = false;
        if !self.extraction.open {
            self.review_extraction_parent(ExtractionScope::All, folder, false);
            self.start_extraction(context);
            self.answer_extraction_metadata(NativeAlertAnswer::Action(0), context);
            if !self.extraction_active() {
                return Err(format!("{name}: the extraction did not start"));
            }
            return Ok(None);
        }
        let report = match &self.extraction.state {
            ExtractionState::Finished(Ok(report)) => report,
            ExtractionState::Editing | ExtractionState::Running { .. } => return Ok(None),
            _ => return Err(format!("{name}: the extraction has no report")),
        };
        if report.status != ExtractionStatus::Completed || report.error.is_some() {
            return Err(format!("{name}: the extraction failed: {:?}", report.error));
        }
        Ok(self.capture_extraction_report_alert().map(|alert| {
            ReadyScene::UnreadReport(ReadyUnreadReport {
                snapshot_id: document.snapshot.id.clone(),
                archive_name: crate::archive_label(&fixture),
                files_written: report.files_written,
                unread: report.unread(),
                status: self.status.clone(),
                alert: alert.into(),
            })
        }))
    }
}
