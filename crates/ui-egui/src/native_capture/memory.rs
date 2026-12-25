//! Opening, testing and extracting when a decoder asks before taking more
//! memory than is available (#579). The capture sets the memory available
//! through the core's capture-only source, so the alerts show whatever the
//! machine has. After each native answer the next scene verifies its result.

use std::path::{Path, PathBuf};

use arcforge_core::archive::{EntryVerdict, memory::capture_memory};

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
    open_requested: Option<PathBuf>,
    extraction: Option<Scene>,
    test_requested: bool,
    close_approved_open: bool,
    /// These scenes set the memory available, which is one value for the
    /// process. A capture that did not leaves the value to its owner.
    source_set: bool,
}

/// The memory alert, as the shell was asked to present it.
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

/// The document after the observer approves its memory request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyMemoryResult {
    pub archive_name: String,
    pub snapshot_id: String,
    pub agreed_memory: u64,
    pub entry_count: usize,
    pub verified_bytes: Option<u64>,
    pub status: String,
}

fn fixture(saved_copy: &Path) -> PathBuf {
    saved_copy
        .with_file_name(storage::STORAGE_FOLDER)
        .join(MEMORY_FIXTURE)
}

fn extraction_fixture(saved_copy: &Path) -> PathBuf {
    fixture(saved_copy)
        .with_file_name("Memory replay")
        .join(MEMORY_FIXTURE)
}

impl ArchiveWorkspace {
    pub(crate) fn set_capture_memory(&mut self, bytes: u64) {
        self.capture_memory.source_set = true;
        capture_memory::set(Some(bytes));
    }

    /// The machine's own memory again, after the scenes that set another.
    pub(super) fn reset_capture_memory(&mut self) {
        if std::mem::take(&mut self.capture_memory.source_set) {
            capture_memory::set(None);
        }
    }

    /// Scene 107: from the empty window, the frame is opened with less
    /// memory available than its decoder takes. The open-failure alert
    /// names the amount and offers Open Anyway.
    pub(super) fn prepare_memory_open_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        self.set_capture_memory(SCARCE_MEMORY);
        self.prepare_open_failure_capture(context, &fixture(saved_copy))
    }

    /// Open with plenty available and then test or extract with less.
    /// An independent path keeps the earlier test's approval out of the
    /// extraction, even though the two frames have identical bytes.
    pub(super) fn prepare_memory_alert_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.open_failure.is_some() || self.test_alert_on_screen() {
            return Ok(None);
        }
        let extracting = scene != Scene::MemoryAlert;
        let fixture = if extracting {
            extraction_fixture(saved_copy)
        } else {
            fixture(saved_copy)
        };
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            if self.capture_memory.open_requested.as_ref() == Some(&fixture) {
                return Err(format!(
                    "{MEMORY_FIXTURE} did not open: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            if self.has_unsaved_changes() {
                return Err(format!("{MEMORY_FIXTURE} must replace a clean document"));
            }
            self.capture_memory.open_requested = Some(fixture.clone());
            self.set_capture_memory(PLENTY_MEMORY);
            self.open(fixture, context);
            return Ok(None);
        };
        if extracting {
            if document.agreed_memory().is_some() {
                return Err("the new extraction inherited memory consent".into());
            }
            if self.capture_memory.extraction != Some(scene) {
                if self.memory_prompt_on_screen() || self.extraction.open {
                    return Ok(None);
                }
                let parent = fixture.parent().ok_or("missing extraction folder")?;
                self.capture_memory.extraction = Some(scene);
                self.set_capture_memory(SCARCE_MEMORY);
                self.review_extraction_parent(
                    crate::ExtractionScope::All,
                    parent.to_path_buf(),
                    false,
                );
                self.start_extraction(context);
                self.answer_extraction_metadata(crate::NativeAlertAnswer::Action(0), context);
                return Ok(None);
            }
        } else if !self.capture_memory.test_requested {
            if !self.toolbar_state().can_test {
                return Err(format!("{MEMORY_FIXTURE} cannot be tested"));
            }
            self.capture_memory.test_requested = true;
            self.set_capture_memory(SCARCE_MEMORY);
            self.dispatch_command(WorkspaceCommand::TestArchive, context);
            return Ok(None);
        }
        if !self.memory_prompt_on_screen() {
            if self.operations.test_of(&document).is_some() || self.extraction.job.is_some() {
                return Ok(None);
            }
            return Err(format!(
                "the operation on {MEMORY_FIXTURE} asked nothing: {}",
                self.error.as_deref().unwrap_or(&self.status)
            ));
        }
        // The alert is presented on the next service of the native
        // dialogs.
        let Some(alert) = self.capture_memory_alert() else {
            return Ok(None);
        };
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

    /// The harness reads the output independently before dismissing Done.
    pub(super) fn prepare_memory_extracted_capture(
        &self,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        use crate::ExtractionState;
        use arcforge_core::archive::ExtractionStatus;

        if self.memory_prompt_on_screen() || self.extraction.job.is_some() {
            return Ok(None);
        }
        let document = self
            .document
            .as_ref()
            .filter(|doc| doc.snapshot.path() == extraction_fixture(saved_copy))
            .ok_or("memory extraction changed documents")?;
        let agreed_memory = document
            .agreed_memory()
            .ok_or("missing extraction consent")?;
        let ExtractionState::Finished(Ok(report)) = &self.extraction.state else {
            return Err(format!("memory extraction has no report: {}", self.status));
        };
        if report.status != ExtractionStatus::Completed
            || report.files_written != 1
            || !report.skipped.is_empty()
            || report.error.is_some()
            || self.error.is_some()
        {
            return Err(format!(
                "memory extraction did not complete: {}",
                self.status
            ));
        }
        Ok(self
            .capture_extraction_report_alert()
            .map(|alert| ReadyScene::MemoryExtraction {
                snapshot_id: document.snapshot.id.clone(),
                agreed_memory,
                bytes_written: report.bytes_written,
                alert: alert.into(),
            }))
    }

    /// Wait for the approved open or test and require its real result.
    pub(super) fn prepare_memory_result_capture(
        &mut self,
        scene: Scene,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.open_failure.is_some() || self.memory_prompt_on_screen() {
            return Ok(None);
        }
        let fixture = fixture(saved_copy);
        let document = self
            .document
            .as_ref()
            .filter(|document| document.snapshot.path() == fixture)
            .ok_or_else(|| format!("{MEMORY_FIXTURE} did not open: {}", self.status))?;
        let verified_bytes = if scene == Scene::MemoryTestCompleted {
            if self.operations.test_of(document).is_some() {
                return Ok(None);
            }
            let [entry] = document.snapshot.entries.as_slice() else {
                return Err(format!("{MEMORY_FIXTURE} must contain one entry"));
            };
            let Some(EntryVerdict::Verified { bytes }) = self.test_verdict(entry.id) else {
                return Err(format!(
                    "{MEMORY_FIXTURE} was not verified: {}",
                    self.status
                ));
            };
            if cfg!(target_os = "macos") {
                let alert = self
                    .test_alert()
                    .ok_or("Test Archive did not present its success sheet")?;
                if !self.test_alert_on_screen() {
                    return Ok(None);
                }
                if alert.question != format!("The entry in “{MEMORY_FIXTURE}” is intact.")
                    || alert.detail
                        != "ArcForge verified the entries using the archive's integrity checks."
                    || !alert.actions.is_empty()
                    || alert.dismiss.label() != "OK"
                {
                    return Err(format!(
                        "unexpected Test Archive success sheet: {} {}",
                        alert.question, alert.detail
                    ));
                }
            }
            Some(*bytes)
        } else {
            None
        };
        let agreed_memory = document
            .agreed_memory()
            .ok_or_else(|| format!("{MEMORY_FIXTURE} completed without memory consent"))?;
        if self.error.is_some() {
            return Err(format!("{MEMORY_FIXTURE} left an error: {}", self.status));
        }
        self.capture_memory.close_approved_open = scene == Scene::MemoryOpened;
        Ok(Some(ReadyScene::MemoryResult(ReadyMemoryResult {
            archive_name: crate::archive_label(&fixture),
            snapshot_id: document.snapshot.id.clone(),
            agreed_memory,
            entry_count: document.snapshot.entries.len(),
            verified_bytes,
            status: self.status.clone(),
        })))
    }

    /// The open-failure scene after 128 needs an empty window again. The
    /// test in scene 108 then opens a fresh document without that agreement.
    pub(super) fn capture_memory_closed(&mut self, scene: Scene, context: &egui::Context) -> bool {
        if matches!(
            scene,
            Scene::MemoryOpenAlert
                | Scene::MemoryOpened
                | Scene::MemoryAlert
                | Scene::MemoryTestCompleted
                | Scene::MemoryExtractCancel
                | Scene::MemoryExtractAlert
                | Scene::MemoryExtracted
        ) {
            return true;
        }
        self.reset_capture_memory();
        if std::mem::take(&mut self.capture_memory.close_approved_open) {
            self.dispatch_command(WorkspaceCommand::CloseArchive, context);
            return false;
        }
        true
    }
}
