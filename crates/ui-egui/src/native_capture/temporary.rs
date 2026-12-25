//! Scenes 83 and 84: the native alerts about temporary copies (#39).
//!
//! Scene 83 changes one of the two copies scene 10 handed to the default
//! app, as an editor would, and asks to quit the way closing the window
//! does: the unchanged copy is removed and the alert asks about the changed
//! one. Scene 84 leaves a session folder with a changed copy behind, as a
//! process that crashed would, and runs the startup scan: the recovery
//! alert offers the copy. The observer cancels each alert. After scene 83
//! the capture undoes its edit, so the copy is removed when the capture
//! quits; after scene 84 it deletes the session it left through the same
//! discard the alert's Discard runs.

use std::fs::{self, File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use arcforge_core::archive::CancellationToken;
use arcforge_core::archive::temporary::{CopyOrigin, CopyState, ScanLimits, Session};

use super::{ADD_INPUT, ArchiveWorkspace, ReadyAdd, ReadyEdit, ReadyScene, Scene, alert_kind};

pub(super) const EDITOR_SOURCE: &str = "workspace-editor-source.zip";
const EDITOR_INPUTS: &str = "Editor acceptance inputs";
const EDITOR_SAVED_COPY: &str = "workspace-editor-saved.zip";
/// The bytes appended when the capture simulates an editor save.
const EDIT: &[u8] = b"\nEdited in another app.\n";
/// The entry of scene 80's archive that scene 84's crashed session holds.
const RECOVERED_ENTRY: &str = "Field Notes/Data/readings.csv";
/// The largest copy the capture reads back to undo its edit.
const EDIT_LIMIT: u64 = 1024 * 1024;
/// The status after Cancel on scene 83's question, which cancels quitting.
const QUIT_CANCELED: &str = "Quitting was canceled. The temporary copies are kept.";
/// The status after Cancel and after Discard on scene 84's alert.
const RECOVERY_KEPT: &str = "The files ArcForge left when it ended unexpectedly are kept. It asks again the next time it opens.";
const RECOVERY_DISCARDED: &str = "Deleted the files ArcForge left when it ended unexpectedly.";

/// An alert about temporary copies, as the shell was asked to present it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyTemporaryAlert {
    /// The archive the changed copy came from.
    pub archive_name: String,
    /// The changed copy's file name.
    pub file_name: String,
    pub question: String,
    pub detail: String,
    /// The buttons before Cancel, which the shell adds.
    pub actions: Vec<String>,
    /// "question", "warning" or "error": the icon the platform may show.
    pub kind: &'static str,
    /// The action the platform may draw as destructive.
    pub destructive: Option<usize>,
    /// The copies the alert asks about or offers.
    pub copies: usize,
    /// Quitting waits for the answer.
    pub quitting: bool,
    /// Scene 83: the copies the window still holds, besides the one asked
    /// about, and whether scene 10's unchanged copy is gone from disk.
    pub held_copies: usize,
    pub unchanged_copy_removed: bool,
    /// Scene 84: the folder of the session the capture left behind.
    pub abandoned_session: Option<String>,
    pub status: String,
    pub error: Option<String>,
}

/// Scene 83's edit, kept so the capture can undo it.
pub struct CopyEdit {
    path: PathBuf,
    /// The archive the copy came from.
    archive: String,
    bytes: Vec<u8>,
    modified: SystemTime,
    /// Scene 10's other copy, which quitting removes.
    unchanged: PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyEditorExtractionReport {
    pub files_written: u64,
    pub directories_created: u64,
    pub modification_times_restored: u64,
    pub permissions_restored: u64,
}

/// The original owned copy from scene 109, retained while the driver edits it.
pub struct EditorCaptureCopy {
    path: PathBuf,
    bytes: Vec<u8>,
    modified: SystemTime,
    cleaned_up: bool,
}

impl EditorCaptureCopy {
    pub(super) fn record(path: &Path, expected: &[u8]) -> Result<Self, String> {
        let file = File::open(path).map_err(|error| error.to_string())?;
        let modified = file
            .metadata()
            .and_then(|metadata| metadata.modified())
            .map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        file.take(expected.len() as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes != expected {
            return Err("editor copy differs from the verified original".into());
        }
        Ok(Self {
            path: path.to_owned(),
            bytes,
            modified,
            cleaned_up: false,
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn finish(&mut self, saved: &[u8], native_save: bool) -> Result<(), String> {
        if saved.strip_prefix(self.bytes.as_slice()) != Some(EDIT) {
            return Err("the saved archive does not hold the external edit".into());
        }
        if self.cleaned_up {
            return Ok(());
        }
        if native_save {
            // A real editor may replace the fixture's file identity. After
            // it closed and Save As succeeded, clean up the synthetic
            // copy only while its payload still matches the archived bytes.
            let metadata = fs::symlink_metadata(&self.path)
                .map_err(|error| format!("could not inspect the synthetic editor copy: {error}"))?;
            if !metadata.is_file() || metadata.len() != saved.len() as u64 {
                return Err("the synthetic editor copy changed after saving the ZIP".into());
            }
            let mut current = Vec::new();
            File::open(&self.path)
                .and_then(|file| file.take(saved.len() as u64 + 1).read_to_end(&mut current))
                .map_err(|error| format!("could not check the synthetic editor copy: {error}"))?;
            if current != saved {
                return Err("the synthetic editor copy changed after saving the ZIP".into());
            }
            fs::remove_file(&self.path)
                .map_err(|error| format!("could not remove the synthetic editor copy: {error}"))?;
        } else {
            // The simulated edit keeps the identity, so restore it and let
            // the usual unchanged-copy cleanup remove it at shutdown.
            restore_copy(&self.path, &self.bytes, self.modified)
                .map_err(|error| format!("could not restore the synthetic editor copy: {error}"))?;
        }
        self.cleaned_up = true;
        Ok(())
    }
}

impl ArchiveWorkspace {
    /// Start from selected files, then wait for the real New Archive worker to publish them.
    pub(super) fn prepare_editor_creation(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<bool, String> {
        if let Some(error) = &self.error {
            return Err(format!("editor ZIP creation: {error}"));
        }
        if self.current.is_some() {
            return Ok(false);
        }
        if let Some(document) = &self.document
            && document.snapshot.path() == saved_copy.with_file_name(EDITOR_SOURCE)
        {
            // The preview and folder workers replace the creation status.
            if document.edits.is_dirty() || self.new_archive.is_some() {
                return Err("the new editor ZIP did not open cleanly".into());
            }
            return Ok(true);
        }
        if self.new_archive.is_none() {
            self.dispatch_command(super::WorkspaceCommand::NewArchive, context);
            if self.new_archive.is_none() {
                return Err("New Archive did not start for the editor workflow".into());
            }
            let inputs = saved_copy.with_file_name(EDITOR_INPUTS);
            self.capture_plan_inputs(
                vec![inputs.join("Documents"), inputs.join("README.txt")],
                context,
            );
        }
        Ok(false)
    }

    pub(super) fn prepare_editor_update_capture(&self) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        let document = self
            .document
            .as_ref()
            .ok_or("editor capture lost its ZIP")?;
        if !document.snapshot.path().ends_with(EDITOR_SOURCE) || document.edits.is_dirty() {
            return Err("the editor alert should precede any archive changes".into());
        }
        Ok(self
            .temporary
            .shown_editor_alert(self.appearance)
            .map(|alert| ReadyScene::EditorUpdate {
                snapshot_id: document.snapshot.id.clone(),
                alert: alert.into(),
            }))
    }

    /// Apply Add, Rename, Delete, and Undo to the archive the editor just updated.
    pub(super) fn prepare_editor_edits(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        use crate::RowKey;
        use crate::edits::EditAction;
        use std::collections::BTreeSet;

        if self.current.is_some() || !self.temporary.settled() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let document = self.document.clone().ok_or("editor edits lost their ZIP")?;
        if document.snapshot.path() != saved_copy.with_file_name(EDITOR_SOURCE)
            || !document.edits.is_dirty()
            || self.source_changed
        {
            return Err(
                "editor edits require the unsaved external edit in the original ZIP".into(),
            );
        }
        let archive_name = crate::archive_label(document.snapshot.path());
        let snapshot_id = document.snapshot.id.clone();
        let agenda = saved_copy.with_file_name(ADD_INPUT);
        if scene == Scene::EditorAddReview {
            if self.add_review.is_none() {
                if self.folder.is_some() {
                    self.navigate(None, context);
                    return Ok(None);
                }
                if self.can_add() {
                    self.add_dropped_inputs(vec![agenda], context);
                }
                return Ok(None);
            }
            if !self.add_confirmation_open() {
                return Ok(None);
            }
            let alert = self
                .capture_add_alert()
                .ok_or("the editor ZIP Add review is missing")?;
            return Ok(Some(ReadyScene::Add(ReadyAdd {
                archive_name,
                snapshot_id,
                source_metadata_revision: document.source.metadata_revision.clone(),
                rows: self
                    .capture_rows
                    .iter()
                    .map(|(path, _)| path.clone())
                    .collect(),
                alert: Some(alert.into()),
                status: self.status.clone(),
                staged: false,
            })));
        }
        if self.add_review.is_some() {
            return Ok(None);
        }
        if !document
            .edits
            .files()
            .added
            .get(ADD_INPUT)
            .is_some_and(|input| input.source == agenda)
        {
            return Err(
                "the native Add review did not stage Agenda.txt at the archive root".into(),
            );
        }
        let find = |name| {
            document
                .snapshot
                .entries
                .iter()
                .find(|entry| entry.name.display == name)
        };
        if scene == Scene::EditorEdits && document.renamed_count == 0 {
            let readme = find("README.txt").ok_or("the editor ZIP lacks README.txt")?;
            self.edit(
                EditAction::Rename {
                    key: RowKey::Entry(readme.id),
                    name: "Index.txt".into(),
                },
                context,
            );
            return Ok(None);
        }
        if document.renamed_count != 1 || find("Index.txt").is_none() {
            return Err("the editor ZIP rename did not retain Index.txt".into());
        }
        let old = find("Documents/Old.txt").ok_or("the editor ZIP lacks the entry for Undo")?;
        let deleted = document.entry(old.id).is_none();
        if scene == Scene::EditorEdits && !deleted {
            self.edit(
                EditAction::Delete {
                    ids: BTreeSet::from([old.id]),
                    folders: BTreeSet::new(),
                    staged: BTreeSet::new(),
                },
                context,
            );
            return Ok(None);
        }
        if scene == Scene::EditorUndo && deleted {
            if !self.toolbar_state().can_undo {
                return Err("the editor ZIP deletion cannot be undone".into());
            }
            self.dispatch_command(super::WorkspaceCommand::Undo, context);
            return Ok(None);
        }
        if document.edits.removed.len() != usize::from(scene == Scene::EditorEdits) {
            return Err("editor ZIP Undo did not restore exactly the last deletion".into());
        }
        Ok(Some(ReadyScene::Editing(ReadyEdit {
            archive_name,
            snapshot_id,
            source_metadata_revision: document.source.metadata_revision.clone(),
            visible_entry_count: document.totals.entries,
            pending_deletions: document.edits.removed.len(),
            pending_renames: document.renamed_count,
            discard_prompt: false,
            picker_pending: false,
            error: None,
            status: self.status.clone(),
            source_changed: false,
        })))
    }

    pub(super) fn save_editor_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<bool, String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        let destination = saved_copy.with_file_name(EDITOR_SAVED_COPY);
        if self.save_review.is_some() {
            if !matches!(
                self.save_request.as_ref(),
                Some((_, crate::jobs::SaveDestination::Chosen(path), _)) if path == &destination
            ) {
                return Err("the editor capture received an unrelated Save review".into());
            }
            // The worker is waiting for this decision while its verified ZIP is staged.
            self.answer_save_review(crate::NativeAlertAnswer::Action(0), context);
            return Ok(false);
        }
        if self.current.is_some() || !self.temporary.settled() {
            return Ok(false);
        }
        let document = self
            .document
            .as_ref()
            .ok_or("editor capture lost its ZIP")?;
        if document.snapshot.path() == destination {
            return Ok(true);
        }
        if !document.snapshot.path().ends_with(EDITOR_SOURCE)
            || !document.edits.is_dirty()
            || !self.toolbar_state().can_save_as
        {
            return Err("the native editor alert did not stage a change that can be saved".into());
        }
        self.start_save_as(destination, context);
        Ok(false)
    }

    /// Extract the ZIP that just received the editor's saved changes.
    pub(super) fn prepare_editor_extraction(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        use crate::{ExtractionScope, ExtractionState, NativeAlertAnswer};
        use arcforge_core::archive::ExtractionStatus;

        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let document = self
            .document
            .as_ref()
            .ok_or("editor extraction lost its ZIP")?;
        if document.snapshot.path() != saved_copy.with_file_name(EDITOR_SAVED_COPY)
            || document.edits.is_dirty()
        {
            return Err("editor extraction must keep the clean, saved ZIP open".into());
        }
        let snapshot_id = document.snapshot.id.clone();
        if self.current.is_some() {
            return Ok(None);
        }
        if scene == Scene::EditorExtractReview {
            if !self.extraction.open {
                if !self.starts_capture_extraction(scene) {
                    return Ok(None);
                }
                let parent = saved_copy
                    .parent()
                    .ok_or("editor ZIP has no capture folder")?;
                self.review_extraction_parent(ExtractionScope::All, parent.to_path_buf(), false);
                self.start_extraction(context);
                self.answer_extraction_metadata(NativeAlertAnswer::Action(1), context);
                return Ok(None);
            }
            return Ok(self.capture_extraction_metadata_alert().map(|alert| {
                ReadyScene::EditorExtraction {
                    snapshot_id,
                    alert: alert.into(),
                    report: None,
                }
            }));
        }
        let ExtractionState::Finished(result) = &self.extraction.state else {
            if !self.extraction.open
                || (self.extraction.metadata_review.is_none()
                    && matches!(self.extraction.state, ExtractionState::Editing))
            {
                return Err(
                    "the native metadata review did not start editor ZIP extraction".into(),
                );
            }
            return Ok(None);
        };
        let report = result.as_ref().map_err(ToString::to_string)?;
        if report.status != ExtractionStatus::Completed
            || !report.crc32_verified
            || report.error.is_some()
            || !report.skipped.is_empty()
        {
            return Err(format!(
                "editor ZIP extraction did not complete: {:?}",
                report.error
            ));
        }
        let metadata = report
            .metadata
            .as_ref()
            .ok_or("editor ZIP report omitted metadata")?;
        Ok(self
            .capture_extraction_report_alert()
            .map(|alert| ReadyScene::EditorExtraction {
                snapshot_id,
                alert: alert.into(),
                report: Some(ReadyEditorExtractionReport {
                    files_written: report.files_written,
                    directories_created: report.directories_created,
                    modification_times_restored: metadata.modification_times_restored,
                    permissions_restored: metadata.permissions_restored,
                }),
            }))
    }

    /// Scene 83 follows scene 80, whose archive is open and clean. The
    /// window still holds the two copies of scene 10.
    pub(super) fn prepare_changed_copy_capture(&mut self) -> Result<Option<ReadyScene>, String> {
        let scene = Scene::ChangedCopyQuestion;
        if self.current.is_some() {
            return Ok(None);
        }
        if self.capture_temporary_scene != Some(scene) {
            if self.has_unsaved_changes() {
                return Err(format!(
                    "{}: quitting must start from a clean archive",
                    scene.name()
                ));
            }
            if self.temporary.background_work_pending() {
                return Ok(None);
            }
            if !self.temporary.settled() {
                return Err(format!("{}: an unrelated prompt is pending", scene.name()));
            }
            let [unchanged, changed] = self.temporary.copies() else {
                return Err(format!(
                    "{}: the window holds {} copies instead of scene 10's two",
                    scene.name(),
                    self.temporary.copies().len()
                ));
            };
            let archive = crate::archive_label(changed.source());
            let edit = edit_copy(changed.path(), unchanged.path(), archive)
                .map_err(|error| format!("{}: {error}", scene.name()))?;
            self.capture_copy_edit = Some(edit);
            self.capture_temporary_scene = Some(scene);
            // What closing the window or Quit runs.
            if !self.hold_window_close() {
                return Err(format!(
                    "{}: quitting did not wait for the changed copy",
                    scene.name()
                ));
            }
            return Ok(None);
        }
        let Some(shown) = self.temporary.shown_alert(self.appearance) else {
            return Ok(None);
        };
        let edit = self
            .capture_copy_edit
            .as_ref()
            .ok_or("scene 83 lost its edit")?;
        if shown.recovery {
            return Err(format!("{}: the recovery alert was shown", scene.name()));
        }
        Ok(Some(ReadyScene::TemporaryAlert(ReadyTemporaryAlert {
            archive_name: edit.archive.clone(),
            file_name: crate::archive_label(&edit.path),
            question: shown.alert.question,
            detail: shown.alert.detail,
            actions: labels(&shown.alert.actions),
            kind: alert_kind(shown.alert.kind),
            destructive: shown.alert.destructive,
            copies: shown.copies,
            quitting: self.temporary.quitting(),
            held_copies: self.temporary.copies().len(),
            unchanged_copy_removed: !edit.unchanged.try_exists().unwrap_or(true),
            abandoned_session: None,
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    /// Scene 84 follows scene 83 with scene 80's archive still open.
    pub(super) fn prepare_recovery_capture(
        &mut self,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        let scene = Scene::RecoveryAlert;
        if self.current.is_some() {
            return Ok(None);
        }
        if self.capture_temporary_scene != Some(scene) {
            if self.temporary.quitting() {
                return Err(format!(
                    "{}: the preceding quit is still pending",
                    scene.name()
                ));
            }
            if self.temporary.background_work_pending() {
                return Ok(None);
            }
            if !self.temporary.settled() {
                return Err(format!("{}: an unrelated prompt is pending", scene.name()));
            }
            let name = self
                .leave_crashed_session()
                .map_err(|error| format!("{}: {error}", scene.name()))?;
            self.capture_crashed_session = Some(name);
            self.capture_temporary_scene = Some(scene);
            // The scan the desktop runs when it starts.
            self.begin_temporary_session(context);
            return Ok(None);
        }
        let Some(shown) = self.temporary.shown_alert(self.appearance) else {
            return Ok(None);
        };
        if !shown.recovery {
            return Err(format!(
                "{}: “{}” was shown instead of the recovery alert",
                scene.name(),
                shown.alert.question
            ));
        }
        Ok(Some(ReadyScene::TemporaryAlert(ReadyTemporaryAlert {
            archive_name: self
                .document
                .as_ref()
                .map(|document| crate::archive_label(document.snapshot.path()))
                .unwrap_or_default(),
            file_name: crate::archive_label(Path::new(RECOVERED_ENTRY)),
            question: shown.alert.question,
            detail: shown.alert.detail,
            actions: labels(&shown.alert.actions),
            kind: alert_kind(shown.alert.kind),
            destructive: shown.alert.destructive,
            copies: shown.copies,
            quitting: self.temporary.quitting(),
            held_copies: self.temporary.copies().len(),
            unchanged_copy_removed: false,
            abandoned_session: self.capture_crashed_session.clone(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    /// Start a second session in the window's recovery root, copy scene
    /// 80's file into it, change the copy and end the session without a
    /// decision: its lock is released and its folder stays, as a crashed
    /// process leaves them. Returns the session folder's name.
    fn leave_crashed_session(&mut self) -> Result<String, String> {
        let document = self.document.clone().ok_or("no archive is open")?;
        let mut matches = document
            .snapshot
            .entries
            .iter()
            .filter(|entry| entry.name.display == RECOVERED_ENTRY);
        let entry = match (matches.next(), matches.next()) {
            (Some(entry), None) => entry.id,
            _ => return Err(format!("the archive has no single {RECOVERED_ENTRY}")),
        };
        let root = self.temporary.session()?.root().to_path_buf();
        let crashed = Session::start(&root).map_err(|error| error.to_string())?;
        let origin = CopyOrigin {
            document: u64::MAX,
            generation: self.generation,
        };
        let (copy, _) = crashed
            .copy_entry(
                &document.snapshot,
                entry,
                origin,
                &CancellationToken::new(),
                |_| Ok(()),
            )
            .map_err(|error| error.to_string())?;
        append(copy.path()).map_err(|error| error.to_string())?;
        let folder = crashed.path().to_path_buf();
        // A changed copy dropped without a decision is kept for recovery,
        // and the session keeps a folder that holds one.
        drop(copy);
        drop(crashed);
        if !folder.is_dir() {
            return Err("the ended session removed its folder".into());
        }
        folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .ok_or_else(|| "the session folder has no name".into())
    }

    /// The alert of scene 83 or 84 closes before the `next` scene starts,
    /// or before the capture ends when it is the last scene (`None`).
    /// Scenes 87 and 88 follow scene 84 now. `Ok(false)` waits for the
    /// observer's answer. Once the alert is closed, the capture undoes what
    /// the scene did, whatever the answer was; an error reports an answer
    /// other than Cancel (or Discard for scene 84) and anything that could
    /// not be undone.
    pub(super) fn capture_temporary_closed(&mut self, next: Option<Scene>) -> Result<bool, String> {
        let Some(asked) = self.capture_temporary_scene else {
            return Ok(true);
        };
        if next == Some(asked) {
            return Ok(true);
        }
        if !self.temporary.settled() {
            return Ok(false);
        }
        self.capture_temporary_scene = None;
        let (undone, answers): (_, &[&str]) = match asked {
            Scene::ChangedCopyQuestion => (self.undo_copy_edit(), &[QUIT_CANCELED]),
            _ => (
                self.discard_crashed_session(),
                &[RECOVERY_KEPT, RECOVERY_DISCARDED],
            ),
        };
        let answered = !self.temporary.quitting()
            && self.error.is_none()
            && answers.contains(&self.status.as_str());
        match (answered, undone) {
            (true, Ok(())) => Ok(true),
            (true, Err(error)) => Err(format!("{}: {error}", asked.name())),
            (false, undone) => Err(format!(
                "{}: the alert left the window with “{}” and {:?}{}",
                asked.name(),
                self.status,
                self.error,
                undone
                    .err()
                    .map(|error| format!("; {error}"))
                    .unwrap_or_default()
            )),
        }
    }

    /// Restore the bytes and modification time scene 83 changed, so the
    /// copy is unchanged again and is removed when the capture quits.
    fn undo_copy_edit(&mut self) -> Result<(), String> {
        let edit = self
            .capture_copy_edit
            .take()
            .ok_or("scene 83 lost its edit")?;
        let [copy] = self.temporary.copies() else {
            return Err(format!(
                "Cancel left {} copies instead of the changed one",
                self.temporary.copies().len()
            ));
        };
        if copy.path() != edit.path {
            return Err("Cancel kept another copy than the changed one".into());
        }
        restore_copy(&edit.path, &edit.bytes, edit.modified)
            .map_err(|error| format!("could not undo the capture's edit: {error}"))?;
        match copy.state() {
            Ok(CopyState::Unmodified) => Ok(()),
            Ok(state) => Err(format!("the restored copy is {state:?}")),
            Err(error) => Err(format!("could not check the restored copy: {error}")),
        }
    }

    /// Delete the session scene 84 left, as Discard does, unless the
    /// alert's Discard already did.
    fn discard_crashed_session(&mut self) -> Result<(), String> {
        let name = self
            .capture_crashed_session
            .take()
            .ok_or("scene 84 lost its session")?;
        let session = self.temporary.session()?;
        match session.root().join(&name).try_exists() {
            Ok(false) => return Ok(()),
            Ok(true) => {}
            Err(error) => return Err(format!("could not look for {name}: {error}")),
        }
        let scan = session.scan(&ScanLimits::default(), &CancellationToken::new());
        let mut found = scan
            .sessions
            .into_iter()
            .filter(|abandoned| abandoned.name() == name);
        let abandoned = found
            .next()
            .ok_or_else(|| format!("the scan no longer finds {name}"))?;
        abandoned.discard()?;
        if session.root().join(&name).try_exists().unwrap_or(true) {
            return Err(format!("{name} is still there after Discard"));
        }
        Ok(())
    }
}

fn labels(actions: &[crate::lifecycle::AlertAction]) -> Vec<String> {
    actions
        .iter()
        .map(|action| action.label.clone().into_owned())
        .collect()
}

/// Change the copy at `path` as an editor saving it would, and keep what is
/// needed to undo the change.
fn edit_copy(path: &Path, unchanged: &Path, archive: String) -> std::io::Result<CopyEdit> {
    let file = File::open(path)?;
    let modified = file.metadata()?.modified()?;
    let mut bytes = Vec::new();
    file.take(EDIT_LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > EDIT_LIMIT {
        return Err(std::io::Error::other(
            "the copy is larger than the capture undoes",
        ));
    }
    append(path)?;
    Ok(CopyEdit {
        path: path.to_path_buf(),
        archive,
        bytes,
        modified,
        unchanged: unchanged.to_path_buf(),
    })
}

fn restore_copy(path: &Path, bytes: &[u8], modified: SystemTime) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).truncate(true).open(path)?;
    file.write_all(bytes)?;
    file.set_modified(modified)?;
    file.sync_all()
}

fn append(path: &Path) -> std::io::Result<()> {
    let mut file = OpenOptions::new().append(true).open(path)?;
    file.write_all(EDIT)?;
    file.sync_all()
}

#[cfg(test)]
mod editor_capture_tests {
    use super::{EDIT, EditorCaptureCopy, append};
    use std::fs;

    #[test]
    fn temporary_alert_capture_waits_for_a_background_session_scan() {
        let directory = tempfile::tempdir().unwrap();
        let context = egui::Context::default();
        let mut workspace = super::ArchiveWorkspace::default();
        workspace
            .temporary
            .set_root(directory.path().join("recovery"));
        workspace.begin_temporary_session(&context);
        // The worker's response is queued for the normal workspace poll.
        // Capture checks can run during that interval.
        assert!(!workspace.temporary.settled());
        assert!(workspace.prepare_changed_copy_capture().unwrap().is_none());
        assert!(
            workspace
                .prepare_recovery_capture(&context)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn editor_creation_answers_the_destination_on_the_frame_after_preflight() {
        let directory = tempfile::tempdir().unwrap();
        let inputs = directory.path().join(super::EDITOR_INPUTS);
        fs::create_dir_all(inputs.join("Documents")).unwrap();
        fs::write(inputs.join("Documents/Guide.txt"), b"guide").unwrap();
        fs::write(inputs.join("README.txt"), b"readme").unwrap();
        let capture_copy = directory.path().join("capture.zip");
        let archive = directory.path().join(super::EDITOR_SOURCE);
        let context = egui::Context::default();
        let mut workspace = super::ArchiveWorkspace::default();

        assert!(
            !workspace
                .prepare_editor_creation(&context, &capture_copy)
                .unwrap()
        );
        crate::tests::finish_job(&mut workspace);
        assert!(!workspace.capture_creation_destination(
            super::Scene::EditorCreated,
            true,
            &capture_copy,
            &context,
        ));
        crate::tests::finish_job(&mut workspace);
        assert!(
            workspace.native_picker_pending(),
            "ZIP preflight should ask for a destination"
        );
        assert!(!archive.exists());

        workspace.capture_creation_destination(
            super::Scene::EditorCreated,
            true,
            &capture_copy,
            &context,
        );
        assert!(
            !workspace.native_picker_pending(),
            "the capture should consume the picker request"
        );
        crate::tests::finish_job(&mut workspace);
        assert!(
            workspace
                .prepare_editor_creation(&context, &capture_copy)
                .unwrap()
        );
        assert_eq!(
            workspace.document.as_ref().unwrap().snapshot.path(),
            archive
        );
    }

    #[test]
    fn editor_capture_answers_the_review_while_the_save_worker_is_waiting() {
        use arcforge_core::archive::{
            CreateOptions, InputLimits, StreamLimits, create_archive, plan_new_archive_inputs,
        };
        use std::time::{Duration, Instant};

        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("README.txt");
        fs::write(&input, b"source bytes").unwrap();
        let capture_copy = directory.path().join("capture.zip");
        let archive = directory.path().join(super::EDITOR_SOURCE);
        let destination = directory.path().join(super::EDITOR_SAVED_COPY);
        let cancel = super::CancellationToken::new();
        let plan = plan_new_archive_inputs(&[input], &InputLimits::default(), &cancel).unwrap();
        create_archive(
            &plan,
            &archive,
            &CreateOptions::default(),
            &StreamLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        let original = fs::read(&archive).unwrap();
        fs::write(&destination, b"previous file").unwrap();
        let context = egui::Context::default();
        let mut workspace = super::ArchiveWorkspace::default();
        workspace.open(archive.clone(), &context);
        crate::tests::finish_job(&mut workspace);
        let entry = workspace.document.as_ref().unwrap().snapshot.entries[0].id;
        workspace.edit(
            crate::edits::EditAction::Rename {
                key: crate::RowKey::Entry(entry),
                name: "Index.txt".into(),
            },
            &context,
        );
        crate::tests::finish_job(&mut workspace);

        assert!(
            !workspace
                .save_editor_capture(&context, &capture_copy)
                .unwrap()
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        while workspace.save_review.is_none() {
            workspace.poll();
            assert!(workspace.current.is_some(), "the save ended before review");
            assert!(Instant::now() < deadline, "the save did not ask for review");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(fs::read(&destination).unwrap(), b"previous file");

        assert!(
            !workspace
                .save_editor_capture(&context, &capture_copy)
                .unwrap()
        );
        assert!(workspace.save_review.is_none());
        crate::tests::finish_job(&mut workspace);
        assert!(
            workspace
                .save_editor_capture(&context, &capture_copy)
                .unwrap()
        );
        let saved = workspace.document.as_ref().unwrap();
        assert_eq!(saved.snapshot.path(), destination);
        assert_eq!(saved.snapshot.entries[0].name.display, "Index.txt");
        assert_eq!(fs::read(&archive).unwrap(), original);
    }

    #[test]
    fn editor_capture_checks_the_saved_payload_before_restoring_its_copy() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Guide.txt");
        let original = b"An original file.";
        fs::write(&path, original).unwrap();
        let original_time = fs::metadata(&path).unwrap().modified().unwrap();
        let mut copy = EditorCaptureCopy::record(&path, original).unwrap();
        append(&path).unwrap();
        let updated = [original.as_slice(), EDIT].concat();
        assert!(copy.finish(original, false).is_err());
        assert_eq!(fs::read(&path).unwrap(), updated);
        copy.finish(&updated, false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(
            fs::metadata(&path).unwrap().modified().unwrap(),
            original_time
        );
    }

    #[test]
    fn editor_capture_removes_only_the_archived_replacement_after_a_real_save() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Guide.txt");
        let replacement = directory.path().join("replacement.txt");
        let original = b"An original file.";
        let updated = [original.as_slice(), EDIT].concat();
        fs::write(&path, original).unwrap();
        let mut copy = EditorCaptureCopy::record(&path, original).unwrap();
        let another_edit = vec![b'!'; updated.len()];
        fs::write(&replacement, &another_edit).unwrap();
        fs::rename(&replacement, &path).unwrap();

        assert!(copy.finish(&updated, true).is_err());
        assert_eq!(fs::read(&path).unwrap(), another_edit);

        fs::write(&path, &updated).unwrap();
        copy.finish(&updated, true).unwrap();
        assert!(!path.exists());
        copy.finish(&updated, true).unwrap();
    }
}
