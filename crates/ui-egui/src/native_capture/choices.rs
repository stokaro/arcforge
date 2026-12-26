//! Scene 166: the list of formats in Settings, searched and sorted (#1055).
//! Scene 167: the question before a file that is an archive of another app
//! opens (#1057).
//! Scenes 170 and 171: Ask in the setting for macOS metadata in archives, and
//! the question of an extraction (#1108).

use std::path::Path;
use std::sync::Arc;

use arcforge_core::archive::EntryId;
use arcforge_core::settings::AppleDoublePolicy;
use arcforge_form::{Control, FormEvent, Order};

use super::storage::{EXTRACTION_FOLDER, FINDER_ZIP, STORAGE_FOLDER};
use super::{ArchiveWorkspace, ReadyInputAlert, ReadyScene, Scene, WorkspaceCommand};
use crate::lifecycle::AlertParent;
use crate::open_with::{Application, Applications, ChooserFuture, OpenWith};
use crate::preferences::mac_metadata_policy_name;
use crate::{ExtractionScope, FormWindow, NativeAlertAnswer, RowKey, SettingsPage};

/// The text in the search field of scene 166, and its order: by name, from
/// the last to the first.
const FORMATS_QUERY: &str = "image";
const FORMATS_ORDER: Order = Order {
    column: 0,
    descending: true,
};

/// What the list says while the system looks for an application.
const LOOKING: &str = "…";

/// The harness writes it with the `zip` crate: a ZIP with a text file
/// and an Android app bundle, which is a ZIP too.
const CHOICE_FIXTURE: &str = "Phone backup.zip";
const CHOICE_ENTRY: &str = "Weather.xapk";
/// The runners have no app for `.xapk` files, so the scene has one of its
/// own. It opens nothing: the observer answers Cancel.
const STAND_IN: &str = "App Player";

/// What the list of formats in Settings shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyFormats {
    /// The title of the window.
    pub title: String,
    /// What the search field holds.
    pub search: String,
    /// The title of the sorted column, and whether the last row is first.
    pub sorted_by: String,
    pub descending: bool,
    /// The cells of each row, from the top.
    pub formats: Vec<Vec<String>>,
}

/// The question of scene 167.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyOpenChoice {
    pub snapshot_id: String,
    pub entry: &'static str,
    /// The app that the scene supplies.
    pub stand_in: &'static str,
    pub alert: ReadyInputAlert,
}

/// The setting that scene 170 shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyMetadataSetting {
    /// The title of the window.
    pub title: String,
    pub page: String,
    pub label: String,
    pub options: Vec<String>,
    pub selected: String,
}

struct StandIn;

impl Applications for StandIn {
    fn list(&self, _: &str, _: Option<u16>) -> Result<Vec<Application>, String> {
        Ok(vec![Application {
            id: STAND_IN.into(),
            name: STAND_IN.into(),
            default: true,
            #[cfg(windows)]
            windows_icon: None,
        }])
    }

    fn open(&self, _: &Path, _: &str, _: &Application) -> Result<(), String> {
        Err("the capture has no such app".into())
    }

    fn chooser(&self, _: AlertParent) -> Option<ChooserFuture> {
        None
    }

    fn is_arcforge(&self, _: &Application) -> bool {
        false
    }
}

impl ArchiveWorkspace {
    /// Scene 166: open Settings at Formats, type in the field over the list,
    /// sort by the name and select the first row, as events of the window do.
    pub(super) fn prepare_formats_capture(
        &mut self,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("the list of formats: {error}"));
        }
        if !self.form_window_open(FormWindow::Settings) {
            // The job of the scene before ends first.
            if self.current.is_some() || !self.can_open_settings() || !self.workspace_idle() {
                return Ok(None);
            }
            self.open_settings(Some(SettingsPage::Formats));
            return Ok(None);
        }
        let form = self
            .form(FormWindow::Settings, context)
            .ok_or("Settings has no form")?;
        let page = form.pages.get(form.page).ok_or("Settings has no page")?;
        let (row, table) = page
            .rows
            .iter()
            .find_map(|row| match &row.control {
                Control::Table(table) => Some((row.key, table)),
                _ => None,
            })
            .ok_or("Settings does not show the list of formats")?;
        let search = table
            .search
            .as_ref()
            .ok_or("the list of formats has no search field")?;
        if search.text != FORMATS_QUERY {
            let text = FORMATS_QUERY.into();
            self.apply_form_event(
                FormWindow::Settings,
                FormEvent::Search { row, text },
                context,
            );
            return Ok(None);
        }
        if table.order != Some(FORMATS_ORDER) {
            let order = FORMATS_ORDER;
            self.apply_form_event(
                FormWindow::Settings,
                FormEvent::Sort { row, order },
                context,
            );
            return Ok(None);
        }
        // The rows as the window shows them, once the system has said which
        // application opens each of them.
        let shown = table.matching(&search.text);
        let shown = || shown.iter().map(|&index| &table.rows[index]);
        if shown().any(|row| row.cells.iter().any(|cell| cell == LOOKING)) {
            return Ok(None);
        }
        // The details of the first row show below the list.
        if table.selected.is_none() {
            let item = shown().next().map(|row| row.key);
            if item.is_none() {
                return Err(format!("no format matches {FORMATS_QUERY}"));
            }
            self.apply_form_event(
                FormWindow::Settings,
                FormEvent::Select { row, item },
                context,
            );
            return Ok(None);
        }
        let first = FORMATS_ORDER.column;
        Ok(Some(ReadyScene::Formats(ReadyFormats {
            title: form.title.clone(),
            search: search.text.clone(),
            sorted_by: table.columns[first].title.clone(),
            descending: FORMATS_ORDER.descending,
            formats: shown().map(|row| row.cells.clone()).collect(),
        })))
    }

    /// Scene 167: open the file of another app with Go > Open, which does
    /// what a double-click does, and leave the question to the platform.
    pub(super) fn prepare_open_choice_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.form_window_open(FormWindow::Settings) {
            self.close_every_form();
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("{CHOICE_ENTRY}: {error}"));
        }
        if self.current.is_some() {
            return Ok(None);
        }
        let fixture = saved_copy.with_file_name(CHOICE_FIXTURE);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            if self.has_unsaved_changes() {
                return Err(format!("{CHOICE_FIXTURE} must replace a clean document"));
            }
            self.open(fixture, context);
            return Ok(None);
        };
        if self.levels.is_nested() {
            return Err(format!("{CHOICE_ENTRY} opened without a question"));
        }
        if let Some(alert) = self.capture_open_choice_alert() {
            return Ok(Some(ReadyScene::OpenChoice(ReadyOpenChoice {
                snapshot_id: document.snapshot.id.clone(),
                entry: CHOICE_ENTRY,
                stand_in: STAND_IN,
                alert: alert.into(),
            })));
        }
        if self.open_choice.is_some() || !self.workspace_idle() {
            return Ok(None);
        }
        let entry: EntryId = document
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == CHOICE_ENTRY)
            .ok_or_else(|| format!("{CHOICE_FIXTURE} lacks {CHOICE_ENTRY}"))?
            .id;
        if self.selected != Some(entry) || self.selection_count() != 1 {
            self.select_row_key(&RowKey::Entry(entry), egui::Modifiers::NONE, context);
            return Ok(None);
        }
        if self.capture_applications.is_none() {
            self.capture_applications = Some(self.open_with.take());
            self.set_applications(Arc::new(StandIn));
        }
        self.dispatch_command(WorkspaceCommand::OpenSelectedFolder, context);
        Ok(None)
    }

    /// Scene 170: open Settings at Extracting and choose Ask, as a user does.
    pub(crate) fn prepare_metadata_setting_capture(
        &mut self,
        context: &egui::Context,
    ) -> Result<Option<ReadyScene>, String> {
        if let Some(error) = &self.error {
            return Err(format!("the setting for macOS metadata: {error}"));
        }
        if !self.form_window_open(FormWindow::Settings) {
            // The job of the scene before ends first.
            if self.current.is_some() || !self.can_open_settings() || !self.workspace_idle() {
                return Ok(None);
            }
            self.open_settings(Some(SettingsPage::Extracting));
            return Ok(None);
        }
        let form = self
            .form(FormWindow::Settings, context)
            .ok_or("Settings has no form")?;
        let page = form.pages.get(form.page).ok_or("Settings has no page")?;
        let ask = mac_metadata_policy_name(AppleDoublePolicy::Ask);
        let (row, options, selected) = page
            .rows
            .iter()
            .find_map(|row| match &row.control {
                Control::Choice { options, selected } if options.contains(&ask) => {
                    Some((row, options, *selected))
                }
                _ => None,
            })
            .ok_or("Settings does not offer to ask about macOS metadata")?;
        if options[selected] != ask {
            let option = options.iter().position(|option| *option == ask);
            self.apply_form_event(
                FormWindow::Settings,
                FormEvent::Choose {
                    row: row.key,
                    option: option.unwrap_or_default(),
                },
                context,
            );
            return Ok(None);
        }
        Ok(Some(ReadyScene::MetadataSetting(ReadyMetadataSetting {
            title: form.title.clone(),
            page: page.title.clone(),
            label: row.label.clone(),
            options: options.clone(),
            selected: ask,
        })))
    }

    /// Scene 171: extract all of the Finder ZIP, and leave the question about
    /// its macOS metadata to the platform.
    pub(crate) fn prepare_metadata_question_capture(
        &mut self,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        if self.form_window_open(FormWindow::Settings) {
            self.close_every_form();
            return Ok(None);
        }
        if let Some(error) = &self.error {
            return Err(format!("the question about macOS metadata: {error}"));
        }
        if self.current.is_some() {
            return Ok(None);
        }
        let folder = saved_copy.with_file_name(STORAGE_FOLDER);
        let fixture = folder.join(FINDER_ZIP);
        let Some(document) = self
            .document
            .clone()
            .filter(|document| document.snapshot.path() == fixture)
        else {
            return self.open_storage_fixture(&fixture, context);
        };
        self.capture_open_failure_requested = false;
        if self.apple_double_policy != AppleDoublePolicy::Ask {
            return Err("scene 170 did not choose Ask".into());
        }
        if !self.extraction.open {
            if self.starts_capture_extraction(Scene::MacMetadataQuestion) {
                let destination = folder.join(EXTRACTION_FOLDER);
                self.review_extraction_parent(ExtractionScope::All, destination, false);
                self.start_extraction(context);
                // Extract, in the review that comes first.
                self.answer_extraction_metadata(NativeAlertAnswer::Action(0), context);
            }
            return Ok(None);
        }
        Ok(self
            .capture_extraction_metadata_alert()
            .map(|alert| ReadyScene::MetadataQuestion {
                snapshot_id: document.snapshot.id.clone(),
                alert: alert.into(),
            }))
    }

    /// The setting and the options of the extraction are as before after
    /// scene 171. False while its question or its job is still there.
    pub(crate) fn capture_metadata_question_closed(
        &mut self,
        scene: Scene,
        context: &egui::Context,
    ) -> bool {
        if matches!(
            scene,
            Scene::MacMetadataSetting | Scene::MacMetadataQuestion
        ) || self.apple_double_policy != AppleDoublePolicy::Ask
        {
            return true;
        }
        if self.extraction.metadata_review.is_some() || self.extraction.held.is_some() {
            return false;
        }
        self.close_extraction_sheet();
        self.set_apple_double_policy(AppleDoublePolicy::default(), context);
        true
    }

    /// The apps of the system come back after scene 167. False while its
    /// question is still on the screen.
    pub(super) fn capture_open_choice_closed(&mut self, scene: Option<Scene>) -> bool {
        if scene == Some(Scene::OpenChoice) {
            return true;
        }
        if self.open_choice.is_some() {
            return false;
        }
        if let Some(applications) = self.capture_applications.take() {
            self.open_with = applications;
        }
        true
    }
}

/// The applications of the system while scene 167 has its own.
pub(crate) type SetAside = Option<Option<OpenWith>>;
