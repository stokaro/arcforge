//! The report of an export of messages from a damaged Outlook file (#1043).

use std::path::Path;
use std::sync::Arc;

use arcforge_core::archive::{CancellationToken, ExtractionStatus};

use super::storage::STORAGE_FOLDER;
use super::{ReadyInputAlert, ReadyScene, Scene};
use crate::{ArchiveWorkspace, message_export};

/// The harness damages one attachment in it.
const FIXTURE: &str = "Field mail.pst";
const FOLDER: &str = "Exported mail";

/// Scene 165: the native report in front of the list of messages.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyMessageExport {
    pub snapshot_id: String,
    pub archive_name: String,
    pub files_written: u64,
    pub status: String,
    pub alert: ReadyInputAlert,
}

impl ArchiveWorkspace {
    pub(crate) fn prepare_message_export_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        let name = Scene::MessageExportReport.name();
        if let Some(error) = &self.error {
            return Err(format!("{name}: {error}"));
        }
        if self.current.is_some() || self.transition.is_some() {
            return Ok(None);
        }
        let folder = saved_copy.with_file_name(STORAGE_FOLDER);
        let fixture = folder.join(FIXTURE);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            return self.open_storage_fixture(&fixture, context);
        };
        self.capture_open_failure_requested = false;
        if !self.message_export.asked() {
            // The panel for the folder is another window, so the scene
            // answers it before it is shown.
            let inbox = [String::from("Inbox/")].into();
            let selected = std::collections::BTreeSet::new();
            let cancel = CancellationToken::new();
            let files = message_export::prepare(&document, selected, inbox, &cancel)
                .map_err(|error| format!("{name}: {error}"))?;
            self.selected_folders.insert("Inbox/".into());
            self.message_export.prepare(document, Arc::clone(&files));
            self.message_destination_picked(Some(folder.join(FOLDER)), context);
            return Ok(None);
        }
        let Some(report) = self.message_export.shown_report() else {
            return Ok(None);
        };
        if report.status != ExtractionStatus::Completed || report.error.is_some() {
            return Err(format!("{name}: the export failed: {:?}", report.error));
        }
        Ok(Some(ReadyScene::MessageExport(ReadyMessageExport {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: crate::archive_label(&fixture),
            files_written: report.files.len() as u64,
            status: self.status.clone(),
            alert: self.incomplete_alert(report).into(),
        })))
    }

    /// The alert about the export, while it is on screen.
    pub(super) fn capture_message_export_alert(&self) -> Option<crate::NativeAlert> {
        let report = self.message_export.shown_report()?;
        Some(self.incomplete_alert(report))
    }
}
