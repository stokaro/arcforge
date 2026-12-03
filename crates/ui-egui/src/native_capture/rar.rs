//! Scenes 70, 71, 74 and 80: an archive the official RAR made, its file
//! and archive facts in the inspector, a RAR whose headers are encrypted,
//! and the same archive after a program, as a self-extracting RAR.

use std::path::Path;

use super::{
    ArchiveWorkspace, ReadyOpenFailure, ReadyRar, ReadyScene, Scene, ViewMode, WorkspaceCommand,
};

/// `tests/fixtures/rar-field-notes.hex`, which the harness decodes.
pub(super) const RAR_FIXTURE: &str = "Field Notes.rar";
const RAR_ENTRY: &str = "Field Notes/Data/readings.csv";
/// A copy of rars's `rar50/header_encrypted.rar`.
pub(super) const LOCKED_FIXTURE: &str = "locked.rar";
/// The harness writes it: a synthetic Windows program with the bytes of
/// `RAR_FIXTURE` after it.
const SFX_FIXTURE: &str = "Field Notes SFX.exe";

impl ArchiveWorkspace {
    pub(crate) fn prepare_rar_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if scene == Scene::EncryptedOpenFailure {
            return self.prepare_encrypted_open_capture(
                context,
                &saved_copy.with_file_name(LOCKED_FIXTURE),
            );
        }
        if self.current.is_some() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let sfx = scene == Scene::SfxArchiveInfo;
        let name = if sfx { SFX_FIXTURE } else { RAR_FIXTURE };
        let fixture = saved_copy.with_file_name(name);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            // Scene 70 opens the archive in place of scene 69's clean
            // stream, and scene 71 continues with it. Scene 80 opens the
            // self-extracting archive in place of scene 79's saved copy.
            let requested = if sfx {
                &mut self.capture_sfx_open_requested
            } else {
                &mut self.capture_rar_open_requested
            };
            let opens = matches!(scene, Scene::RarEntry | Scene::SfxArchiveInfo);
            if !opens || *requested {
                return Err(format!(
                    "{name} is not open: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            *requested = true;
            if self.has_unsaved_changes() {
                return Err(format!("{name} must replace a clean document"));
            }
            self.open(fixture, context);
            return Ok(None);
        };
        if document.edits.is_dirty() {
            return Err(format!("{name} has staged changes"));
        }
        let entry = if scene == Scene::RarEntry {
            if self.view_mode != ViewMode::Outline
                || !self.query.is_empty()
                || self.folder.is_some()
            {
                return Err("the RAR capture requires the unfiltered Outline".into());
            }
            let entry = document
                .snapshot
                .entries
                .iter()
                .find(|entry| entry.name.display == RAR_ENTRY)
                .ok_or_else(|| format!("{RAR_FIXTURE} lacks {RAR_ENTRY}"))?;
            let mut expanded = false;
            for (offset, character) in RAR_ENTRY.char_indices() {
                if character == '/' {
                    expanded |= self
                        .expanded_folders
                        .insert(RAR_ENTRY[..=offset].to_owned());
                }
            }
            if expanded {
                self.filter(context);
                return Ok(None);
            }
            if self.selected != Some(entry.id) {
                if !self.capture_select_row_path(RAR_ENTRY) {
                    return Err(format!("{RAR_ENTRY} is not in the Outline rows"));
                }
                self.preview_selected(context);
                return Ok(None);
            }
            Some(entry)
        } else {
            if self.selection_count() != 0 || self.selected_folder.is_some() {
                self.clear_selection();
                return Ok(None);
            }
            None
        };
        if !self.show_inspector {
            self.show_inspector = true;
            return Ok(None);
        }
        let tab = u8::from(scene != Scene::RarEntry);
        if self.inspector_tab != tab {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(tab), context);
            return Ok(None);
        }
        let mut preview_bytes = None;
        if let Some(entry) = entry {
            let Some(preview) = &self.preview else {
                self.preview_selected(context);
                return Ok(None);
            };
            if preview.preview.entry_id != entry.id
                || !preview.preview.crc32_verified
                || preview.text_rows.is_none()
                || self.preview_hex
            {
                return Err(format!(
                    "{RAR_ENTRY} did not produce a CRC-checked text preview"
                ));
            }
            if self.capture_row_center(RAR_ENTRY).is_none()
                || (self.uses_inspector_tabs() && self.capture_file_tab.is_none())
            {
                return Ok(None);
            }
            preview_bytes = Some(preview.preview.bytes.len());
        }
        let capabilities = document.snapshot.capabilities();
        let rows = |details: &[arcforge_core::archive::FormatDetail]| {
            details
                .iter()
                .map(|detail| format!("{}: {}", detail.label, detail.value))
                .collect()
        };
        Ok(Some(ReadyScene::Rar(ReadyRar {
            archive_name: super::super::archive_label(&fixture),
            snapshot_id: document.snapshot.id.clone(),
            metadata_revision: document.snapshot.metadata_revision.clone(),
            provider: capabilities.provider.clone(),
            format: capabilities.format.id.clone(),
            entries: document.snapshot.entries.len(),
            selected_entry: entry.map(|entry| entry.name.display.clone()),
            entry_codec: entry.and_then(|entry| entry.container.codec.clone()),
            entry_crc32: entry
                .and_then(|entry| entry.recorded_crc32())
                .map(|crc| format!("{crc:08x}")),
            preview_bytes,
            selection_count: self.selection_count(),
            inspector_tab: self.inspector_tab,
            inspector_visible: self.show_inspector,
            inspector_layout: self.capture_file_tab,
            entry_details: entry.map_or_else(Vec::new, |entry| {
                rows(
                    &arcforge_core::archive::entry_properties(&document.snapshot, entry)
                        .format_details,
                )
            }),
            format_details: rows(&document.properties.format_details),
            implementation: super::super::implementation_row(&document).map(|(_, text)| text),
            reasons: super::super::unavailable_reasons(capabilities),
            dirty: document.edits.is_dirty(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }

    /// Scene 74 follows scene 73, whose review the observer canceled, and
    /// opens a RAR whose headers are encrypted in place of the clean RAR.
    /// The scene is ready once the shell presents the alert; the observer
    /// answers Cancel.
    fn prepare_encrypted_open_capture(
        &mut self,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() || self.new_archive.is_some() {
            return Ok(None);
        }
        if self.open_failure.is_none() {
            if self.capture_encrypted_open_requested {
                return Err(format!(
                    "opening {LOCKED_FIXTURE} asked no alert: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            if self.has_unsaved_changes() {
                return Err("the encrypted RAR must replace a clean document".into());
            }
            self.capture_encrypted_open_requested = true;
            self.open(fixture.to_path_buf(), context);
            return Ok(None);
        }
        if !self.open_failure_on_screen() {
            return Ok(None);
        }
        let alert = self
            .open_failure_alert()
            .ok_or("the encrypted RAR's alert has no question")?;
        Ok(Some(ReadyScene::OpenFailure(ReadyOpenFailure {
            file_name: super::super::archive_label(fixture),
            question: alert.question,
            detail: alert.detail,
            actions: alert
                .actions
                .iter()
                .map(|action| action.label.to_owned())
                .collect(),
            details: alert.details.is_some(),
            status: self.status.clone(),
            error: self.error.clone(),
        })))
    }
}
