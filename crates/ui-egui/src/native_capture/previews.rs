//! Scenes 188 and 189: what the Inspector shows of a damaged picture (#1122)
//! and of a PDF with a broken page (#1129).

use std::path::Path;

use super::{ArchiveWorkspace, ReadyScene, Scene, WorkspaceCommand};

/// The harness writes it with the `zip` crate, from the two files in
/// `tests/fixtures/previews`.
const FIXTURE: &str = "Ferry trip.zip";
const PICTURE: &str = "Harbor.jpg";
const DOCUMENT: &str = "Boarding passes.pdf";

/// The preview of scene 188 or 189, as it is drawn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyDamagedPreview {
    pub snapshot_id: String,
    pub archive_name: String,
    pub selected_entry: String,
    /// The size of the picture, and the line above it.
    pub image_size: Option<[usize; 2]>,
    pub note: Option<String>,
    /// The number of pages of the PDF.
    pub page_count: Option<usize>,
    /// For each of its pages that is on the screen, from the first one:
    /// nothing if it is drawn, or the reason in its place.
    pub pages: Vec<Option<String>>,
}

impl ArchiveWorkspace {
    pub(super) fn prepare_damaged_preview_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        if self.extraction.open || self.current.is_some() {
            return Ok(None);
        }
        let fixture = saved_copy.with_file_name(FIXTURE);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            return self.open_storage_fixture(&fixture, context);
        };
        self.capture_open_failure_requested = false;
        if self.inspector_tab != 0 {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(0), context);
            return Ok(None);
        }
        let name = if scene == Scene::DamagedPicture {
            PICTURE
        } else {
            DOCUMENT
        };
        let entry = document
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == name)
            .ok_or_else(|| format!("{FIXTURE} lacks {name}"))?
            .id;
        if self.selected != Some(entry) || self.selection_count() != 1 {
            self.reveal_entry(entry, context);
            return Ok(None);
        }
        let Some(preview) = self
            .preview
            .as_ref()
            .filter(|preview| preview.preview.entry_id == entry)
        else {
            return Ok(None);
        };
        if !self.capture_panes_settled() || !self.preview_show_image {
            return Ok(None);
        }
        let mut ready = ReadyDamagedPreview {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: crate::archive_label(&fixture),
            selected_entry: name.into(),
            image_size: None,
            note: None,
            page_count: None,
            pages: Vec::new(),
        };
        if scene == Scene::DamagedPicture {
            let Some(image) = &preview.image else {
                let reason = preview.image_error.as_deref();
                return Err(format!("{name}: {}", reason.unwrap_or("no picture")));
            };
            if self.preview_texture.is_none() {
                return Ok(None);
            }
            ready.image_size = Some(image.resolution());
            ready.note = preview.image_note.clone();
        } else {
            let shown = match &self.pdf_preview {
                Some(Ok(pdf)) => pdf.capture_pages()?,
                Some(Err(error)) => return Err(format!("{name}: {error}")),
                None => return Ok(None),
            };
            let Some(shown) = shown else {
                return Ok(None);
            };
            ready.page_count = Some(shown.count);
            ready.pages = shown.reasons;
        }
        Ok(Some(ReadyScene::DamagedPreview(ready)))
    }
}
