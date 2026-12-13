//! Scenes 115 to 117: an archive inside another opens in the same window
//! (#54). Scene 115 holds the copy of the entry while it runs, scene 116
//! shows the child in one of its folders with its path and Info, and scene
//! 117 shows the parent again after Back, with the entry selected. Scenes
//! 130 and 131 show the staged replacement and the separately saved parent.

use std::path::Path;

use super::{ArchiveWorkspace, ReadyScene, Scene, WorkspaceCommand};

/// The harness writes it with the `zip` crate: two ZIPs in its Releases
/// folder, the first with a 6 MiB file, so its copy reports part way.
pub(super) const NESTED_FIXTURE: &str = "Project files.zip";
const RELEASES: &str = "Releases/";
const INNER_ENTRY: &str = "Releases/Field Notes 1.0.zip";
/// The child's folder scene 116 shows.
const INNER_FOLDER: &str = "Notes/";
const CHILD_COPY: &str = "Field Notes edited.zip";
const PARENT_COPY: &str = "Project files edited.zip";

/// What scenes 115 to 117 show of the window and its levels.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyNested {
    /// The file the window opened.
    pub file_name: String,
    pub snapshot_id: String,
    /// The levels behind the one shown: 0 for the file itself.
    pub depth: usize,
    /// The macOS window title and subtitle, as the shell is given them.
    pub title: String,
    pub subtitle: String,
    /// The title on Windows and Linux.
    pub window_title: String,
    pub folder: Option<String>,
    /// The path bar's components, outermost first, and the selected item.
    pub path: Vec<String>,
    pub selected_entry: Option<String>,
    /// Info's Inside row and the reason the archive is read-only.
    pub inside: Option<String>,
    pub read_only: Option<String>,
    pub can_edit: bool,
    pub staged_inner: bool,
    pub status: String,
    /// A job is running, with Stop shown.
    pub opening: bool,
    /// Scene 115: the bytes copied of the entry's length.
    pub copied: Option<(u64, u64)>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub inspector_tab: u8,
    /// The rows drawn on screen.
    pub visible_rows: Vec<String>,
    pub error: Option<String>,
}

impl ArchiveWorkspace {
    pub(super) fn prepare_nested_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        if self.open_failure.is_some() {
            return Err(format!("{}: {}", scene.name(), self.status));
        }
        // Let the preceding native extraction report dismiss before opening another ZIP.
        if self.extraction.open {
            return Ok(None);
        }
        let fixture = saved_copy.with_file_name(NESTED_FIXTURE);
        if matches!(scene, Scene::NestedStaged | Scene::NestedParentSaved)
            && self.save_review.is_some()
        {
            self.answer_save_review(crate::lifecycle::NativeAlertAnswer::Action(0), context);
            return Ok(None);
        }
        match scene {
            Scene::NestedOpenProgress => self.prepare_nested_progress(context, &fixture),
            Scene::NestedArchive => self.prepare_nested_child(context, &fixture),
            Scene::NestedReturn => self.prepare_nested_return(context, &fixture),
            Scene::NestedStaged => self.prepare_nested_staged(context, &fixture),
            Scene::NestedParentSaved => self.prepare_nested_parent_save(context, &fixture),
            _ => unreachable!("not a nested archive scene"),
        }
    }

    /// Scene 115: open `NESTED_FIXTURE` in place of scene 111's clean
    /// copy, show Releases with the inner ZIP selected, choose Go > Open
    /// and hold the copy after its first report with bytes copied.
    fn prepare_nested_progress(
        &mut self,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(hold) = self.capture_nested_hold.clone() {
            let Some(sample) = hold.held() else {
                if self.current.is_none() {
                    return Err(format!("{INNER_ENTRY} was not copied: {}", self.status));
                }
                return Ok(None);
            };
            // The held report is the copy's latest, which the next poll
            // puts on the status line.
            if self.current.is_none() || self.status != crate::open_progress_status(&sample) {
                return Ok(None);
            }
            let total = sample.total_bytes.ok_or("the copy has no length")?;
            return self.ready_nested(fixture, Some((sample.bytes, total)));
        }
        if self.current.is_some() {
            return Ok(None);
        }
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            if self.has_unsaved_changes() {
                return Err(format!("{NESTED_FIXTURE} must replace a clean document"));
            }
            self.open(fixture.to_path_buf(), context);
            return Ok(None);
        };
        if self.levels.is_nested() || document.edits.is_dirty() {
            return Err(format!("{NESTED_FIXTURE} must be open as a clean file"));
        }
        if self.folder.as_deref() != Some(RELEASES) {
            self.navigate(Some(RELEASES.into()), context);
            return Ok(None);
        }
        let entry = document
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == INNER_ENTRY)
            .ok_or_else(|| format!("{NESTED_FIXTURE} lacks {INNER_ENTRY}"))?
            .id;
        if self.selected != Some(entry) || self.selection_count() != 1 {
            if !self.capture_select_row_path(INNER_ENTRY) {
                return Err(format!("{INNER_ENTRY} is not in the rows"));
            }
            return Ok(None);
        }
        if !self.show_inspector {
            self.show_inspector = true;
            return Ok(None);
        }
        if self.inspector_tab != 0 {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(0), context);
            return Ok(None);
        }
        if self.capture_row_center(INNER_ENTRY).is_none() {
            return Ok(None);
        }
        self.capture_nested_hold = Some(crate::jobs::open_hold::arm_copy(fixture, INNER_ENTRY));
        self.dispatch_command(WorkspaceCommand::OpenSelectedFolder, context);
        if self.nested_opening.is_none() {
            return Err(format!(
                "Go > Open did not open {INNER_ENTRY}: {}",
                self.status
            ));
        }
        Ok(None)
    }

    /// Scene 116: the copy goes on and the child opens; it shows its Notes
    /// folder with nothing selected and Info, which says where it is.
    fn prepare_nested_child(
        &mut self,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        if self.levels.depth() != 1 {
            return Err(format!(
                "{INNER_ENTRY} did not open in the window: {}",
                self.status
            ));
        }
        if self.folder.as_deref() != Some(INNER_FOLDER) {
            self.navigate(Some(INNER_FOLDER.into()), context);
            return Ok(None);
        }
        if self.selection_count() != 0 || self.selected_folder.is_some() {
            self.clear_selection();
            return Ok(None);
        }
        if self.inspector_tab != 1 {
            self.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), context);
            return Ok(None);
        }
        if self.capture_rows.is_empty() {
            return Ok(None);
        }
        self.ready_nested(fixture, None)
    }

    /// Scene 117: Back to the child's root, then Back to the parent, in
    /// Releases with the inner ZIP selected and its File tab, as scene 115
    /// left it.
    fn prepare_nested_return(
        &mut self,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        if self.levels.is_nested() {
            if !self.toolbar_state().can_go_back {
                return Err("Back is not available inside the child".into());
            }
            self.dispatch_command(WorkspaceCommand::GoBack, context);
            return Ok(None);
        }
        let document = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
            .ok_or_else(|| format!("Back did not return to {NESTED_FIXTURE}"))?;
        let entry = document
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == INNER_ENTRY)
            .map(|entry| entry.id);
        if self.folder.as_deref() != Some(RELEASES)
            || self.selected != entry
            || self.selection_count() != 1
        {
            return Err(format!(
                "Back did not return to {RELEASES} with {INNER_ENTRY} selected"
            ));
        }
        if self.capture_row_center(INNER_ENTRY).is_none() {
            return Ok(None);
        }
        self.ready_nested(fixture, None)
    }

    fn prepare_nested_staged(
        &mut self,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        let document = self.document.as_ref().ok_or("no nested archive is shown")?;
        if self.levels.is_nested() {
            if document.edits.is_dirty() {
                self.dispatch_command(WorkspaceCommand::Save, context);
                if self.native_picker_request.take() != Some(crate::NativePickerPurpose::SaveAs) {
                    return Err("child Save did not request the destination panel".into());
                }
                self.start_save_as(fixture.with_file_name(CHILD_COPY), context);
            } else {
                let entry = document
                    .snapshot
                    .entries
                    .iter()
                    .find(|entry| entry.name.display == "Notes/Station log.txt")
                    .ok_or("the nested fixture lacks its station log")?
                    .id;
                self.edit(
                    crate::edits::EditAction::Rename {
                        key: crate::RowKey::Entry(entry),
                        name: "Survey log.txt".into(),
                    },
                    context,
                );
            }
            return Ok(None);
        }
        if !document.edits.is_dirty() {
            self.dispatch_command(WorkspaceCommand::GoForward, context);
            return Ok(None);
        }
        if self.capture_row_center(INNER_ENTRY).is_none() {
            return Ok(None);
        }
        self.ready_nested(fixture, None)
    }

    fn prepare_nested_parent_save(
        &mut self,
        context: &egui::Context,
        fixture: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.current.is_some() {
            return Ok(None);
        }
        let output = fixture.with_file_name(PARENT_COPY);
        let document = self
            .document
            .as_ref()
            .ok_or("the parent archive is missing")?;
        if document.snapshot.path() == output {
            if self.capture_rows.is_empty() {
                return Ok(None);
            }
            return self.ready_nested(&output, None);
        }
        if !document.edits.is_dirty() || self.levels.is_nested() {
            return Err("the parent archive has no staged child replacement".into());
        }
        self.dispatch_command(WorkspaceCommand::SaveAs, context);
        if self.native_picker_request.take() != Some(crate::NativePickerPurpose::SaveAs) {
            return Err("parent Save As did not request the destination panel".into());
        }
        self.start_save_as(output, context);
        Ok(None)
    }

    fn ready_nested(
        &self,
        fixture: &Path,
        copied: Option<(u64, u64)>,
    ) -> Result<Option<ReadyScene>, String> {
        let document = self.document.as_ref().ok_or("no archive is shown")?;
        let state = self.toolbar_state();
        let (items, leaf) = self.path_items(usize::MAX).unwrap_or_default();
        let mut path: Vec<String> = items.into_iter().map(|item| item.label).collect();
        path.extend(leaf);
        let location = document.snapshot.location.as_ref();
        Ok(Some(ReadyScene::Nested(ReadyNested {
            file_name: super::super::archive_label(fixture),
            snapshot_id: document.snapshot.id.clone(),
            depth: self.levels.depth(),
            title: state.title,
            subtitle: state.subtitle,
            window_title: self.portable_window_title(),
            folder: self.folder.clone(),
            path,
            selected_entry: self
                .selected
                .and_then(|id| document.snapshot.entry(id))
                .map(|entry| entry.name.display.clone()),
            inside: location
                .filter(|location| location.is_nested())
                .map(|location| location.nesting_path(" › ")),
            read_only: document.snapshot.capabilities().read_only.clone(),
            can_edit: state.can_add,
            staged_inner: document.snapshot.entries.iter().any(|entry| {
                entry.name.display == INNER_ENTRY
                    && document.edits.files().replaced.contains_key(&entry.id)
            }),
            status: self.status.clone(),
            opening: self.current.is_some(),
            copied,
            can_go_back: state.can_go_back,
            can_go_forward: state.can_go_forward,
            inspector_tab: self.inspector_tab,
            visible_rows: self
                .capture_rows
                .iter()
                .map(|(path, _)| path.clone())
                .collect(),
            error: self.error.clone(),
        })))
    }

    /// Let scene 115's copy go on.
    pub(super) fn release_nested_hold(&mut self) {
        if let Some(hold) = self.capture_nested_hold.take() {
            hold.release();
        }
    }
}
