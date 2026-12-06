//! Scenes 107 and 108: the alerts that ask before a decoder takes more
//! memory than is available (#579). The capture sets the memory available
//! through the core's capture-only source, so the alerts show whatever the
//! machine has, and each scene's observer cancels, so nothing is decoded.

use std::path::{Path, PathBuf};

use arcforge_core::archive::memory::capture_memory;

use super::{ArchiveWorkspace, ReadyScene, Scene, WorkspaceCommand, storage};

/// A Zstandard frame with a 512 MiB window and no content size, as a
/// program writing from a pipe leaves it, holding one short line. The
/// harness writes it into the storage scenes' folder, so the Files rows of
/// scene 79 stay the same.
pub(super) const MEMORY_FIXTURE: &str = "Long Window.zst";
/// What the capture says is available when the alerts should ask: less
/// than the frame's decoder takes, and less than ArcForge takes unasked.
const SCARCE_MEMORY: u64 = 64 * 1024 * 1024;
/// What it says is available while scene 108 opens the file, so the open
/// passes on any machine.
const PLENTY_MEMORY: u64 = 64 * 1024 * 1024 * 1024;

/// What scenes 107 and 108 asked, for the scenes after them.
#[derive(Default)]
pub(crate) struct MemoryCapture {
    open_requested: bool,
    test_requested: bool,
    /// Scene 108's alert is on screen until the observer cancels it.
    asked: bool,
}

/// Scene 108: the memory alert, as the shell was asked to present it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyMemoryAlert {
    pub archive_name: String,
    pub snapshot_id: String,
    pub question: String,
    pub detail: String,
    /// The buttons before Cancel, which the shell adds.
    pub actions: Vec<String>,
    /// "question", "warning" or "error": the icon the platform may show.
    pub kind: &'static str,
    /// The label of the last button.
    pub dismiss: &'static str,
    pub status: String,
    pub error: Option<String>,
}

fn fixture(saved_copy: &Path) -> PathBuf {
    saved_copy
        .with_file_name(storage::STORAGE_FOLDER)
        .join(MEMORY_FIXTURE)
}

impl ArchiveWorkspace {
    /// Scene 107: from the empty window, the frame is opened with less
    /// memory available than its decoder takes. The open-failure alert
    /// names the amount and offers Open Anyway.
    pub(super) fn prepare_memory_open_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        capture_memory::set(Some(SCARCE_MEMORY));
        self.prepare_open_failure_capture(context, &fixture(saved_copy))
    }

    /// Scene 108: the frame opens in place of scene 65's scanned archive
    /// with plenty of memory available; then Test Archive runs with less.
    /// The test stops before decoding, and the memory alert asks whether
    /// it may take the amount.
    pub(super) fn prepare_memory_alert_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.open_failure.is_some() {
            return Ok(None);
        }
        let fixture = fixture(saved_copy);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            if self.capture_memory.open_requested {
                return Err(format!(
                    "{MEMORY_FIXTURE} did not open: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            if self.has_unsaved_changes() {
                return Err(format!("{MEMORY_FIXTURE} must replace a clean document"));
            }
            self.capture_memory.open_requested = true;
            capture_memory::set(Some(PLENTY_MEMORY));
            self.open(fixture, context);
            return Ok(None);
        };
        if !self.capture_memory.test_requested {
            if !self.toolbar_state().can_test {
                return Err(format!("{MEMORY_FIXTURE} cannot be tested"));
            }
            self.capture_memory.test_requested = true;
            capture_memory::set(Some(SCARCE_MEMORY));
            self.dispatch_command(WorkspaceCommand::TestArchive, context);
            return Ok(None);
        }
        if !self.memory_prompt_on_screen() {
            return Err(format!(
                "testing {MEMORY_FIXTURE} asked nothing: {}",
                self.error.as_deref().unwrap_or(&self.status)
            ));
        }
        // The alert is presented on the next service of the native
        // dialogs.
        let Some(alert) = self.capture_memory_alert() else {
            return Ok(None);
        };
        self.capture_memory.asked = true;
        Ok(Some(ReadyScene::MemoryAlert(ReadyMemoryAlert {
            archive_name: crate::archive_label(&fixture),
            snapshot_id: document.snapshot.id.clone(),
            question: alert.question,
            detail: alert.detail,
            actions: alert
                .actions
                .iter()
                .map(|action| action.label.to_string())
                .collect(),
            kind: super::alert_kind(alert.kind),
            dismiss: alert.dismiss.label(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    /// Before any other scene: wait for scene 108's alert to close and
    /// check that Cancel decoded and wrote nothing, then let the platform
    /// measure memory again. `Ok(false)` waits.
    pub(super) fn capture_memory_closed(&mut self, scene: Scene) -> Result<bool, String> {
        if matches!(scene, Scene::MemoryOpenAlert | Scene::MemoryAlert) {
            return Ok(true);
        }
        if self.capture_memory.asked {
            if self.memory_prompt_on_screen() || self.current.is_some() {
                return Ok(false);
            }
            let Some(document) = &self.document else {
                return Err(format!(
                    "{}: Cancel closed {MEMORY_FIXTURE}",
                    Scene::MemoryAlert.name()
                ));
            };
            if !self
                .status
                .starts_with("Nothing was written: decoding needs ")
                || document.agreed_memory().is_some()
            {
                return Err(format!(
                    "{}: Cancel left the workspace with “{}”",
                    Scene::MemoryAlert.name(),
                    self.status
                ));
            }
            self.capture_memory.asked = false;
        }
        capture_memory::set(None);
        Ok(true)
    }
}
