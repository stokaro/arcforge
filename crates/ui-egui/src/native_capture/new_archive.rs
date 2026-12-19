use std::path::Path;

use crate::new_archive::{CaptureStep, platform_case};

use super::{
    ADD_INPUT, ArchiveWorkspace, DEMO_FIXTURE, Decision, NativePickerPurpose, ReadyCreationPanel,
    ReadyNewArchive, ReadyScene, ReadyStream, SAVE_REVIEW_RENAMED_ENTRY, Scene, Transition,
    WorkspaceCommand,
};

const OCCUPIED_DESTINATION: &str = "Occupied.zip";
const CREATED_ARCHIVE: &str = "Meeting Pack.zip";
/// The stream the observer's choices produce: XZ at level 0.
pub(super) const CREATED_STREAM: &str = "Agenda.txt.xz";
const STREAM_SETTINGS: &str = "XZ level 0 · One file, without a ZIP";
/// The settings of scene 94's Separate Outputs, which Format… chose.
const SEPARATE_STREAM_SETTINGS: &str = "gzip level 6 · Each file on its own, without a ZIP";
/// The folder the harness writes for the RAR walkthrough.
pub(super) const RAR_INPUT: &str = "Station Log";
/// The folder the harness writes for scene 155 (#867): `readme.txt`, a
/// link `latest` to it and a link `hosts` to an absolute path.
pub(super) const LINK_INPUT: &str = "Linked Notes";
/// The target of its `hosts` link as the archive stores it.
pub(super) const ABSOLUTE_LINK_TARGET: &str = if cfg!(windows) {
    "C:/Windows/win.ini"
} else {
    "/etc/hosts"
};
/// The settings the observer's Solid choice produces after the capture
/// chose RAR 4 and Normal.
const RAR_SETTINGS: &str = "RAR 4 · Normal · Solid · RAR archive";

impl ArchiveWorkspace {
    /// Drive New Archive between the observed scenes through the ordinary
    /// choice and panel handlers, and hold each alert or panel the next
    /// scene shows until that scene starts. Returns whether the workspace
    /// may present its native dialogs this frame. Both write attempts use
    /// the ordinary ZIP worker.
    pub fn capture_creation_destination(
        &mut self,
        scene: Scene,
        preparing: bool,
        saved_copy: &Path,
        context: &egui::Context,
    ) -> bool {
        let step = self.capture_creation_step();
        if scene == Scene::EditorCreated && preparing && step == Some(CaptureStep::DeflateReview) {
            // The worker checks the ZIP settings before requesting the Save destination.
            self.capture_walk(&["Choose Destination…"], context);
        }
        // Scene 55's Choose Destination opens the real save panel only in
        // scene 56, which captures it.
        if scene == Scene::NewArchiveReview
            && !preparing
            && self.native_picker_request
                == Some(NativePickerPurpose::CreateDestination { separate: false })
        {
            return false;
        }
        // The panel canceled in scene 56 returns to the review; scene 57
        // opens Options…, Compression… from it before it is presented.
        if matches!(scene, Scene::NewArchiveFormat | Scene::NewArchiveMethod)
            && step == Some(CaptureStep::DeflateReview)
        {
            if scene == Scene::NewArchiveMethod && preparing {
                self.capture_walk(&["Options…", "Compression…"], context);
                return true;
            }
            return false;
        }
        // Scene 57's Store leads to ZIP Compatibility, which scene 58
        // answers with Automatic before it is presented.
        if matches!(
            scene,
            Scene::NewArchiveMethod | Scene::NewArchiveDestination
        ) && step == Some(CaptureStep::Compatibility)
        {
            if scene == Scene::NewArchiveDestination && preparing {
                self.capture_walk(&["Automatic"], context);
                return true;
            }
            return false;
        }
        // The stream walkthrough answers the review's save panel with an XZ
        // file; the level pages that follow are scenes 66 and 67.
        if scene == Scene::NewStreamDefaultLevel
            && preparing
            && self.capture_open_stream_levels(saved_copy.with_file_name(CREATED_STREAM), context)
        {
            return true;
        }
        // Scene 94 makes each input its own output, then chooses gzip files
        // at the default level, before either review is presented.
        if scene == Scene::SeparateStreamsReview
            && preparing
            && self.capture_open_separate_streams(context)
        {
            return true;
        }
        // The RAR walkthrough answers it with a RAR archive, then RAR 4 and
        // Normal, and starts at the solid question.
        let rar_destination = saved_copy.with_file_name(format!("{RAR_INPUT}.rar"));
        if scene == Scene::NewRarSolid
            && preparing
            && self.capture_open_rar_solid(rar_destination.clone(), context)
        {
            return true;
        }
        // Once scene 72 is recorded, the review its Solid leads to waits
        // for scene 93, which opens its Options… before it is presented.
        if scene == Scene::NewRarSolid && !preparing && self.capture_holds_rar_review() {
            return false;
        }
        if scene == Scene::NewRarOptions && preparing && self.capture_open_rar_options(context) {
            return true;
        }
        // The recovery walkthrough passes the same steps to its own.
        if matches!(
            scene,
            Scene::NewRarRecoveryRecord | Scene::NewRarRecoveryVolumes | Scene::RebuildVolumesCheck
        ) && preparing
            && self.capture_open_rar_recovery(rar_destination, context)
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
                | Scene::EditorCreated
        ) || self.native_picker_request
            != Some(NativePickerPurpose::CreateDestination { separate: false })
            || self.native_picker.is_some()
            || self.current.is_some()
        {
            // The editor workflow supplies both picker answers and uses the ordinary worker.
            return scene != Scene::EditorCreated;
        }
        let file = match scene {
            _ if !preparing => return false,
            Scene::NewArchiveError => OCCUPIED_DESTINATION,
            Scene::NewArchiveCreated => CREATED_ARCHIVE,
            Scene::NewStreamCreated => CREATED_STREAM,
            Scene::EditorCreated => super::temporary::EDITOR_SOURCE,
            _ => return false,
        };
        // The answer keeps the reviewed type, as Save does in the panel that
        // opened with it selected.
        self.native_picker_request = None;
        self.capture_answer_panel(saved_copy.with_file_name(file), context);
        true
    }

    pub(super) fn prepare_new_archive_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        // Scene 56 shows the save panel itself.
        let panel_scene = scene == Scene::NewArchiveFormat;
        if self.current.is_some() || (!panel_scene && self.native_picker_pending()) {
            return Ok(None);
        }
        let Some(document) = self.document.as_ref() else {
            return Err("New Archive capture lost the prior workspace".into());
        };
        let created = scene == Scene::NewArchiveCreated;
        let mut panel = None;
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
            if panel_scene {
                let presented = self.native_picker.as_ref().is_some_and(|pending| {
                    pending.purpose == NativePickerPurpose::CreateDestination { separate: false }
                });
                let Some(creation) = self.new_archive.as_ref().filter(|_| presented) else {
                    return Ok(None);
                };
                let (title, name, _, formats) = creation.destination_request();
                panel = Some(ReadyCreationPanel {
                    title,
                    name,
                    formats: formats
                        .formats
                        .into_iter()
                        .map(|format| (format.name, format.extension))
                        .collect(),
                    selected: formats.selected,
                });
                return Ok(Some(ReadyScene::NewArchive(ReadyNewArchive {
                    archive_name: super::super::archive_label(document.snapshot.path()),
                    snapshot_id: document.snapshot.id.clone(),
                    document_dirty: dirty,
                    staged_path: Some(staged_path),
                    alert: None,
                    error: self.error.clone(),
                    status: self.status.clone(),
                    stream: None,
                    panel,
                    options: Vec::new(),
                })));
            }
            let Some(alert) = self.capture_creation_alert() else {
                return Ok(None);
            };
            let review = platform_case("Review New ZIP Archive");
            let expected = match scene {
                Scene::NewArchiveMethod => alert.question == platform_case("Compression Method"),
                Scene::NewArchiveReview => {
                    alert.question == review && alert.detail.contains("Deflate")
                }
                Scene::NewArchiveDestination => {
                    alert.question == review
                        && alert.detail.contains("Store · ZIP64 when needed")
                        && self.error.is_none()
                }
                Scene::NewArchiveError => {
                    alert.question == review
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
            panel,
            options: self.capture_creation_options(),
        })))
    }

    /// From the clean ZIP scene 60 created: plan the same Agenda.txt, choose
    /// an XZ file in the save panel and level 0 in the native dialogs, and
    /// open the verified stream.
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
            if scene == Scene::NewStreamDefaultLevel && self.new_archive.is_none() {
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
            // Both level pages ask the same question: the first starts at
            // the default, Level 6, and Other Levels leads to Level 0.
            let first = |label: &str| {
                alert
                    .actions
                    .first()
                    .is_some_and(|action| action.label == platform_case(label))
            };
            let shown = match scene {
                Scene::NewStreamDefaultLevel => {
                    alert.question == platform_case("XZ Level") && first("Level 6")
                }
                Scene::NewStreamLevel => {
                    alert.question == platform_case("XZ Level") && first("Level 0")
                }
                Scene::NewStreamReview => {
                    alert.question == platform_case("Review New Compressed File")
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
            panel: None,
            options: self.capture_creation_options(),
        })))
    }

    /// From the clean Agenda.txt.xz scene 69 opened: plan Agenda.txt and
    /// the Station Log folder, make each its own output and choose gzip
    /// files at level 6 (#379). The observer cancels the review, so nothing
    /// is written, and scene 70 opens its RAR in place of the stream.
    pub(super) fn prepare_separate_streams_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.native_picker_pending() {
            return Ok(None);
        }
        let Some(document) = self.document.clone() else {
            return Err("the Separate Outputs capture has no open document".into());
        };
        if document.snapshot.path() != saved_copy.with_file_name(CREATED_STREAM)
            || self.has_unsaved_changes()
        {
            return Err(format!(
                "the Separate Outputs capture expected a clean {CREATED_STREAM}"
            ));
        }
        if let Some(error) = &self.error {
            return Err(format!("the Separate Outputs capture failed: {error}"));
        }
        if self.new_archive.is_none() {
            self.dispatch_command(WorkspaceCommand::NewArchive, context);
            if self.new_archive.is_none() {
                return Err("the New Archive command did not start the wizard".into());
            }
            self.capture_plan_inputs(
                vec![
                    saved_copy.with_file_name(ADD_INPUT),
                    saved_copy.with_file_name(RAR_INPUT),
                ],
                context,
            );
            return Ok(None);
        }
        let Some(alert) = self.capture_creation_alert() else {
            return Ok(None);
        };
        if alert.question != platform_case("Review New Compressed Files")
            || !alert.detail.contains(SEPARATE_STREAM_SETTINGS)
        {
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

    /// From the clean Agenda.txt.xz that scene 94's Cancel leaves: plan the
    /// Linked Notes folder as a ZIP with the default settings (#867). The
    /// review lists both links with their targets and warns about the
    /// absolute one. The observer cancels it, so nothing is written, and
    /// scene 70 opens its RAR in place of the stream.
    pub(super) fn prepare_created_links_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.native_picker_pending() {
            return Ok(None);
        }
        let Some(document) = self.document.clone() else {
            return Err("the links capture has no open document".into());
        };
        if document.snapshot.path() != saved_copy.with_file_name(CREATED_STREAM)
            || self.has_unsaved_changes()
        {
            return Err(format!(
                "the links capture expected a clean {CREATED_STREAM}"
            ));
        }
        if let Some(error) = &self.error {
            return Err(format!("the links capture failed: {error}"));
        }
        if self.new_archive.is_none() {
            self.dispatch_command(WorkspaceCommand::NewArchive, context);
            if self.new_archive.is_none() {
                return Err("the New Archive command did not start the wizard".into());
            }
            self.capture_plan_creation(saved_copy.with_file_name(LINK_INPUT), context);
            return Ok(None);
        }
        let Some(alert) = self.capture_creation_alert() else {
            return Ok(None);
        };
        if alert.question != platform_case("Review New ZIP Archive") {
            return Ok(None);
        }
        // A folder without its links would make a review without them:
        // the scene fails instead of capturing that.
        let rows = format!(
            "{}\n{}",
            alert.detail,
            alert.details.as_deref().unwrap_or_default()
        );
        for row in [
            format!("{LINK_INPUT}/latest · Link to readme.txt"),
            format!("{LINK_INPUT}/hosts · Link to {ABSOLUTE_LINK_TARGET} · absolute target"),
        ] {
            if !rows.contains(&row) {
                return Err(format!(
                    "the links capture's review does not list \"{row}\"; \
                     the harness must write {LINK_INPUT} with its symbolic links"
                ));
            }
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

    /// From the clean Field Notes.rar of scenes 70 and 71: plan the Station
    /// Log folder and choose RAR 4 at Normal. The observer chooses Solid in
    /// the native question, then cancels the review's options and the
    /// review, so nothing is written.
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
            Scene::NewRarSolid => alert.question == platform_case("Solid Compression"),
            Scene::NewRarOptions => {
                alert.question == platform_case("RAR Options")
                    && alert.detail.contains(RAR_SETTINGS)
            }
            Scene::NewRarReview => {
                alert.question == platform_case("Review New RAR Archive")
                    && alert.detail.contains(RAR_SETTINGS)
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
            panel: None,
            options: self.capture_creation_options(),
        })))
    }
}
