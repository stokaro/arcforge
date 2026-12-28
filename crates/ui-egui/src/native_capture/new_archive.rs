//! The pages of New Archive (#1124), each driven with the events that its
//! window sends: once in the light appearance, once in the dark one with
//! other choices. The results are opened as after any New Archive.

use std::path::{Path, PathBuf};

use arcforge_form::{Control, Form, FormEvent, Page, Table};

use crate::FormWindow;
use crate::new_archive::{Step, page_button as button, page_key as key};

use super::{
    ADD_INPUT, Appearance, ArchiveWorkspace, DEMO_FIXTURE, Decision, ReadyInputAlert,
    ReadyNewArchive, ReadyScene, ReadyStream, SAVE_REVIEW_EXPIRED, SAVE_REVIEW_RENAMED_ENTRY,
    Scene, Transition, WorkspaceCommand,
};

/// A file that is in the folder before the first scene.
const OCCUPIED_NAME: &str = "Occupied.zip";
const CREATED_ARCHIVE: &str = "Meeting Pack.zip";
pub(super) const CREATED_STREAM: &str = "Agenda.txt.xz";
/// The folder the harness writes for the scenes with several files.
pub(super) const RAR_INPUT: &str = "Station Log";
/// The folder the harness writes with `readme.txt`, a link `latest` to it
/// and a link `hosts` to an absolute path (#867).
pub(super) const LINK_INPUT: &str = "Linked Notes";

/// The window of New Archive as the platform was asked to show it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyAssistant {
    pub window_title: String,
    /// The step on screen and its question.
    pub step: String,
    pub question: String,
    /// The steps with the words under each.
    pub steps: Vec<(String, String)>,
    /// Every text of the page, in its order.
    pub texts: Vec<String>,
    /// What is chosen on the page: the option of each choice, and the
    /// label of each box that is checked.
    pub chosen: Vec<String>,
    /// The line beside the buttons.
    pub status: String,
    pub finish: String,
    pub can_finish: bool,
}

/// What a user does before a scene is ready.
enum Do {
    Page(Step),
    /// The option, stop or row with this title.
    Choose(u16, &'static str),
    Toggle(u16, bool),
    Type(u16, &'static str),
    Remove(&'static str),
    Finish,
}

impl Scene {
    /// The scene shows a page of New Archive.
    pub fn shows_assistant(self) -> bool {
        matches!(
            self,
            Self::NewArchiveSimple
                | Self::NewArchiveFiles
                | Self::NewArchivePurpose
                | Self::NewArchiveCompression
                | Self::NewArchiveProtection
                | Self::NewArchiveParts
                | Self::NewArchiveSave
                | Self::NewArchiveNameTaken
                | Self::NewArchiveEach
                | Self::NewArchiveRecovery
                | Self::NewArchiveAdvanced
                | Self::DarkNewArchiveFiles
                | Self::DarkNewArchivePurpose
                | Self::DarkNewArchiveCompression
                | Self::DarkNewArchiveProtection
                | Self::DarkNewArchiveParts
                | Self::DarkNewArchiveSave
                | Self::ArchiveFromCollection
        )
    }

    /// The scene needs what New Archive has, or what it made.
    fn uses_assistant(self) -> bool {
        self.shows_assistant()
            || matches!(
                self,
                Self::NewArchiveCreated | Self::NewStreamCreated | Self::EditorCreated
            )
    }

    /// The files with which the scene opens New Archive. The other scenes
    /// go on in the window of the scene before.
    fn assistant_files(self) -> Option<&'static [&'static str]> {
        match self {
            Self::NewArchiveSimple => Some(&[ADD_INPUT, RAR_INPUT, LINK_INPUT]),
            Self::NewStreamCreated => Some(&[ADD_INPUT]),
            Self::NewArchiveEach | Self::DarkNewArchiveFiles => Some(&[ADD_INPUT, RAR_INPUT]),
            Self::NewArchiveRecovery => Some(&[RAR_INPUT]),
            _ => None,
        }
    }

    fn assistant_steps(self) -> &'static [Do] {
        use Do::{Choose, Finish, Page, Remove, Toggle, Type};
        match self {
            Self::NewArchiveFiles => &[Page(Step::Files)],
            Self::NewArchivePurpose => &[
                Page(Step::Purpose),
                Choose(key::PURPOSE, "Send it to anyone"),
            ],
            Self::NewArchiveCompression => &[Page(Step::Compression)],
            Self::NewArchiveProtection => &[
                Page(Step::Protection),
                Choose(key::PROTECT, "A password for the files"),
            ],
            Self::NewArchiveParts => &[
                Choose(key::PROTECT, "No password"),
                Page(Step::Parts),
                Choose(key::PARTS, "Several parts"),
                Choose(key::PART_SIZE, "10 MB (mail)"),
            ],
            Self::NewArchiveSave => &[Choose(key::PARTS, "One file"), Page(Step::Save)],
            Self::NewArchiveNameTaken => &[Type(key::NAME, OCCUPIED_NAME), Finish],
            Self::NewArchiveCreated => &[
                Page(Step::Files),
                Remove(RAR_INPUT),
                Remove(LINK_INPUT),
                Page(Step::Compression),
                Choose(key::LEVEL, "No compression"),
                Page(Step::Save),
                Type(key::NAME, CREATED_ARCHIVE),
                Finish,
            ],
            Self::NewStreamCreated => &[
                Page(Step::Purpose),
                Choose(key::PURPOSE, "I choose the format myself"),
                Choose(key::KINDS, "XZ file"),
                Page(Step::Compression),
                Choose(key::LEVEL, "Fastest"),
                Finish,
            ],
            Self::NewArchiveEach => &[
                Page(Step::Save),
                Toggle(key::EACH, true),
                Page(Step::Purpose),
                Choose(key::PURPOSE, "I choose the format myself"),
                Choose(key::KINDS, "gzip file"),
                Page(Step::Save),
            ],
            Self::NewArchiveRecovery => &[
                Page(Step::Purpose),
                Choose(key::PURPOSE, "A backup that can be repaired"),
                Page(Step::Parts),
                Choose(key::PARTS, "Several parts"),
                Choose(key::RECOVERY, "5%"),
                Choose(key::SPARE, "10% of the parts"),
            ],
            Self::NewArchiveAdvanced => &[
                Choose(key::PARTS, "One file"),
                Page(Step::Compression),
                Choose(key::LEVEL, "Normal"),
                Toggle(key::ADVANCED, true),
                Choose(key::RAR, "RAR 4"),
                Toggle(key::SOLID, true),
            ],
            Self::DarkNewArchiveFiles => &[
                Page(Step::Purpose),
                Choose(key::PURPOSE, "As small as possible"),
                Page(Step::Files),
            ],
            Self::DarkNewArchivePurpose => &[Page(Step::Purpose)],
            Self::DarkNewArchiveCompression => &[
                Page(Step::Compression),
                Choose(key::LEVEL, "Smallest"),
                Toggle(key::ADVANCED, true),
            ],
            Self::DarkNewArchiveProtection => &[
                Page(Step::Protection),
                Choose(key::PROTECT, "A password for the files and their names"),
            ],
            Self::DarkNewArchiveParts => &[
                Choose(key::PROTECT, "No password"),
                Page(Step::Parts),
                Choose(key::PARTS, "Several parts"),
            ],
            Self::DarkNewArchiveSave => &[Page(Step::Save)],
            _ => &[],
        }
    }

    /// The archive behind New Archive, and whether it has staged edits.
    fn assistant_document(self) -> (&'static str, bool) {
        match self {
            Self::NewStreamCreated => (CREATED_ARCHIVE, false),
            Self::NewArchiveEach => (CREATED_STREAM, false),
            Self::NewArchiveRecovery | Self::NewArchiveAdvanced => (super::rar::RAR_FIXTURE, false),
            scene if scene.is_dark() => (super::rar::TAR_FIXTURE, false),
            _ => (DEMO_FIXTURE, true),
        }
    }
}

/// Every text of a page, as a reader of the screen finds it.
fn texts(page: &Page) -> Vec<String> {
    let mut texts = Vec::new();
    for row in &page.rows {
        texts.push(row.label.clone());
        match &row.control {
            Control::Radio { options, .. } => {
                for option in options {
                    texts.extend([option.title.clone(), option.detail.clone()]);
                }
            }
            Control::Scale {
                stops,
                selected,
                ends,
            } => {
                texts.extend(stops.get(*selected).cloned());
                texts.extend(ends.clone());
            }
            Control::Choice { options, selected } => texts.extend(options.get(*selected).cloned()),
            Control::Text { value, .. } => texts.push(value.clone()),
            Control::Button { title, .. } => texts.push(title.clone()),
            Control::Note { button, .. } => texts.extend(button.clone()),
            Control::NewPassword(password) => {
                texts.extend([
                    password.field.clone(),
                    password.repeat.clone(),
                    password.reveal.clone(),
                    password.suggest.clone(),
                ]);
            }
            Control::Table(table) => texts.extend(table_texts(table)),
            _ => {}
        }
        texts.push(row.detail.clone());
    }
    texts.retain(|text| !text.is_empty());
    texts
}

fn table_texts(table: &Table) -> Vec<String> {
    let mut texts = table.filters.clone();
    texts.extend(table.columns.iter().map(|column| column.title.clone()));
    texts.extend(table.rows.iter().flat_map(|row| row.cells.clone()));
    texts.extend(table.buttons.iter().map(|button| button.title.clone()));
    texts
}

fn chosen(page: &Page) -> Vec<String> {
    let choice = |row: &arcforge_form::Row| match &row.control {
        Control::Radio { options, selected } => Some(options.get((*selected)?)?.title.clone()),
        Control::Scale {
            stops, selected, ..
        } => stops.get(*selected).cloned(),
        Control::Choice { options, selected } => options.get(*selected).cloned(),
        Control::Toggle(true) | Control::Disclosure(true) => Some(row.label.clone()),
        Control::Table(table) => {
            let row = table.rows.get(table.selected?)?;
            row.cells.first().cloned()
        }
        _ => None,
    };
    page.rows.iter().filter_map(choice).collect()
}

impl ArchiveWorkspace {
    fn assistant_event(&mut self, event: FormEvent, context: &egui::Context) {
        self.apply_form_event(FormWindow::NewArchive, event, context);
    }

    fn assistant_form(&mut self, context: &egui::Context) -> Result<Form, String> {
        self.form(FormWindow::NewArchive, context)
            .ok_or_else(|| "New Archive has no window".into())
    }

    /// Open New Archive with `files` and `folder` as the place to save.
    pub(super) fn open_assistant(
        &mut self,
        files: Vec<PathBuf>,
        folder: &Path,
        context: &egui::Context,
    ) -> Result<(), String> {
        self.dispatch_command(WorkspaceCommand::NewArchive, context);
        if self.transition.as_ref().is_some_and(|pending| {
            pending.transition == Transition::NewArchive && pending.prompt().is_some()
        }) {
            self.answer_transition(Decision::Proceed, context);
        }
        if self.new_archive.is_none() {
            return Err("the New Archive command did not open its window".into());
        }
        self.creation_sources_picked(Some(files));
        self.creation_folder_picked(Some(folder.to_owned()));
        Ok(())
    }

    /// Give the new archive a name and create it.
    pub(super) fn create_from_assistant(
        &mut self,
        name: &'static str,
        context: &egui::Context,
    ) -> Result<(), String> {
        for step in [
            Do::Page(Step::Purpose),
            Do::Choose(key::PURPOSE, "Send it to anyone"),
            Do::Page(Step::Save),
            Do::Type(key::NAME, name),
            Do::Finish,
        ] {
            self.do_in_assistant(&step, context)?;
        }
        Ok(())
    }

    fn do_in_assistant(&mut self, step: &Do, context: &egui::Context) -> Result<(), String> {
        let event = match *step {
            Do::Page(page) => {
                let creation = self.new_archive.as_ref();
                FormEvent::Page(creation.map_or(0, |creation| creation.page_of(page)))
            }
            Do::Toggle(row, on) => FormEvent::Toggle { row, on },
            Do::Type(row, text) => FormEvent::Edit {
                row,
                text: text.into(),
            },
            Do::Finish => FormEvent::Finish,
            Do::Choose(row, title) => self.assistant_choice(row, title, context)?,
            Do::Remove(name) => {
                let item = self.assistant_row(key::FILES, name, context)?;
                FormEvent::TableButton {
                    row: key::FILES,
                    button: button::REMOVE,
                    item: Some(item),
                }
            }
        };
        self.assistant_event(event, context);
        Ok(())
    }

    /// The key of the row of a list that starts with `title`.
    fn assistant_row(
        &mut self,
        row: u16,
        title: &str,
        context: &egui::Context,
    ) -> Result<u32, String> {
        let form = self.assistant_form(context)?;
        let rows = form.pages.iter().flat_map(|page| &page.rows);
        let item = rows
            .filter(|it| it.key == row)
            .filter_map(|it| match &it.control {
                Control::Table(table) => Some(&table.rows),
                _ => None,
            })
            .flatten()
            .find(|it| it.enabled && it.cells.first().is_some_and(|cell| cell == title));
        item.map(|item| item.key)
            .ok_or_else(|| format!("New Archive does not list {title}"))
    }

    fn assistant_choice(
        &mut self,
        row: u16,
        title: &str,
        context: &egui::Context,
    ) -> Result<FormEvent, String> {
        let form = self.assistant_form(context)?;
        let control = form
            .pages
            .iter()
            .flat_map(|page| &page.rows)
            .find(|it| it.key == row && it.enabled)
            .map(|it| &it.control);
        let option = match control {
            Some(Control::Radio { options, .. }) => options
                .iter()
                .position(|option| option.enabled && option.title == title),
            Some(
                Control::Scale { stops: titles, .. }
                | Control::Choice {
                    options: titles, ..
                },
            ) => titles.iter().position(|it| it == title),
            Some(Control::Table(_)) => {
                let item = Some(self.assistant_row(row, title, context)?);
                return Ok(FormEvent::Select { row, item });
            }
            _ => None,
        };
        option
            .map(|option| FormEvent::Choose { row, option })
            .ok_or_else(|| format!("New Archive does not offer {title}"))
    }

    /// New Archive closes before a scene that does not need it, and the
    /// light appearance comes back. False while something still changes.
    pub(super) fn capture_assistant_closed(
        &mut self,
        scene: Option<Scene>,
        context: &egui::Context,
    ) -> bool {
        if scene.is_some_and(Scene::uses_assistant) {
            return true;
        }
        let open = |creation: &crate::new_archive::NewArchive| creation.window_open();
        if self.new_archive.as_ref().is_some_and(open) {
            self.cancel_new_archive();
            return false;
        }
        if scene == Some(Scene::RebuildVolumesCheck) && self.appearance != Appearance::Light {
            self.show_appearance(Appearance::Light, context);
            return false;
        }
        true
    }

    /// The alert about a name that is taken, once it is on screen.
    pub(super) fn capture_creation_alert(&self) -> Option<crate::NativeAlert> {
        self.new_archive
            .as_ref()
            .and_then(|creation| creation.shown_alert(self.appearance))
    }

    /// The page on screen, once the files are read.
    pub(super) fn capture_assistant(
        &mut self,
        context: &egui::Context,
    ) -> Result<Option<ReadyAssistant>, String> {
        let settled = self
            .new_archive
            .as_ref()
            .is_some_and(crate::new_archive::NewArchive::settled);
        if !settled || self.current.is_some() || !self.form_window_open(FormWindow::NewArchive) {
            return Ok(None);
        }
        let form = self.assistant_form(context)?;
        let (page, assistant) = form
            .pages
            .get(form.page)
            .zip(form.assistant.as_ref())
            .ok_or("New Archive has no page")?;
        Ok(Some(ReadyAssistant {
            window_title: form.title.clone(),
            step: page.title.clone(),
            question: page.question.clone(),
            steps: form
                .pages
                .iter()
                .map(|page| (page.title.clone(), page.state.clone()))
                .collect(),
            texts: {
                let mut labels = texts(page);
                if let Some((button, _)) = form.detail_button() {
                    labels.push(button.to_owned());
                }
                labels
            },
            chosen: chosen(page),
            status: assistant.status.clone(),
            finish: assistant.finish.clone(),
            can_finish: assistant.can_finish,
        }))
    }

    /// The scenes of New Archive in front of the archive that the scenes
    /// before opened. It keeps its staged edits until a new archive opens.
    pub(super) fn prepare_assistant_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        // On macOS nothing comes between the save review that expired and the
        // first page, so its message is still there. Any other one is an
        // error of this scene.
        if scene == Scene::NewArchiveSimple
            && self.new_archive.is_none()
            && self.error.as_deref() == Some(SAVE_REVIEW_EXPIRED)
        {
            self.error = None;
        }
        if let Some(error) = &self.error {
            return Err(format!("{}: {error}", scene.name()));
        }
        let appearance = if scene.is_dark() {
            Appearance::Dark
        } else {
            Appearance::Light
        };
        if self.appearance != appearance {
            self.show_appearance(appearance, context);
            return Ok(None);
        }
        if context.global_style().visuals.dark_mode != scene.is_dark() {
            return Ok(None);
        }
        let (staged_path, document) = self.assistant_background(scene, saved_copy)?;
        let opens = scene.assistant_files();
        if self.new_archive.is_none() {
            let files = opens.ok_or_else(|| {
                format!(
                    "New Archive closed before {}: {}",
                    scene.name(),
                    self.status
                )
            })?;
            if self.current.is_some() || !self.workspace_idle() {
                return Ok(None);
            }
            let folder = saved_copy.with_file_name("");
            let files = files.iter().map(|file| folder.join(file)).collect();
            self.open_assistant(files, &folder, context)?;
            return Ok(None);
        }
        if !self.assistant_did(scene, context)? {
            return Ok(None);
        }
        let mut assistant = None;
        let mut alert = None;
        if scene == Scene::NewArchiveNameTaken {
            let Some(shown) = self.capture_creation_alert() else {
                return Ok(None);
            };
            alert = Some(ReadyInputAlert::from(shown));
        } else {
            assistant = self.capture_assistant(context)?;
            if assistant.is_none() {
                return Ok(None);
            }
        }
        Ok(Some(ReadyScene::NewArchive(ReadyNewArchive {
            archive_name: super::super::archive_label(&document.0),
            snapshot_id: document.1,
            document_dirty: self.has_unsaved_changes(),
            staged_path,
            alert,
            assistant,
            error: None,
            status: self.status.clone(),
            stream: None,
        })))
    }

    /// Do what the scene needs, once. True when that was in an earlier
    /// frame, so the window has its answer.
    fn assistant_did(&mut self, scene: Scene, context: &egui::Context) -> Result<bool, String> {
        let Some(creation) = &mut self.new_archive else {
            return Ok(false);
        };
        // The answer to an alert comes first, and so do the files.
        if !creation.captured.contains(&scene) {
            if !creation.settled() {
                return Ok(false);
            }
            creation.captured.push(scene);
            for step in scene.assistant_steps() {
                self.do_in_assistant(step, context)?;
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// Check the archive behind the window, and return its staged edit, its
    /// path and its snapshot.
    #[allow(clippy::type_complexity)]
    fn assistant_background(
        &self,
        scene: Scene,
        saved_copy: &Path,
    ) -> Result<(Option<&'static str>, (PathBuf, String)), String> {
        let document = self
            .document
            .as_ref()
            .ok_or_else(|| format!("{} has no open document", scene.name()))?;
        let (name, dirty) = scene.assistant_document();
        let path = document.snapshot.path();
        if path != saved_copy.with_file_name(name) || self.has_unsaved_changes() != dirty {
            return Err(format!(
                "{} expected {name} {}",
                scene.name(),
                if dirty {
                    "with its edit"
                } else {
                    "without edits"
                }
            ));
        }
        let found = (path.to_owned(), document.snapshot.id.clone());
        if !dirty {
            return Ok((None, found));
        }
        let changes = document.edits.changes();
        let kept = if cfg!(target_os = "macos") {
            let entries = &document.source.entries;
            let original = entries
                .iter()
                .find(|entry| entry.name.display == "README.txt");
            let renamed = original.and_then(|entry| changes.renamed.get(&entry.id));
            (changes.renamed.len() == 1
                && renamed.is_some_and(|name| name.as_ref() == SAVE_REVIEW_RENAMED_ENTRY))
            .then_some(SAVE_REVIEW_RENAMED_ENTRY)
        } else {
            let added = changes.files.added.get(ADD_INPUT);
            (changes.files.added.len() == 1
                && added.is_some_and(|input| input.source == saved_copy.with_file_name(ADD_INPUT)))
            .then_some(ADD_INPUT)
        };
        let kept = kept.ok_or("New Archive lost the staged edit of the open archive")?;
        Ok((Some(kept), found))
    }

    /// Scenes 60 and 69: Create writes the ZIP or the stream, and it opens
    /// in the place of the archive before.
    pub(super) fn prepare_created_capture(
        &mut self,
        scene: Scene,
        context: &egui::Context,
        saved_copy: &Path,
    ) -> Result<Option<ReadyScene>, String> {
        let is_stream = scene == Scene::NewStreamCreated;
        let name = if is_stream {
            CREATED_STREAM
        } else {
            CREATED_ARCHIVE
        };
        let opened = self.document.as_ref().filter(|document| {
            self.new_archive.is_none()
                && document.snapshot.path() == saved_copy.with_file_name(name)
        });
        let Some(document) = opened.cloned() else {
            if self.new_archive.as_ref().is_some_and(|it| it.writing()) {
                return Ok(None);
            }
            self.prepare_assistant_capture(scene, context, saved_copy)?;
            return Ok(None);
        };
        if self.current.is_some() {
            return Ok(None);
        }
        let created = format!("Created {name} · 1 entry");
        if self.has_unsaved_changes()
            || document.snapshot.entries.len() != 1
            || document.snapshot.entries[0].name.display != ADD_INPUT
            || self.error.is_some()
            || !self.status.starts_with(&created)
        {
            return Err(format!("New Archive did not open the new {name}"));
        }
        if is_stream {
            if !self.show_inspector {
                self.show_inspector = true;
                return Ok(None);
            }
            if self.inspector_tab != 1 {
                self.dispatch_command(WorkspaceCommand::SelectInspectorTab(1), context);
                return Ok(None);
            }
        }
        if self.capture_row_center(ADD_INPUT).is_none() {
            return Ok(None);
        }
        let stream = is_stream.then(|| {
            let capabilities = document.snapshot.capabilities();
            let entry = &document.snapshot.entries[0];
            ReadyStream {
                provider: capabilities.provider.clone(),
                format: capabilities.format.id.clone(),
                entries: document
                    .snapshot
                    .entries
                    .iter()
                    .map(|entry| entry.name.display.clone())
                    .collect(),
                codec: entry.container.codec.clone(),
                size_recorded: entry.container.size.is_some(),
                inspector_tab: self.inspector_tab,
                inspector_visible: self.show_inspector,
                format_details: document
                    .properties
                    .format_details
                    .iter()
                    .map(|detail| format!("{}: {}", detail.label, detail.value))
                    .collect(),
            }
        });
        Ok(Some(ReadyScene::NewArchive(ReadyNewArchive {
            archive_name: super::super::archive_label(document.snapshot.path()),
            snapshot_id: document.snapshot.id.clone(),
            document_dirty: false,
            staged_path: None,
            alert: None,
            assistant: None,
            error: None,
            status: self.status.clone(),
            stream,
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On macOS the first page comes right after the save review that expired.
    #[test]
    fn the_first_page_starts_without_the_message_of_the_scene_before() {
        let context = egui::Context::default();
        context.set_visuals(egui::Visuals::light());
        let mut workspace = ArchiveWorkspace {
            appearance: Appearance::Light,
            ..ArchiveWorkspace::default()
        };
        let mut prepare = |error: &str, scene| {
            workspace.error = Some(error.into());
            workspace
                .prepare_assistant_capture(scene, &context, Path::new("saved.zip"))
                .unwrap_err()
        };
        let said = prepare(SAVE_REVIEW_EXPIRED, Scene::NewArchiveSimple);
        assert!(said.contains("has no open document"), "{said}");
        // Every other message is one of the scene, and so is this one later.
        let said = prepare("The disk is full.", Scene::NewArchiveSimple);
        assert!(said.contains("The disk is full."), "{said}");
        let said = prepare(SAVE_REVIEW_EXPIRED, Scene::NewArchivePurpose);
        assert!(said.contains("expired"), "{said}");
    }
}
