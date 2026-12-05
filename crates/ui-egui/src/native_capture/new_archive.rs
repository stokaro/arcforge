use std::path::Path;

use super::{
    ADD_INPUT, ArchiveWorkspace, DEMO_FIXTURE, Decision, NativePickerPurpose, ReadyNewArchive,
    ReadyScene, ReadyStream, SAVE_REVIEW_RENAMED_ENTRY, Scene, Transition, WorkspaceCommand,
};

const OCCUPIED_DESTINATION: &str = "Occupied.zip";
const CREATED_ARCHIVE: &str = "Meeting Pack.zip";
/// The stream the observer's choices produce: XZ at level 0.
pub(super) const CREATED_STREAM: &str = "Agenda.txt.xz";
const STREAM_SETTINGS: &str = "XZ level 0 · One file, without a ZIP";
/// The folder the harness writes for the RAR walkthrough.
pub(super) const RAR_INPUT: &str = "Station Log";
/// The settings the observer's Solid choice produces after the capture
/// chose RAR 4 and Normal.
const RAR_SETTINGS: &str = "RAR 4 · Normal · Solid · RAR archive";

impl ArchiveWorkspace {
    /// Hold the requested destination until the observer has recorded the
    /// preceding native review. Both attempts use the ordinary ZIP worker.
    pub fn capture_creation_destination(
        &mut self,
        scene: Scene,
        preparing: bool,
        saved_copy: &Path,
        context: &egui::Context,
    ) -> bool {
        // The stream walkthrough starts at the format step; the review and
        // the compression step it passes through are scenes 55 and 56.
        if scene == Scene::NewStreamFormat && preparing && self.capture_open_stream_formats(context)
        {
            return true;
        }
        // The RAR walkthrough starts at the solid question; the review and
        // the compression step it passes through look as in scenes 55 and 56.
        if scene == Scene::NewRarSolid && preparing && self.capture_open_rar_solid(context) {
            return true;
        }
        // The recovery walkthrough passes the same steps to its own.
        if matches!(
            scene,
            Scene::NewRarRecoveryRecord | Scene::NewRarRecoveryVolumes | Scene::RebuildVolumesCheck
        ) && preparing
            && self.capture_open_rar_recovery(context)
        {
            return true;
        }
        // Once scene 89 or 90 is recorded, the review its cancel returns to
        // waits for the next scene's walk.
        if matches!(
            scene,
            Scene::NewRarRecoveryRecord | Scene::NewRarRecoveryVolumes
        ) && !preparing
            && self.capture_holds_rar_review()
        {
            return false;
        }
        if !matches!(
            scene,
            Scene::NewArchiveDestination
                | Scene::NewArchiveError
                | Scene::NewArchiveCreated
                | Scene::NewStreamReview
                | Scene::NewStreamCreated
        ) || self.native_picker_request
            != Some(NativePickerPurpose::CreateDestination { separate: false })
            || self.native_picker.is_some()
            || self.current.is_some()
        {
            return true;
        }
        let file = match scene {
            _ if !preparing => return false,
            Scene::NewArchiveError => OCCUPIED_DESTINATION,
            Scene::NewArchiveCreated => CREATED_ARCHIVE,
            Scene::NewStreamCreated => CREATED_STREAM,
            _ => return false,
        };
        self.native_picker_request = None;
        self.creation_destination_picked(Some(saved_copy.with_file_name(file)), context);
        true
    }

    pub(super) fn prepare_new_archive_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.native_picker_pending() {
            return Ok(None);
        }
        let Some(document) = self.document.as_ref() else {
            return Err("New Archive capture lost the prior workspace".into());
        };
        let created = scene == Scene::NewArchiveCreated;
        let dirty = self.has_unsaved_changes();
        let (alert, staged_path) = if created {
            if self.new_archive.is_some() {
                return Ok(None);
            }
            if document.snapshot.path() != saved_copy.with_file_name(CREATED_ARCHIVE)
                || dirty
                || document.snapshot.entries.len() != 1
                || document.snapshot.entries[0].name.display != ADD_INPUT
                || self.error.is_some()
                || !self.status.starts_with("Created Meeting Pack.zip")
            {
                return Err("New Archive did not open a newly verified clean ZIP".into());
            }
            if self.capture_row_center(ADD_INPUT).is_none() {
                return Ok(None);
            }
            (None, None)
        } else {
            if document.snapshot.path() != saved_copy.with_file_name(DEMO_FIXTURE) || !dirty {
                return Err(
                    "New Archive did not keep the prior archive and its staged edits".into(),
                );
            }
            let changes = document.edits.changes();
            let staged_path =
                if cfg!(target_os = "macos") {
                    let original = document
                        .source
                        .entries
                        .iter()
                        .find(|entry| entry.name.display == "README.txt");
                    if changes.renamed.len() != 1
                        || !original
                            .and_then(|entry| changes.renamed.get(&entry.id))
                            .is_some_and(|name| name.as_ref() == SAVE_REVIEW_RENAMED_ENTRY)
                    {
                        return Err("New Archive lost the exact staged rename".into());
                    }
                    SAVE_REVIEW_RENAMED_ENTRY
                } else {
                    if changes.files.added.len() != 1
                        || !changes.files.added.get(ADD_INPUT).is_some_and(|input| {
                            input.source == saved_copy.with_file_name(ADD_INPUT)
                        })
                    {
                        return Err("New Archive lost the exact staged disk input".into());
                    }
                    ADD_INPUT
                };
            if scene == Scene::NewArchiveReview && self.new_archive.is_none() {
                self.dispatch_command(WorkspaceCommand::NewArchive, context);
                if self.transition.as_ref().is_some_and(|pending| {
                    pending.transition == Transition::NewArchive && pending.prompt().is_some()
                }) {
                    self.answer_transition(Decision::Proceed, context);
                }
                if self.new_archive.is_none() {
                    return Err("the New Archive command did not start the wizard".into());
                }
                self.capture_plan_creation(saved_copy.with_file_name(ADD_INPUT), context);
                return Ok(None);
            }
            let Some(alert) = self.capture_creation_alert() else {
                return Ok(None);
            };
            let expected = match scene {
                Scene::NewArchiveCompression => alert.question == "Compression Method",
                Scene::NewArchiveCompatibility => alert.question == "ZIP Compatibility",
                Scene::NewArchiveReview => {
                    alert.question == "Review New ZIP Archive" && alert.detail.contains("Deflate")
                }
                Scene::NewArchiveDestination => {
                    alert.question == "Review New ZIP Archive"
                        && alert.detail.contains("Store · ZIP64 when needed")
                        && self.error.is_none()
                }
                Scene::NewArchiveError => {
                    alert.question == "Review New ZIP Archive"
                        && alert.detail.contains("Store · ZIP64 when needed")
                        && self.error.as_ref().is_some_and(|error| {
                            error.starts_with("destination already exists:")
                                && error.ends_with(OCCUPIED_DESTINATION)
                                && alert.detail.contains(error)
                        })
                }
                _ => unreachable!("only New Archive scenes prepare this capture"),
            };
            if !expected {
                return Ok(None);
            }
            (Some(alert.into()), Some(staged_path))
        };
        Ok(Some(ReadyScene::NewArchive(ReadyNewArchive {
            archive_name: super::super::archive_label(document.snapshot.path()),
            snapshot_id: document.snapshot.id.clone(),
            document_dirty: dirty,
            staged_path,
            alert,
            error: self.error.clone(),
            status: self.status.clone(),
            stream: None,
        })))
    }

    /// From the clean ZIP scene 60 created: plan the same Agenda.txt, choose
    /// XZ and level 0 in the native dialogs, and open the verified stream.
    pub(super) fn prepare_new_stream_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.native_picker_pending() {
            return Ok(None);
        }
        let Some(document) = self.document.clone() else {
            return Err("the stream capture has no open document".into());
        };
        let created = scene == Scene::NewStreamCreated;
        let expected = saved_copy.with_file_name(if created && self.new_archive.is_none() {
            CREATED_STREAM
        } else {
            CREATED_ARCHIVE
        });
        if document.snapshot.path() != expected || self.has_unsaved_changes() {
            return Err(format!(
                "the stream capture expected a clean {}",
                super::super::archive_label(&expected)
            ));
        }
        if let Some(error) = &self.error {
            return Err(format!("the stream capture failed: {error}"));
        }
        let mut stream = None;
        let alert = if created {
            if self.new_archive.is_some() {
                return Ok(None);
            }
            if document.snapshot.entries.len() != 1
                || document.snapshot.entries[0].name.display != ADD_INPUT
                || !self.status.starts_with("Created Agenda.txt.xz · 1 entry")
            {
                return Err("New Archive did not open the verified Agenda.txt.xz".into());
            }
            if !self.show_inspector {
                self.show_inspector = true;
                return Ok(None);
            }
            if self.inspector_tab != 1 {
                self.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), context);
                return Ok(None);
            }
            if self.capture_row_center(ADD_INPUT).is_none() {
                return Ok(None);
            }
            let capabilities = document.snapshot.capabilities();
            let entry = &document.snapshot.entries[0];
            stream = Some(ReadyStream {
                provider: capabilities.provider.clone(),
                format: capabilities.format.id.clone(),
                entries: document
                    .snapshot
                    .entries
                    .iter()
                    .map(|entry| entry.name.display.clone())
                    .collect(),
                codec: entry.container.codec.clone(),
                size_recorded: entry.container.size.is_some(),
                inspector_tab: self.inspector_tab,
                inspector_visible: self.show_inspector,
                format_details: document
                    .properties
                    .format_details
                    .iter()
                    .map(|detail| format!("{}: {}", detail.label, detail.value))
                    .collect(),
            });
            None
        } else {
            if scene == Scene::NewStreamFormat && self.new_archive.is_none() {
                self.dispatch_command(WorkspaceCommand::NewArchive, context);
                if self.new_archive.is_none() {
                    return Err("the New Archive command did not start the wizard".into());
                }
                self.capture_plan_creation(saved_copy.with_file_name(ADD_INPUT), context);
                return Ok(None);
            }
            let Some(alert) = self.capture_creation_alert() else {
                return Ok(None);
            };
            let shown = match scene {
                Scene::NewStreamFormat => alert.question == "Single-File Format",
                Scene::NewStreamLevel => alert.question == "XZ Level",
                Scene::NewStreamReview => {
                    alert.question == "Review New Compressed File"
                        && alert.detail.contains(STREAM_SETTINGS)
                }
                _ => unreachable!("only stream scenes prepare this capture"),
            };
            if !shown {
                return Ok(None);
            }
            Some(alert.into())
        };
        Ok(Some(ReadyScene::NewArchive(ReadyNewArchive {
            archive_name: super::super::archive_label(document.snapshot.path()),
            snapshot_id: document.snapshot.id.clone(),
            document_dirty: false,
            staged_path: None,
            alert,
            error: self.error.clone(),
            status: self.status.clone(),
            stream,
        })))
    }

    /// From the clean Field Notes.rar of scenes 70 and 71: plan the Station
    /// Log folder and choose RAR 4 at Normal. The observer chooses Solid in
    /// the native question, then cancels the review, so nothing is written.
    pub(crate) fn prepare_new_rar_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.native_picker_pending() {
            return Ok(None);
        }
        let Some(document) = self.document.clone() else {
            return Err("the RAR walkthrough has no open document".into());
        };
        if document.snapshot.path() != saved_copy.with_file_name(super::rar::RAR_FIXTURE)
            || self.has_unsaved_changes()
        {
            return Err(format!(
                "the RAR walkthrough expected a clean {}",
                super::rar::RAR_FIXTURE
            ));
        }
        if let Some(error) = &self.error {
            return Err(format!("the RAR walkthrough failed: {error}"));
        }
        if scene == Scene::NewRarSolid && self.new_archive.is_none() {
            self.dispatch_command(WorkspaceCommand::NewArchive, context);
            if self.new_archive.is_none() {
                return Err("the New Archive command did not start the wizard".into());
            }
            self.capture_plan_creation(saved_copy.with_file_name(RAR_INPUT), context);
            return Ok(None);
        }
        let Some(alert) = self.capture_creation_alert() else {
            return Ok(None);
        };
        let shown = match scene {
            Scene::NewRarSolid => alert.question == "Solid Compression",
            Scene::NewRarReview => {
                alert.question == "Review New RAR Archive" && alert.detail.contains(RAR_SETTINGS)
            }
            _ => unreachable!("only RAR walkthrough scenes prepare this capture"),
        };
        if !shown {
            return Ok(None);
        }
        Ok(Some(ReadyScene::NewArchive(ReadyNewArchive {
            archive_name: super::super::archive_label(document.snapshot.path()),
            snapshot_id: document.snapshot.id.clone(),
            document_dirty: false,
            staged_path: None,
            alert: Some(alert.into()),
            error: self.error.clone(),
            status: self.status.clone(),
            stream: None,
        })))
    }
}
