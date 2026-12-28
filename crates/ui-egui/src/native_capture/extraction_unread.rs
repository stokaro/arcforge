//! The report of an extraction that left out files it could not read
//! (#1035, #1062), met the end of the archive too early (#1066), or
//! guessed the encoding of an entry name (#1156).

use std::path::Path;

use arcforge_core::archive::ExtractionStatus;

use super::storage::STORAGE_FOLDER;
use super::{ReadyInputAlert, ReadyScene, Scene};
use crate::{ArchiveWorkspace, ExtractionScope, ExtractionState, NativeAlertAnswer};

/// The harness leaves out the second numbered file of the VPK.
const MISSING: (&str, &str) = ("Missing VPK file", "Field kit_dir.vpk");
/// The harness damages the second file of the ARJ and cuts off the third.
const DAMAGED: (&str, &str) = ("Damaged archive", "Field notes.arj");

/// The first entry in this ZIP has no encoding flag or Unix origin.
const GUESSED: (&str, &str) = ("Legacy names", "Postcards.zip");

/// Scenes 163, 168 and 191: the native report in front of the archive.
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
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        let name = scene.name();
        let (folder, fixture) = match scene {
            Scene::ExtractDamagedReport => DAMAGED,
            Scene::ExtractGuessedName => GUESSED,
            _ => MISSING,
        };
        // The bar can have the warnings of the scene before, those of this
        // archive, or those of the report.
        if self.current.is_some() || self.transition.is_some() {
            return Ok(None);
        }
        let folder = saved_copy.with_file_name(STORAGE_FOLDER).join(folder);
        let fixture = folder.join(fixture);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            return self.open_storage_fixture(&fixture, context);
        };
        self.capture_open_failure_requested = false;
        if !self.extraction.open {
            if !self.starts_capture_extraction(scene) {
                return Ok(None);
            }
            self.review_extraction_parent(ExtractionScope::All, folder, false);
            self.start_extraction(context);
            self.answer_extraction_metadata(NativeAlertAnswer::Action(0), context);
            if !self.extraction_active() {
                let reason = self.error.as_deref().unwrap_or(&self.status);
                return Err(format!("{name}: the extraction did not start: {reason}"));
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
