//! The Presets page of Settings (#48), and what it does outside the window:
//! the system's panels, preset files and the credential store.
//!
//! Files are read and written on a thread of their own, as the credential
//! store is used. Reading a file runs nothing, and an imported preset does
//! not run its programs until the user allows them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::BuildVariant;
use arcforge_core::archive::credentials::{CredentialId, CredentialKey};
use arcforge_core::archive::escape_display;
use arcforge_core::archive::preset::{CreatePreset, ExtractPreset, Preset, PresetFile, PresetKind};
use arcforge_core::settings::saved::{Saved, SavedError, SavedList};
use arcforge_form::{Control, Row, Table, TableRow};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::settings::{column, press, row, table_button};
use super::{FormHost, FormWindow, preset, table_key};
use crate::lifecycle::AlertParent;
use crate::password_prompt::{
    Entered, PasswordAnswer, PasswordFuture, PasswordRequest, Retry, new_password_aids,
};
use crate::preferences::{Change, PresetChange};
use crate::{ArchiveWorkspace, NativePickerPurpose, PickerRepaint, appearance, native_path};

#[cfg(target_os = "macos")]
mod import;

pub(super) const LIST: u16 = 100;
pub(super) const IMPORT: u16 = 101;

const NEW: u16 = 1;
const EDIT: u16 = 2;
const DUPLICATE: u16 = 3;
const REMOVE: u16 = 4;
const EXPORT: u16 = 5;

/// What a path from the system's panel is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PresetPath {
    /// The folder the result goes to.
    Destination,
    /// The folder the sources are moved to.
    Sources,
    Program,
    Import,
    Export,
}

impl PresetPath {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Destination => "Choose the Destination Folder",
            Self::Sources => "Choose a Folder for the Source Files",
            Self::Program => "Choose a Program",
            Self::Import => "Import Presets",
            Self::Export => "Export Preset",
        }
    }
}

pub(super) struct State {
    kind: PresetKind,
    selected: Option<u32>,
    /// What the last import, export or refused change ended with.
    note: Option<String>,
    /// Identifies the picker request in this particular Settings window.
    reading: Option<Arc<()>>,
    review: Option<Box<Review>>,
}

struct Review {
    path: PathBuf,
    file: PresetFile,
    names: Vec<String>,
    before: SavedList<Preset>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            kind: PresetKind::Create,
            selected: None,
            note: None,
            reading: None,
            review: None,
        }
    }
}

impl State {
    pub(super) fn select(&mut self, item: Option<u32>) {
        if self.selected != item {
            self.selected = item;
            self.note = None;
        }
    }

    pub(super) fn filter(&mut self, filter: usize) {
        if let Some(kind) = PresetKind::ALL.get(filter)
            && *kind != self.kind
        {
            *self = Self {
                kind: *kind,
                ..Self::default()
            };
        }
    }
}

/// Work outside the window, and what came of it.
enum Done {
    Read(PathBuf, Result<PresetFile, String>, Option<Arc<()>>),
    Written(PathBuf, Result<(), String>),
    /// The password for the preset is in the store under this name.
    Remembered(String, Result<CredentialId, String>),
    /// A password no preset uses any more.
    Forgotten(Result<(), String>),
}

/// The prompt for a password a preset remembers.
struct Asking {
    preset: String,
    retry: Option<Retry>,
    prompt: Option<(PasswordFuture, Waker)>,
}

#[derive(Default)]
pub(crate) struct PresetWork {
    jobs: Vec<mpsc::Receiver<Done>>,
    asking: Option<Asking>,
    #[cfg(target_os = "macos")]
    reading_import: bool,
    #[cfg(target_os = "macos")]
    review: Option<import::Review>,
    #[cfg(target_os = "macos")]
    saving_import: Option<import::Review>,
}

impl PresetWork {
    #[cfg(target_os = "macos")]
    pub(crate) fn reviewing_import(&self) -> bool {
        self.review.is_some()
    }

    #[cfg(target_os = "macos")]
    fn import_busy(&self) -> bool {
        self.reading_import || self.reviewing_import() || self.saving_import.is_some()
    }

    /// The password prompt is wanted or on screen.
    pub(crate) fn asking(&self) -> bool {
        self.asking.is_some()
    }
}

pub(super) fn key(item: &Saved<Preset>) -> u32 {
    table_key(item.id.bytes())
}

impl ArchiveWorkspace {
    fn selected_preset(&self, state: &State) -> Option<&Saved<Preset>> {
        self.presets
            .items()
            .iter()
            .find(|item| Some(key(item)) == state.selected)
            .filter(|item| self.is_listed(item, state.kind))
    }

    /// A preset this version cannot read is in both lists, with the reason.
    fn is_listed(&self, item: &Saved<Preset>, kind: PresetKind) -> bool {
        item.value
            .as_ref()
            .map_or(true, |preset| preset.kind() == kind)
    }

    pub(super) fn preset_rows(&self, state: &State) -> Vec<Row> {
        let default = self.stored.default_preset_id(state.kind);
        let items: Vec<_> = self
            .presets
            .items()
            .iter()
            .filter(|item| self.is_listed(item, state.kind))
            .collect();
        let selected = items
            .iter()
            .position(|item| Some(key(item)) == state.selected);
        let readable = selected.is_some_and(|at| items[at].value.is_ok());
        let sets = |item: &Saved<Preset>| match &item.value {
            Err(reason) => format!("Cannot be used: {reason}"),
            Ok(preset) => {
                let values: Vec<_> = preset
                    .summary()
                    .into_iter()
                    .filter_map(|value| preset::summary_label(preset, value))
                    .collect();
                if values.is_empty() {
                    "Nothing yet".into()
                } else {
                    values.join(", ")
                }
            }
        };
        vec![
            Row {
                keywords: &["profile", "template", "defaults", "new archive", "extract"],
                ..row(
                    LIST,
                    "Presets",
                    state.note.clone().unwrap_or_else(|| {
                        "Named choices for new archives and for extracting. afc uses them after --preset.".into()
                    }),
                    Control::Table(Table {
                        columns: vec![
                            column("Name", 28),
                            column("Default", 12),
                            column("Drop Bar", 12),
                            column("Sets", 48),
                        ],
                        rows: items
                            .iter()
                            .map(|item| TableRow {
                                key: key(item),
                                cells: vec![
                                    escape_display(&item.name),
                                    if default == Some(item.id.as_str()) {
                                        "Yes".into()
                                    } else {
                                        String::new()
                                    },
                                    if self.stored.in_drop_bar(&item.id) {
                                        "Yes".into()
                                    } else {
                                        String::new()
                                    },
                                    sets(item),
                                ],
                                enabled: item.value.is_ok(),
                                ..TableRow::default()
                            })
                            .collect(),
                        selected,
                        filters: vec!["For new archives".into(), "For extracting".into()],
                        filter: PresetKind::ALL
                            .iter()
                            .position(|kind| *kind == state.kind)
                            .unwrap_or(0),
                        buttons: vec![
                            table_button(NEW, "New…", true),
                            table_button(EDIT, "Edit…", readable),
                            table_button(DUPLICATE, "Duplicate", readable),
                            table_button(REMOVE, "Remove", selected.is_some()),
                            table_button(EXPORT, "Export…", selected.is_some()),
                        ],
                        empty: "You have no preset here.".into(),
                        ..Table::default()
                    }),
                )
            },
            Row {
                keywords: &["json", "file", "share"],
                #[cfg(target_os = "macos")]
                enabled: !self.preset_work.import_busy() && !self.settings_read_only(),
                ..row(
                    IMPORT,
                    "Presets from a file",
                    if BuildVariant::CURRENT.runs_programs() {
                        "Adds the presets of an exported file. Their programs do not run until you allow them."
                    } else {
                        "Adds the presets of an exported file."
                    },
                    press("Import…"),
                )
            },
        ]
    }

    /// Change the presets in this window and in the file.
    pub(crate) fn change_presets(&mut self, change: PresetChange, context: &egui::Context) {
        self.save_setting(Change::Preset(change), context);
        self.presets = self.stored.presets();
    }

    fn note_presets(&mut self, note: String) {
        let settings = self.forms.settings.as_mut();
        if let Some(state) = settings.or(self.forms.return_to.as_mut()) {
            state.presets.note = Some(note.clone());
        }
        self.status = note;
    }

    pub(super) fn press_preset_button(&mut self, pressed: u16, context: &egui::Context) {
        let Some(state) = &self.forms.settings else {
            return;
        };
        let kind = state.presets.kind;
        let selected = self.selected_preset(&state.presets).cloned();
        match (pressed, selected) {
            (NEW, _) => {
                let mut list = self.presets.clone();
                let name = list.free_name(match kind {
                    PresetKind::Create => "New archive",
                    PresetKind::Extract => "Extract",
                });
                let value = match kind {
                    PresetKind::Create => Preset::Create(CreatePreset::default()),
                    PresetKind::Extract => Preset::Extract(ExtractPreset::default()),
                };
                let added = list.add(&name, value);
                let id = added.clone().ok();
                #[cfg(target_os = "macos")]
                if self.appkit_forms()
                    && let Some(item) = id.as_ref().and_then(|id| list.get(id))
                {
                    let mut state = preset::State::new(item.id.clone());
                    state.begin(None, item.clone());
                    self.open_preset_window(state);
                    return;
                }
                self.add_preset(&list, added, None, true, context);
                if let Some(id) = id {
                    self.open_preset(id);
                }
            }
            (EDIT, Some(item)) if item.value.is_ok() => self.open_preset(item.id),
            (DUPLICATE, Some(item)) => {
                let mut list = self.presets.clone();
                let approved = self.stored.preset_programs_approved(&item);
                let copied = list.duplicate(&item.id);
                self.add_preset(&list, copied, Some(item.id), approved, context);
            }
            (REMOVE, Some(item)) => self.remove_preset(&item, context),
            (EXPORT, Some(_)) => self.choose_preset_path(PresetPath::Export),
            _ => {}
        }
    }

    /// Save the new preset of `list` and select it in the window.
    fn add_preset(
        &mut self,
        list: &SavedList<Preset>,
        added: Result<String, SavedError>,
        after: Option<String>,
        approved: bool,
        context: &egui::Context,
    ) {
        let item = match added {
            Ok(id) => list.get(&id),
            Err(error) => return self.note_presets(error.to_string()),
        };
        let Some(item) = item else {
            return;
        };
        self.change_presets(
            PresetChange::Put {
                preset: Box::new(item.clone()),
                after,
                approved,
                fresh_password: None,
            },
            context,
        );
        if let Some(state) = &mut self.forms.settings {
            state.presets.select(Some(key(item)));
        }
    }

    fn remove_preset(&mut self, item: &Saved<Preset>, context: &egui::Context) {
        let Some(state) = &self.forms.settings else {
            return;
        };
        let listed = |workspace: &Self, kind| -> Vec<u32> {
            workspace
                .presets
                .items()
                .iter()
                .filter(|item| workspace.is_listed(item, kind))
                .map(key)
                .collect()
        };
        let kind = state.presets.kind;
        let at = listed(self, kind)
            .iter()
            .position(|other| *other == key(item));
        self.change_presets(PresetChange::Remove(item.id.clone()), context);
        if self
            .forms
            .preset
            .as_ref()
            .is_some_and(|state| state.id == item.id)
        {
            self.forms.close(FormWindow::Preset);
        }
        let left = listed(self, kind);
        let next = at.and_then(|at| left.get(at).or(left.last()).copied());
        if let Some(state) = &mut self.forms.settings {
            state.presets.select(next);
        }
    }

    /// Show the preset `id` in its window, because an operation could not
    /// start with it. Programs that nobody allowed are on its last page.
    pub(crate) fn show_preset_problem(&mut self, id: String, reason: String, unapproved: bool) {
        self.open_preset_window(if unapproved {
            preset::State::at_afterward(id)
        } else {
            preset::State::new(id)
        });
        self.error = Some(reason);
    }

    /// Open the window of the preset `id`. Where Settings holds the archive
    /// window it closes first and comes back afterward.
    pub(super) fn open_preset(&mut self, id: String) {
        self.open_preset_window(preset::State::new(id));
    }

    fn open_preset_window(&mut self, state: preset::State) {
        #[cfg(target_os = "macos")]
        let state = if self.appkit_forms() {
            if self.forms.preset.is_some() {
                self.forms.activate[FormWindow::Preset as usize] = true;
                return;
            }
            let mut state = state;
            if let Some(item) = self.presets.get(&state.id) {
                state.begin(Some(item), item.clone());
            }
            state
        } else {
            state
        };
        if self.forms.is_modal(FormWindow::Settings) && self.forms.settings.is_some() {
            self.forms.return_to = self.forms.settings.take();
            self.forms.waiting_preset = Some(state);
            return;
        }
        if self.forms.preset.is_some() {
            self.forms.activate[FormWindow::Preset as usize] = true;
        }
        self.forms.preset = Some(state);
    }

    /// Ask for a path in the system's panel. It belongs to the window that
    /// asked where that one stays open, and to the archive window otherwise.
    pub(super) fn choose_preset_path(&mut self, purpose: PresetPath) {
        #[cfg(target_os = "macos")]
        if purpose == PresetPath::Import && self.preset_work.import_busy() {
            return;
        }
        if self.native_picker_pending() || self.preset_work.asking() {
            return;
        }
        let from = match purpose {
            PresetPath::Import | PresetPath::Export => FormWindow::Settings,
            _ => FormWindow::Preset,
        };
        let id = match from {
            FormWindow::Settings => self
                .forms
                .settings
                .as_ref()
                .and_then(|state| self.selected_preset(&state.presets))
                .map(|item| item.id.clone()),
            _ => self.forms.preset.as_ref().map(|state| state.id.clone()),
        };
        self.leave_for_a_question(from);
        self.native_picker_request = Some(NativePickerPurpose::Preset {
            purpose,
            id: id.unwrap_or_default(),
        });
    }

    /// The question that follows belongs to `window`, or that window closes
    /// for it and comes back.
    pub(super) fn leave_for_a_question(&mut self, window: FormWindow) {
        if self.forms.is_modal(window) {
            match window {
                FormWindow::Settings => self.forms.return_to = self.forms.settings.take(),
                FormWindow::Preset => self.forms.waiting_preset = self.forms.preset.take(),
                _ => {}
            }
        }
        self.forms.asked_from = (self.forms.host == FormHost::Modeless).then_some(window);
    }

    /// What the panel proposes as the name of an exported file.
    pub(crate) fn preset_file_name(&self, id: &str) -> String {
        let name = self.presets.get(id).map_or("Presets", |item| &item.name);
        let name: String = name
            .chars()
            .map(|character| {
                if character.is_control() || r#"/\:*?"<>|"#.contains(character) {
                    '-'
                } else {
                    character
                }
            })
            .collect();
        format!("{}.json", name.trim().trim_end_matches('.'))
    }

    pub(crate) fn preset_path_picked(
        &mut self,
        purpose: PresetPath,
        id: &str,
        path: PathBuf,
        context: &egui::Context,
    ) {
        match purpose {
            PresetPath::Import => {
                #[cfg(target_os = "macos")]
                if self.preset_work.import_busy() {
                    return;
                }
                #[cfg(target_os = "macos")]
                let pending = self.preset_work.jobs.len();
                let request = if self.windows_workspace {
                    let Some(state) = self
                        .forms
                        .settings
                        .as_mut()
                        .or(self.forms.return_to.as_mut())
                    else {
                        return;
                    };
                    let token = Arc::new(());
                    state.presets.reading = Some(token.clone());
                    Some(token)
                } else {
                    None
                };
                self.preset_job(context, move || {
                    let read = PresetFile::read(&path).map_err(|error| error.to_string());
                    Done::Read(path, read, request)
                });
                #[cfg(target_os = "macos")]
                {
                    self.preset_work.reading_import = self.preset_work.jobs.len() > pending;
                }
            }
            PresetPath::Export => {
                let Some(item) = self.presets.get(id) else {
                    return;
                };
                match PresetFile::export(&[item]) {
                    Ok(text) => self.preset_job(context, move || {
                        let written =
                            PresetFile::write(&path, &text).map_err(|error| error.to_string());
                        Done::Written(path, written)
                    }),
                    Err(error) => {
                        self.note_presets(format!("The preset was not exported: {error}."));
                    }
                }
            }
            PresetPath::Destination | PresetPath::Sources | PresetPath::Program => {
                if purpose != PresetPath::Program {
                    self.keep_folder(path.clone());
                }
                self.preset_path_chosen(id, purpose, path, context);
            }
        }
    }

    fn preset_job(
        &mut self,
        context: &egui::Context,
        work: impl FnOnce() -> Done + Send + 'static,
    ) {
        let (reply, done) = mpsc::channel();
        let repaint = context.clone();
        let started = std::thread::Builder::new()
            .name("arcforge-presets".into())
            .spawn(move || {
                let _ = reply.send(work());
                repaint.request_repaint();
            });
        match started {
            Ok(_) => self.preset_work.jobs.push(done),
            Err(error) => self.note_presets(format!("ArcForge could not start the work: {error}.")),
        }
    }

    pub(crate) fn poll_presets(&mut self, context: &egui::Context) {
        let mut finished = Vec::new();
        self.preset_work.jobs.retain(|job| match job.try_recv() {
            Ok(done) => {
                finished.push(done);
                false
            }
            Err(mpsc::TryRecvError::Empty) => true,
            Err(mpsc::TryRecvError::Disconnected) => false,
        });
        #[cfg(target_os = "macos")]
        if self.preset_work.jobs.is_empty()
            || finished.iter().any(|job| matches!(job, Done::Read(..)))
        {
            self.preset_work.reading_import = false;
        }
        for done in finished {
            match done {
                Done::Read(path, result, request) => {
                    if let Some(token) = &request {
                        let Some(state) = self.forms.settings.as_mut().or(self.forms.return_to.as_mut()) else {
                            continue;
                        };
                        if !state.presets.reading.as_ref().is_some_and(|id| Arc::ptr_eq(id, token)) {
                            continue;
                        }
                        state.presets.reading = None;
                    }
                    match result {
                        Ok(file) => self.import_presets(path, file, request.is_some(), context),
                        Err(reason) => self.note_presets(format!(
                            "Nothing was imported from “{}”: {}.",
                            file_name(&path),
                            escape_display(reason.trim_end_matches('.'))
                        )),
                    }
                }
                Done::Written(path, Ok(())) => self.note_presets(format!(
                    "Exported to “{}”. It has the folders and programs of the preset in it, and no password.",
                    file_name(&path)
                )),
                Done::Written(path, Err(reason)) => self.note_presets(format!(
                    "The preset was not exported to “{}”: {}.",
                    file_name(&path),
                    escape_display(reason.trim_end_matches('.'))
                )),
                Done::Remembered(preset, Ok(id)) => {
                    self.preset_password_kept(&preset, id, context);
                }
                Done::Remembered(_, Err(reason)) => {
                    let store = self.credential_store().map_or("", |store| store.name());
                    eprintln!("arcforge: credential store: {reason}");
                    self.error = Some(format!(
                        "The password was not remembered: {store} cannot be used now. The preset is as it was."
                    ));
                }
                Done::Forgotten(Ok(())) => {}
                Done::Forgotten(Err(reason)) => {
                    eprintln!("arcforge: credential store: {reason}");
                    let store = self.credential_store().map_or("", |store| store.name());
                    self.error = Some(format!(
                        "A password that no preset uses any more is still in {store}, which cannot be used now."
                    ));
                }
            }
        }
    }

    fn import_presets(
        &mut self,
        path: PathBuf,
        file: PresetFile,
        review: bool,
        context: &egui::Context,
    ) {
        let mut settings = self.stored.clone();
        let imported = match settings.import_presets(&file, Default::default()) {
            Ok(imported) => imported,
            Err(error) => {
                return self.note_presets(format!("Nothing was imported: {error}"));
            }
        };
        if review {
            if let Some(state) = self
                .forms
                .settings
                .as_mut()
                .or(self.forms.return_to.as_mut())
            {
                state.presets.review = Some(Box::new(Review {
                    path,
                    file,
                    names: imported.into_iter().map(|item| item.name).collect(),
                    before: self.presets.clone(),
                }));
            }
            return;
        }
        let list = settings.presets();
        #[cfg(target_os = "macos")]
        if self.appkit_forms() {
            return self.review_import(&path, imported, &list, context);
        }
        let mut waits = false;
        for item in imported
            .iter()
            .filter_map(|imported| list.get(&imported.id))
        {
            waits |= !settings.preset_programs_approved(item);
            self.change_presets(
                PresetChange::Put {
                    preset: Box::new(item.clone()),
                    after: None,
                    approved: false,
                    fresh_password: None,
                },
                context,
            );
        }
        let first = imported.first().and_then(|imported| list.get(&imported.id));
        self.imported_presets(&path, &imported, first, waits);
    }

    fn imported_presets(
        &mut self,
        path: &Path,
        imported: &[arcforge_core::settings::ImportedPreset],
        first: Option<&Saved<Preset>>,
        waits: bool,
    ) {
        let settings = self.forms.settings.as_mut();
        if let Some(state) = settings.or(self.forms.return_to.as_mut())
            && let Some(first) = first
        {
            if let Ok(preset) = &first.value {
                state.presets.kind = preset.kind();
            }
            state.presets.select(Some(key(first)));
        }
        let names: Vec<_> = imported
            .iter()
            .take(3)
            .map(|imported| format!("“{}”", escape_display(&imported.name)))
            .collect();
        let more = match imported.len().saturating_sub(names.len()) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        self.note_presets(format!(
            "Imported {}{more} from “{}”.{}",
            names.join(", "),
            file_name(path),
            match (waits, BuildVariant::CURRENT.runs_programs()) {
                (false, _) => "",
                (true, true) => " Allow their programs on the Afterward page before you use them.",
                (true, false) =>
                    " This edition does not run their programs. Remove them on the Afterward page before you use them.",
            }
        ));
    }

    pub(super) fn show_preset_review(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(review) = self
            .forms
            .settings
            .as_ref()
            .and_then(|state| state.presets.review.as_ref())
        else {
            return false;
        };
        let count = review.names.len();
        let action = if count == 1 {
            "Import 1 preset".into()
        } else {
            format!("Import {count} presets")
        };
        let mut cancel = !self.menu_open()
            && ui.input_mut(|input| {
                crate::keys::consume(input, egui::Modifiers::NONE, egui::Key::Escape)
            });
        let mut confirm = false;
        egui::Panel::bottom("preset-import-actions").show(ui, |ui| {
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                cancel |= ui.button("Cancel").clicked();
                confirm = ui
                    .add_enabled(!self.settings_from_newer_version, egui::Button::new(action))
                    .clicked();
            });
            ui.add_space(6.);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Review presets");
                ui.label(appearance::strong(ui, file_name(&review.path)));
                ui.label("Your existing presets stay as they are. ArcForge adds a number to matching names.");
                if review.file.presets.iter().any(|entry| entry.preset.after().is_some_and(|plan| !plan.programs.is_empty())) {
                    ui.label("Imported programs cannot run without your approval on this computer.");
                }
                ui.add_space(8.);
                ui.columns(3, |columns| {
                    for (column, label) in columns.iter_mut().zip(["Name in file", "Type", "Saved as"]) {
                        column.label(appearance::strong(column, label));
                    }
                });
                for (entry, name) in review.file.presets.iter().zip(&review.names) {
                    ui.separator();
                    ui.columns(3, |columns| {
                        columns[0].label(escape_display(&entry.name));
                        columns[1].label(match entry.preset.kind() {
                            PresetKind::Create => "Create",
                            PresetKind::Extract => "Extract",
                        });
                        columns[2].label(escape_display(name));
                    });
                }
            });
        });
        if (cancel || confirm)
            && let Some(review) = self
                .forms
                .settings
                .as_mut()
                .and_then(|state| state.presets.review.take())
        {
            if !cancel {
                // Use the parsed contents the user saw. If the profile changed,
                // show the updated destination names before accepting them.
                let changed = self.presets != review.before;
                self.import_presets(review.path, review.file, changed, ui.ctx());
            }
            ui.ctx().request_repaint();
        }
        true
    }

    pub(super) fn ask_preset_password(&mut self) {
        if self.settings_read_only() || self.native_picker_pending() || self.preset_work.asking() {
            return;
        }
        let Some(id) = self.forms.preset.as_ref().map(|state| state.id.clone()) else {
            return;
        };
        self.leave_for_a_question(FormWindow::Preset);
        self.preset_work.asking = Some(Asking {
            preset: id,
            retry: None,
            prompt: None,
        });
    }

    pub(crate) fn service_preset_password<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(asking) = &mut self.preset_work.asking else {
            return;
        };
        let store = self.credentials.as_ref().map(|store| store.kind());
        let (Some(present), Some(store)) = (&mut self.native_passwords, store) else {
            self.preset_work.asking = None;
            self.error = Some("ArcForge cannot show a password prompt on this desktop.".into());
            return;
        };
        if asking.prompt.is_none() {
            let detail = format!(
                "ArcForge keeps it in {}, and the preset only refers to it. A forgotten password cannot be recovered from an archive.",
                store.name()
            );
            let request = PasswordRequest {
                heading: "Enter a password for this preset.".into(),
                detail: asking.retry.map_or(detail, |retry| retry.text().to_owned()),
                retry: asking.retry.is_some(),
                field: crate::password_prompt::FIELD,
                confirm: Some(crate::password_prompt::CONFIRM),
                accept: crate::password_prompt::ACCEPT,
                cancel: crate::password_prompt::CANCEL,
                appearance: self.appearance,
                close_requested: None,
                remember: None,
                aids: Some(new_password_aids()),
            };
            asking.prompt = Some((
                present(request, AlertParent::of(parent)),
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let Some((future, waker)) = &mut asking.prompt else {
            return;
        };
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        asking.prompt = None;
        if let PasswordAnswer::Unavailable(reason) = &answer {
            eprintln!("arcforge: the password prompt could not be shown: {reason}");
            self.error = Some("ArcForge could not show a password prompt.".into());
        }
        let preset = asking.preset.clone();
        match answer.entered(true) {
            Some(Entered::Empty) => asking.retry = Some(Retry::Empty),
            Some(Entered::Mismatch) => asking.retry = Some(Retry::Mismatch),
            None => self.preset_work.asking = None,
            Some(Entered::Password(password)) => {
                self.preset_work.asking = None;
                if !self.settings_read_only()
                    && let Some(store) = self.credentials.clone()
                {
                    #[cfg(target_os = "macos")]
                    if self.appkit_forms() {
                        self.draft_password(&preset, password);
                        context.request_repaint();
                        return;
                    }
                    self.preset_job(context, move || {
                        let kept = CredentialId::new()
                            .map_err(|error| error.to_string())
                            .and_then(|id| {
                                store
                                    .remember(&CredentialKey::for_preset(&id), &password)
                                    .map(|()| id)
                                    .map_err(|error| error.to_string())
                            });
                        Done::Remembered(preset, kept)
                    });
                }
            }
        }
        context.request_repaint();
    }

    pub(super) fn forget_preset_password(&mut self, id: CredentialId) {
        let Some(store) = self.credentials.clone() else {
            return;
        };
        let Some(context) = self.repaint.clone() else {
            return;
        };
        self.preset_job(&context, move || {
            Done::Forgotten(
                store
                    .forget(&CredentialKey::for_preset(&id))
                    .map(drop)
                    .map_err(|error| error.to_string()),
            )
        });
    }

    /// Wait for the files and the credential store, in a test that steps
    /// the workspace.
    #[cfg(test)]
    pub(crate) fn finish_preset_jobs(&mut self, context: &egui::Context) {
        for job in std::mem::take(&mut self.preset_work.jobs) {
            let done = job
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the work on presets did not finish");
            let (reply, again) = mpsc::channel();
            reply.send(done).expect("the receiver is here");
            self.preset_work.jobs.push(again);
        }
        self.poll_presets(context);
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || native_path::bounded(path),
        |name| native_path::bounded(Path::new(name)),
    )
}
