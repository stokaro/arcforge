use std::path::Path;

use super::{
    ADD_INPUT, ArchiveWorkspace, DEMO_FIXTURE, Decision, NativePickerPurpose, ReadyNewArchive,
    ReadyScene, SAVE_REVIEW_RENAMED_ENTRY, Scene, Transition, WorkspaceCommand,
};

const OCCUPIED_DESTINATION: &str = "Occupied.zip";
const CREATED_ARCHIVE: &str = "Meeting Pack.zip";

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
        if !matches!(
            scene,
            Scene::NewArchiveDestination | Scene::NewArchiveError | Scene::NewArchiveCreated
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
        })))
    }
}
