//! Scenes 89 to 92 (#83): the Recovery Record and Recovery Volumes steps
//! of New Archive for a RAR 5 set, the check of a set that lacks a volume,
//! and the alert after Archive > Repair Archive….

use std::path::Path;

use crate::new_archive::platform_case;

use super::{
    ArchiveWorkspace, NativePickerPurpose, ReadyNewArchive, ReadyScene, Scene, WorkspaceCommand,
    alert_kind,
};

/// The first volume of the RAR 5 set in
/// `tests/fixtures/rar-recovery-volumes.hex`, which the harness writes
/// with its third and fourth volumes and its two recovery volumes
/// (`rev5.part1.rev` and `rev5.part2.rev`) into `VOLUME_FOLDER`, leaving
/// out `MISSING_VOLUME`, so Files in scene 79 still shows one folder row.
const REBUILD_FIXTURE: &str = "rev5.part1.rar";
const MISSING_VOLUME: &str = "rev5.part2.rar";
/// rars's `rar15_40/rar300/with_recovery_rar300.rar` with byte 5000, in
/// its packed data, XORed with 0x55, which the harness writes into
/// `VOLUME_FOLDER`.
const REPAIR_FIXTURE: &str = "Notes.rar";
/// The copy scene 92 writes, the name the save panel suggests.
const REPAIRED_COPY: &str = "Notes repaired.rar";

/// The alert of scene 91 or 92 and what the step left in the folder.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyRecovery {
    /// The set checked or the archive repaired.
    pub file_name: String,
    /// Whether a document is open behind the alert: none for the check,
    /// the damaged RAR for the repair.
    pub archive_open: bool,
    pub question: String,
    pub detail: String,
    /// The buttons besides Cancel or OK, which the shell adds.
    pub actions: Vec<String>,
    pub details: Option<String>,
    /// "question", "warning" or "error": the icon the platform may show.
    pub kind: &'static str,
    /// The label of Cancel or OK.
    pub dismiss: &'static str,
    /// The button Return chooses.
    pub default_button: String,
    /// The files the step wrote into the folder: none for the check, the
    /// repaired copy for the repair.
    pub written: Vec<String>,
    pub status: String,
}

impl ArchiveWorkspace {
    /// Scenes 89 and 90, from the clean TAR of scenes 87 and 88: plan the
    /// Station Log folder; the walk in `capture_creation_destination`
    /// reaches each step before the review is presented.
    pub(super) fn prepare_new_rar_recovery_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.native_picker_pending() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let Some(document) = self.document.clone() else {
            return Err(format!("{} has no open document", scene.name()));
        };
        if document.snapshot.path() != saved_copy.with_file_name(super::rar::TAR_FIXTURE)
            || self.has_unsaved_changes()
        {
            return Err(format!(
                "{} expected the clean {}",
                scene.name(),
                super::rar::TAR_FIXTURE
            ));
        }
        if self.new_archive.is_none() {
            if scene != Scene::NewRarRecoveryRecord
                || self.recovery.capture_started.contains(&scene)
            {
                return Err(format!(
                    "New Archive ended before {}: {}",
                    scene.name(),
                    self.status
                ));
            }
            self.recovery.capture_started.push(scene);
            self.dispatch_command(WorkspaceCommand::NewArchive, context);
            if self.new_archive.is_none() {
                return Err("the New Archive command did not start the wizard".into());
            }
            self.capture_plan_creation(
                saved_copy.with_file_name(super::new_archive::RAR_INPUT),
                context,
            );
            return Ok(None);
        }
        let Some(alert) = self.capture_creation_alert() else {
            return Ok(None);
        };
        let shown = match scene {
            Scene::NewRarRecoveryRecord => alert.question == platform_case("Recovery Record"),
            _ => alert.question == platform_case("Recovery Volumes"),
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
            panel: None,
            options: self.capture_creation_options(),
        })))
    }

    /// Scene 91 closes the TAR and checks the set from its first volume,
    /// as Rebuild Volumes… in the alert about its missing volume does.
    /// Scene 92 opens the damaged RAR, chooses Archive > Repair Archive… and
    /// gives the save panel's suggested name in its folder, without
    /// presenting the panel.
    pub(super) fn prepare_rar_recovery_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        // New Archive and scene 91's alert close first.
        if self.current.is_some()
            || self.new_archive.is_some()
            || self.native_picker_pending()
            || (self.recovery_alert().is_some() && !self.recovery.capture_started.contains(&scene))
        {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let folder = saved_copy.with_file_name(super::VOLUME_FOLDER);
        let repair = scene == Scene::RepairResult;
        let fixture = folder.join(if repair {
            REPAIR_FIXTURE
        } else {
            REBUILD_FIXTURE
        });
        if !self.recovery.capture_started.contains(&scene) {
            if repair {
                let opened = self
                    .document
                    .as_ref()
                    .is_some_and(|document| document.snapshot.path() == fixture);
                if !opened {
                    if self.document.is_some() {
                        return Err(format!("{REPAIR_FIXTURE} must open in the empty window"));
                    }
                    if self.recovery.capture_opened {
                        return Err(format!(
                            "{REPAIR_FIXTURE} did not open: {}",
                            self.error.as_deref().unwrap_or(&self.status)
                        ));
                    }
                    self.recovery.capture_opened = true;
                    self.open(fixture, context);
                    return Ok(None);
                }
                if !self.toolbar_state().can_repair {
                    return Err(format!(
                        "Archive > Repair Archive… is off for {REPAIR_FIXTURE}"
                    ));
                }
                self.recovery.capture_started.push(scene);
                self.dispatch_command(WorkspaceCommand::RepairArchive, context);
                if self.native_picker_request.take() != Some(NativePickerPurpose::RepairDestination)
                {
                    return Err("Repair Archive… did not ask for the copy's name".into());
                }
                if super::super::recovery::repaired_name(&fixture) != REPAIRED_COPY {
                    return Err("the save panel would suggest another name".into());
                }
                self.repair_destination_chosen(Some(folder.join(REPAIRED_COPY)), context);
            } else {
                if self.document.is_some() {
                    if self.has_unsaved_changes() {
                        return Err(format!("{} must replace a clean document", scene.name()));
                    }
                    self.close(context);
                    return Ok(None);
                }
                self.recovery.capture_started.push(scene);
                self.start_rebuild(fixture.clone(), context);
            }
            return Ok(None);
        }
        let Some(alert) = self.recovery_alert() else {
            return Err(format!("{} asked no alert: {}", scene.name(), self.status));
        };
        if !self.recovery_alert_on_screen() {
            return Ok(None);
        }
        if folder.join(MISSING_VOLUME).exists() {
            return Err(format!("{MISSING_VOLUME} appeared before the answer"));
        }
        let copy = folder.join(REPAIRED_COPY);
        let written = if repair {
            if !copy.is_file() {
                return Err(format!("the repair did not write {REPAIRED_COPY}"));
            }
            vec![REPAIRED_COPY.to_owned()]
        } else {
            Vec::new()
        };
        Ok(Some(ReadyScene::Recovery(ReadyRecovery {
            file_name: super::super::archive_label(&fixture),
            archive_open: self.document.is_some(),
            default_button: alert.default_label().into_owned(),
            question: alert.question,
            detail: alert.detail,
            actions: alert
                .actions
                .iter()
                .map(|action| action.label.to_string())
                .collect(),
            details: alert.details,
            kind: alert_kind(alert.kind),
            dismiss: alert.dismiss.label(),
            written,
            status: self.status.clone(),
        })))
    }
}
