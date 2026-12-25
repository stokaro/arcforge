//! The result of an extraction that changed names (#990, #1059).

use std::path::Path;

use arcforge_form::Control;

use super::storage::STORAGE_FOLDER;
use super::{ReadyScene, Scene};
use crate::{ArchiveWorkspace, ExtractionScope, FormWindow, NativeAlertAnswer};

const FIXTURE: &str = "New names.zip";

/// Scene 162: Activity with the extraction selected, whose report lists the
/// changed names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyNewNames {
    pub snapshot_id: String,
    pub archive_name: String,
    /// The title of the window, and the columns of the selected row after
    /// the time: the operation, the archive and the result.
    pub title: String,
    pub row: Vec<String>,
    /// The lines of the report below the list.
    pub report: Vec<String>,
    /// The name of the new folder with the files.
    pub folder: String,
}

impl ArchiveWorkspace {
    /// Extract an archive in the background into a new folder that cannot
    /// have all its names, then open Activity at that extraction. The window
    /// stays open; the next scene closes it.
    pub(crate) fn prepare_new_names_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        let name = Scene::ExtractNewNames.name();
        if let Some(error) = &self.error {
            return Err(format!("{name}: {error}"));
        }
        if self.current.is_some() || self.transition.is_some() {
            return Ok(None);
        }
        let folder = saved_copy.with_file_name(STORAGE_FOLDER);
        let fixture = folder.join(FIXTURE);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            return self.open_storage_fixture(&fixture, context);
        };
        self.capture_open_failure_requested = false;
        let entry = self
            .activity
            .entries()
            .iter()
            .rev()
            .find(|(_, entry)| entry.source.as_ref() == Some(&fixture))
            .map(|(key, entry)| (*key, entry.clone()));
        let Some((key, entry)) = entry else {
            // It gets its entry when it is over, and it runs in the
            // background, where the window stays idle.
            if self.workspace_idle() && self.starts_capture_extraction(Scene::ExtractNewNames) {
                self.review_extraction_parent(ExtractionScope::All, folder, false);
                self.start_extraction(context);
                self.answer_extraction_metadata(NativeAlertAnswer::Action(0), context);
                if !self.detach_extraction() || self.operations.rows().is_empty() {
                    return Err(format!("{name}: the extraction did not start"));
                }
            }
            return Ok(None);
        };
        if !self.form_window_open(FormWindow::Activity) {
            if self.workspace_idle() {
                // The names are at the end of the report.
                crate::forms::show_detail_end(context, true);
                self.open_activity(Some(key));
            }
            return Ok(None);
        }
        let form = self
            .form(FormWindow::Activity, context)
            .ok_or("Activity has no form")?;
        let table = form
            .pages
            .iter()
            .flat_map(|page| &page.rows)
            .find_map(|row| match &row.control {
                Control::Table(table) => Some(table),
                _ => None,
            })
            .ok_or("Activity does not show the operations")?;
        let row = table
            .selected
            .map(|index| &table.rows[index])
            .filter(|row| row.key == key)
            .ok_or_else(|| format!("{name}: Activity does not show the extraction"))?;
        Ok(Some(ReadyScene::NewNames(ReadyNewNames {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: crate::archive_label(&fixture),
            title: form.title.clone(),
            row: row.cells[1..].to_vec(),
            report: row.detail.lines().map(str::to_owned).collect(),
            folder: entry
                .destination
                .as_deref()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        })))
    }
}
