//! Scenes 74 and 81: the platform's password prompt for a RAR whose list
//! of files is encrypted (#49). Scene 74 asks for the password the first
//! time; scene 81 opens the file with a wrong password, and the prompt asks
//! again. The observer cancels each prompt, and the next scene starts once
//! Cancel has left the file closed.

use std::path::Path;

use arcforge_core::archive::ArchivePassword;

use super::rar::LOCKED_FIXTURE;
use super::{ArchiveWorkspace, ReadyScene, Scene};
use crate::password_prompt::Pending;

/// The wrong password scene 81 opens the file with. No status, metadata or
/// log may contain it; the harness checks the scene's record for it.
const WRONG_PASSWORD: &str = "capture-wrong";

/// The password prompt as the shell was asked to present it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyPassword {
    pub file_name: String,
    pub heading: String,
    pub detail: String,
    /// Asked again after a wrong password.
    pub retry: bool,
    pub field: String,
    /// The second field of a new password; opening a file has none.
    pub confirm: Option<String>,
    /// OK and Cancel, left to right as the platform orders them.
    pub buttons: Vec<String>,
    pub status: String,
    pub error: Option<String>,
}

impl ArchiveWorkspace {
    /// Scene 74 follows scene 73, whose review the observer canceled, and
    /// opens the RAR whose headers are encrypted in place of the clean RAR.
    /// Scene 81 follows it and opens the same file with a wrong password.
    /// Each scene is ready once the shell presents the prompt. The result
    /// describes its labels and state; it never includes the entered text.
    pub(super) fn prepare_unlock_prompt_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.new_archive.is_some() {
            return Ok(None);
        }
        if self.capture_password_scene.map(|(asked, _)| asked) != Some(scene) {
            if self.has_unsaved_changes() {
                return Err(format!(
                    "{}: the encrypted RAR must replace a clean document",
                    scene.name()
                ));
            }
            let retained = self
                .document
                .as_ref()
                .filter(|_| self.windows_workspace)
                .map(|_| self.document_token);
            self.capture_password_scene = Some((scene, retained));
            #[cfg(target_os = "macos")]
            {
                self.capture_password_owner =
                    self.document.as_ref().map(|doc| doc.snapshot.id.clone());
            }
            self.capture_unlock_prompt_request = None;
            if scene == Scene::WrongPasswordRetry {
                // The worker refuses the password by the archive's check
                // value, and the failed open asks again.
                self.open_document_with(
                    fixture.to_path_buf(),
                    ArchivePassword::new(WRONG_PASSWORD.to_owned()),
                    None,
                    context,
                );
            } else {
                self.open(fixture.to_path_buf(), context);
            }
            return Ok(None);
        }
        if self.password_prompt.is_none() {
            return Err(format!(
                "opening {LOCKED_FIXTURE} asked for no password: {}",
                self.error.as_deref().unwrap_or(&self.status)
            ));
        }
        if !matches!(self.password_prompt, Some(Pending::Asking { .. })) {
            return Ok(None);
        }
        let Some(request) = &self.capture_unlock_prompt_request else {
            return Ok(None);
        };
        Ok(Some(ReadyScene::UnlockPrompt(ReadyPassword {
            file_name: crate::archive_label(fixture),
            heading: request.heading.clone(),
            detail: request.detail.clone(),
            retry: request.retry,
            field: request.field.to_owned(),
            confirm: request.confirm.map(str::to_owned),
            buttons: vec![request.accept.to_owned(), request.cancel.to_owned()],
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    /// The prompt of scene 74 or 81 closes before another scene starts.
    /// `Ok(false)` waits for the observer's Cancel to arrive; an error
    /// means Cancel opened a document or did not say the file was not
    /// opened.
    pub(super) fn capture_unlock_prompt_closed(&mut self, scene: Scene) -> Result<bool, String> {
        let Some((asked, retained)) = self.capture_password_scene else {
            return Ok(true);
        };
        if asked == scene {
            return Ok(true);
        }
        if self.password_pending() || self.current.is_some() {
            return Ok(false);
        }
        let expected = format!("“{LOCKED_FIXTURE}” was not opened without its password.");
        let current = self.document.as_ref().map(|_| self.document_token);
        // A canceled replacement keeps the Mac document, including its
        // snapshot identity. A window that began empty must remain empty.
        #[cfg(target_os = "macos")]
        let changed = self.document.as_ref().map(|doc| &doc.snapshot.id)
            != self.capture_password_owner.as_ref();
        #[cfg(not(target_os = "macos"))]
        let changed = current != retained;
        if changed || self.open_failure.is_some() || self.error.is_some() || self.status != expected
        {
            return Err(format!(
                "{}: Cancel left document {current:?} (expected {retained:?}) with “{}” and {:?}",
                asked.name(),
                self.status,
                self.error
            ));
        }
        self.capture_password_scene = None;
        #[cfg(target_os = "macos")]
        {
            self.capture_password_owner = None;
        }
        self.capture_unlock_prompt_request = None;
        Ok(true)
    }
}
