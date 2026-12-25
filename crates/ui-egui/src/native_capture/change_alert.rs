//! The alert before the first save over the archive of an app (#1039).

use std::path::Path;

use super::super::edits::EditAction;
use super::storage::STORAGE_FOLDER;
use super::{ReadyInputAlert, ReadyScene, Scene};
use crate::{ArchiveWorkspace, WorkspaceCommand};

/// The harness puts the archive in a folder of its own, so that it can see
/// that a canceled save leaves nothing beside it.
const FOLDER: &str = "Archive of an app";
const FIXTURE: &str = "app.asar";
const REMOVED: &str = "main.js";
const CANCELED_STATUS: &str = "Save canceled. Your changes are still staged.";

/// Scene 164: the native alert in front of the changed archive.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyChangeAlert {
    pub snapshot_id: String,
    pub archive_name: String,
    /// The file that is deleted, but not on disk.
    pub staged_deletion: &'static str,
    pub alert: ReadyInputAlert,
}

impl ArchiveWorkspace {
    pub(crate) fn prepare_change_alert_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        let name = Scene::AppArchiveChange.name();
        if self.current.is_some() || self.transition.is_some() {
            return Ok(None);
        }
        let fixture = saved_copy
            .with_file_name(STORAGE_FOLDER)
            .join(FOLDER)
            .join(FIXTURE);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            return self.open_storage_fixture(&fixture, context);
        };
        self.capture_open_failure_requested = false;
        // Until this archive is open, the window has the message of the scene
        // before.
        if let Some(error) = &self.error {
            return Err(format!("{name}: {error}"));
        }
        if self.pending_change.is_some() {
            return Ok(self.capture_change_alert().map(|alert| {
                ReadyScene::ChangeAlert(ReadyChangeAlert {
                    snapshot_id: document.snapshot.id.clone(),
                    archive_name: crate::archive_label(&fixture),
                    staged_deletion: REMOVED,
                    alert: alert.into(),
                })
            }));
        }
        if self.has_staged_edits() {
            self.dispatch_command(WorkspaceCommand::Save, context);
            if self.pending_change.is_none() {
                return Err(format!("{name}: Save did not ask: {}", self.status));
            }
            return Ok(None);
        }
        let removed = document
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == REMOVED)
            .ok_or_else(|| format!("{name}: {FIXTURE} lacks {REMOVED}"))?;
        self.edit(
            EditAction::Delete {
                ids: [removed.id].into(),
                folders: Default::default(),
                staged: Default::default(),
            },
            context,
        );
        Ok(None)
    }

    /// The scene after it starts here: the observer chose Cancel, so the
    /// change must still be staged. Undo takes it back, and the archive is
    /// clean for the next one. Returns whether that is still going on.
    pub(crate) fn leave_change_alert_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<bool, String> {
        let name = Scene::AppArchiveChange.name();
        let folder = saved_copy.with_file_name(STORAGE_FOLDER).join(FOLDER);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == folder.join(FIXTURE))
        else {
            return Ok(false);
        };
        if self.pending_change.is_some() || self.current.is_some() {
            return Ok(true);
        }
        if self.has_staged_edits() {
            if self.status != CANCELED_STATUS || self.error.is_some() {
                return Err(format!(
                    "{name}: Cancel did not cancel the save: {} {:?}",
                    self.status, self.error
                ));
            }
            self.dispatch_command(WorkspaceCommand::Undo, context);
            return Ok(true);
        }
        if !document
            .snapshot
            .entries
            .iter()
            .any(|entry| entry.name.display == REMOVED)
        {
            return Err(format!("{name}: {REMOVED} was deleted after Cancel"));
        }
        Ok(false)
    }
}
