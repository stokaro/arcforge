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

use std::fs::{File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use arcforge_core::archive::CancellationToken;
use arcforge_core::archive::temporary::{CopyOrigin, CopyState, ScanLimits, Session};

use super::{ArchiveWorkspace, ReadyScene, Scene, alert_kind};

/// What scene 83 writes at the end of the copy, as an editor saving it.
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

impl ArchiveWorkspace {
    /// Scene 83 follows scene 80, whose archive is open and clean. The
    /// window still holds the two copies of scene 10.
    pub(super) fn prepare_changed_copy_capture(&mut self) -> Result<Option<ReadyScene>, String> {
        let scene = Scene::ChangedCopyQuestion;
        if self.current.is_some() {
            return Ok(None);
        }
        if self.capture_temporary_scene != Some(scene) {
            if self.has_unsaved_changes() || !self.temporary.settled() {
                return Err(format!(
                    "{}: quitting must start from a clean, idle window",
                    scene.name()
                ));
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
            if !self.temporary.settled() || self.temporary.quitting() {
                return Err(format!("{}: the window is not idle", scene.name()));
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
        let restored = OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&edit.path)
            .and_then(|mut file| {
                file.write_all(&edit.bytes)?;
                file.set_modified(edit.modified)?;
                file.sync_all()
            });
        restored.map_err(|error| format!("could not undo the capture's edit: {error}"))?;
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

fn append(path: &Path) -> std::io::Result<()> {
    let mut file = OpenOptions::new().append(true).open(path)?;
    file.write_all(EDIT)?;
    file.sync_all()
}
