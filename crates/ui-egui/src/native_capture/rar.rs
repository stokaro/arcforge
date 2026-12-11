//! Scenes 70, 71, 80 and 85: an archive the official RAR made, its file
//! and archive facts in the inspector, the same archive after a program,
//! as a self-extracting RAR, and a volume set RAR made, opened from its
//! last volume. Scenes 87 and 88 show a gzip-compressed TAR the same way.
//! Scene 105 shows the search for the archive after a long program while
//! it runs, and scene 118 a long `.tar.gz` while its entries are read.

use std::path::Path;

use super::{ArchiveWorkspace, ReadyRar, ReadyScene, Scene, ViewMode, WorkspaceCommand};

/// `tests/fixtures/rar-field-notes.hex`, which the harness decodes.
pub(super) const RAR_FIXTURE: &str = "Field Notes.rar";
const RAR_ENTRY: &str = "Field Notes/Data/readings.csv";
/// A copy of rars's `rar50/header_encrypted.rar`, which scenes 74 and 81
/// open.
pub(super) const LOCKED_FIXTURE: &str = "locked.rar";
/// The harness writes it: a synthetic Windows program with the bytes of
/// `RAR_FIXTURE` after it.
const SFX_FIXTURE: &str = "Field Notes SFX.exe";
/// The harness writes it like `SFX_FIXTURE`, with a 3 MiB program, so the
/// search for the archive reads more than the 1 MiB that it reports from.
pub(super) const SEARCH_FIXTURE: &str = "Field Notes Setup.exe";
/// The harness writes it: a TAR in gzip whose CSV files decode to several
/// times its size.
pub(crate) const LONG_TAR_FIXTURE: &str = "Station Readings.tar.gz";

/// Scenes 105 and 118: an open held after a report, and the status line
/// that report wrote.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyOpenStatus {
    pub archive_name: String,
    pub status: String,
    /// The open is still running, with Stop shown.
    pub opening: bool,
    pub read: u64,
    pub total: Option<u64>,
    pub decoded: u64,
    pub error: Option<String>,
}
/// The harness writes it with the `tar` and `flate2` crates: a PAX TAR in
/// gzip, opened in one step.
pub(super) const TAR_FIXTURE: &str = "Field Notes.tar.gz";
const TAR_ENTRY: &str = "Field Notes/Data/readings.csv";
/// The last of six volumes the harness copies from rars's
/// `rar50/solid_multivol.part01.rar` to `part06`, renamed `Survey.partNN.rar`.
const VOLUME_SET_FIXTURE: &str = "Survey.part06.rar";

impl ArchiveWorkspace {
    /// Scenes 105 and 118: open the scene's archive with its open held after
    /// a report of the search, or with bytes decoded, and wait for that
    /// report's status.
    pub(super) fn prepare_open_status_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        let decoded = scene == Scene::DecodedOpenStatus;
        let name = if decoded {
            LONG_TAR_FIXTURE
        } else {
            SEARCH_FIXTURE
        };
        let Some((_, hold)) = self.capture_status_hold.clone() else {
            if self.current.is_some() {
                return Ok(None);
            }
            if self.has_unsaved_changes() {
                return Err(format!("{name} must replace a clean document"));
            }
            let fixture = saved_copy.with_file_name(name);
            let hold = if decoded {
                crate::jobs::open_hold::arm_decoded(&fixture)
            } else {
                crate::jobs::open_hold::arm(&fixture)
            };
            self.capture_status_hold = Some((scene, hold));
            self.open(fixture, context);
            return Ok(None);
        };
        let Some(sample) = hold.held() else {
            if self.current.is_none() {
                return Err(format!(
                    "{name} did not report its progress: {}",
                    self.error.as_deref().unwrap_or(&self.status)
                ));
            }
            return Ok(None);
        };
        // The held report is the open's latest, which the next poll puts
        // on the status line.
        if self.current.is_none() || self.status != crate::open_progress_status(&sample) {
            return Ok(None);
        }
        Ok(Some(ReadyScene::OpenStatus(ReadyOpenStatus {
            archive_name: name.into(),
            status: self.status.clone(),
            opening: self.current.is_some(),
            read: sample.bytes,
            total: sample.total_bytes,
            decoded: sample.decoded_bytes,
            error: self.error.clone(),
        })))
    }

    /// Let the open of an earlier scene than `scene` finish.
    pub(super) fn release_status_hold(&mut self, scene: Option<Scene>) {
        if let Some((_, hold)) = self
            .capture_status_hold
            .take_if(|(held, _)| Some(*held) != scene)
        {
            hold.release();
        }
    }

    pub(crate) fn prepare_rar_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let sfx = scene == Scene::SfxArchiveInfo;
        let tar = matches!(scene, Scene::TarEntry | Scene::TarInfo);
        let volumes = scene == Scene::VolumeSetInfo;
        let name = match (sfx, tar, volumes) {
            (true, _, _) => SFX_FIXTURE,
            (_, true, _) => TAR_FIXTURE,
            (_, _, true) => VOLUME_SET_FIXTURE,
            _ => RAR_FIXTURE,
        };
        let entry_name = if tar { TAR_ENTRY } else { RAR_ENTRY };
        let entry_scene = matches!(scene, Scene::RarEntry | Scene::TarEntry);
        let fixture = if volumes {
            saved_copy.with_file_name(super::VOLUME_FOLDER).join(name)
        } else {
            saved_copy.with_file_name(name)
        };
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            // Scene 70 opens the archive in place of scene 69's clean
            // stream, and scene 71 continues with it. Scene 80 opens the
            // self-extracting archive in place of scene 79's saved copy,
            // scene 85 the volume set in place of the archive open then,
            // and scene 87 the TAR in place of scene 85's set.
            let requested = match (sfx, tar, volumes) {
                (true, _, _) => &mut self.capture_sfx_open_requested,
                (_, true, _) => &mut self.capture_tar_open_requested,
                (_, _, true) => &mut self.capture_volume_set_open_requested,
                _ => &mut self.capture_rar_open_requested,
            };
            let opens = entry_scene || sfx || volumes;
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
        let entry = if entry_scene {
            if self.view_mode != ViewMode::Outline
                || !self.query.is_empty()
                || self.folder.is_some()
            {
                return Err(format!("{} requires the unfiltered Outline", scene.name()));
            }
            let entry = document
                .snapshot
                .entries
                .iter()
                .find(|entry| entry.name.display == entry_name)
                .ok_or_else(|| format!("{name} lacks {entry_name}"))?;
            let mut expanded = false;
            for (offset, character) in entry_name.char_indices() {
                if character == '/' {
                    expanded |= self
                        .expanded_folders
                        .insert(entry_name[..=offset].to_owned());
                }
            }
            if expanded {
                self.filter(context);
                return Ok(None);
            }
            if self.selected != Some(entry.id) {
                if !self.capture_select_row_path(entry_name) {
                    return Err(format!("{entry_name} is not in the Outline rows"));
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
        let tab = u8::from(!entry_scene);
        if self.inspector_tab != tab {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(tab), context);
            return Ok(None);
        }
        let mut preview_bytes = None;
        let mut preview_crc32_verified = false;
        if let Some(entry) = entry {
            let Some(preview) = &self.preview else {
                self.preview_selected(context);
                return Ok(None);
            };
            // A TAR records no checksum of a file's data, so its preview
            // is not CRC-checked.
            if preview.preview.entry_id != entry.id
                || preview.preview.crc32_verified == tar
                || preview.text_rows.is_none()
                || self.preview_hex
            {
                return Err(format!(
                    "{entry_name} did not produce the expected text preview"
                ));
            }
            if self.capture_row_center(entry_name).is_none()
                || (self.uses_inspector_tabs() && self.capture_file_tab.is_none())
            {
                return Ok(None);
            }
            preview_bytes = Some(preview.preview.bytes.len());
            preview_crc32_verified = preview.preview.crc32_verified;
        }
        let capabilities = document.snapshot.capabilities();
        let rows = |details: &[arcforge_core::archive::FormatDetail]| {
            details
                .iter()
                .map(|detail| format!("{}: {}", detail.label, detail.value))
                .collect()
        };
        let ready = ReadyRar {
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
            preview_crc32_verified,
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
        };
        Ok(Some(if tar {
            ReadyScene::Tar(ready)
        } else {
            ReadyScene::Rar(ready)
        }))
    }
}
