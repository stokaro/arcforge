//! Scene 106 holds a real open while the worker indexes a large ZIP.

use std::path::Path;

use super::{ArchiveWorkspace, ReadyScene};

const PREPARATION_FIXTURE: &str = "Large listing.zip";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyPreparation {
    pub archive_name: String,
    pub status: String,
    pub prepared: u64,
    pub total: u64,
    pub first_visible_row: String,
}

impl ArchiveWorkspace {
    pub(super) fn prepare_list_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        let Some(hold) = self.capture_preparation_hold.clone() else {
            if self.current.is_some() {
                return Ok(None);
            }
            if self.has_unsaved_changes() {
                return Err(format!(
                    "{PREPARATION_FIXTURE} must replace a clean document"
                ));
            }
            // Scene 106 exercises partial rows in an empty window. Opening
            // over a Mac document keeps that document visible until success.
            #[cfg(target_os = "macos")]
            if self.document.is_some() {
                self.dispatch_command(crate::WorkspaceCommand::CloseArchive, context);
                return Ok(None);
            }
            let fixture = saved_copy.with_file_name(PREPARATION_FIXTURE);
            self.capture_preparation_hold = Some(crate::jobs::open_hold::arm_preparation(&fixture));
            self.open(fixture, context);
            return Ok(None);
        };
        if self.current.is_none() || self.document.is_some() || self.error.is_some() {
            return Err(format!(
                "{PREPARATION_FIXTURE} did not stay in preparation: {}",
                self.error.as_deref().unwrap_or(&self.status)
            ));
        }
        let Some(sample) = hold.held() else {
            return Ok(None);
        };
        let Some(first_visible_row) = self.capture_preparation_first_row.clone() else {
            return Ok(None);
        };
        if self.status != crate::open_progress_status(&sample) {
            return Ok(None);
        }
        let total = sample
            .total_entries
            .ok_or("preparation has no entry total")?;
        Ok(Some(ReadyScene::ListPreparation(ReadyPreparation {
            archive_name: PREPARATION_FIXTURE.into(),
            status: self.status.clone(),
            prepared: sample.entries,
            total,
            first_visible_row,
        })))
    }

    pub(super) fn cancel_preparation_hold(&mut self) {
        if let Some(hold) = self.capture_preparation_hold.take() {
            self.cancel_worker();
            hold.release();
        }
    }
}
