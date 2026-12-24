//! The review of names that the destination cannot use (#990).

use std::path::Path;

use super::storage::STORAGE_FOLDER;
use super::{ReadyScene, Scene};
use crate::{ArchiveWorkspace, ExtractionScope, ExtractionState, NativeAlertAnswer};

const FIXTURE: &str = "New names.zip";

/// Scene 162: the list with the new names, already chosen.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyNewNames {
    pub snapshot_id: String,
    pub archive_name: String,
    pub heading: String,
    /// The path, the reason and the choice of each row.
    pub rows: Vec<[String; 3]>,
    pub chosen: usize,
    pub nothing_written: bool,
}

impl ArchiveWorkspace {
    /// Extract an archive into a new folder that cannot have all its names.
    /// The list stays open; the next scene closes it.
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
        if !self.extraction.open {
            self.review_extraction_parent(ExtractionScope::All, folder, false);
            self.start_extraction(context);
            self.answer_extraction_metadata(NativeAlertAnswer::Action(0), context);
            if !self.extraction_active() {
                return Err(format!("{name}: the extraction did not start"));
            }
            return Ok(None);
        }
        let attached = self.native_extraction_conflicts_attached;
        let conflicts = match &self.extraction.state {
            ExtractionState::Conflicts(conflicts) => conflicts,
            ExtractionState::Editing | ExtractionState::Running { .. } => return Ok(None),
            _ => return Err(format!("{name}: the extraction did not list the names")),
        };
        let view = conflicts.native_rows(0);
        let rows = (0..view.count)
            .filter_map(|index| view.row(index))
            .map(|row| {
                let choice = row.choice.map_or("", |choice| {
                    crate::extraction_choice_label(choice, row.new_name)
                });
                [row.path, row.reason.into(), choice.into()]
            })
            .collect();
        let chosen = conflicts.chosen();
        let destination = self.extraction.target();
        let heading = crate::extract_into::conflict_heading(
            view.count,
            conflicts.name_count(),
            &crate::extract_into::folder_name(&destination),
        );
        if !attached && !self.extraction_sheet_settled(context) {
            return Ok(None);
        }
        Ok(Some(ReadyScene::NewNames(ReadyNewNames {
            snapshot_id: document.snapshot.id.clone(),
            archive_name: crate::archive_label(&fixture),
            heading,
            rows,
            chosen,
            nothing_written: !destination.exists(),
        })))
    }
}
