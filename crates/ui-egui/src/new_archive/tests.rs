//! Uses the window of New Archive as a person does, through its form and its
//! events, without a window on screen.

mod choices;
mod closing;
#[cfg(target_os = "macos")]
mod macos_results;
mod names;

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use arcforge_core::BuildVariant;
use arcforge_core::archive::rar::{RarRecoveryVolumes, RarVersion};
use arcforge_core::archive::stream::StreamFormat;
use arcforge_core::archive::{CreateOptions, FilenamePolicy, VolumeKind, VolumeOptions};
use arcforge_form::{Control, Form, FormEvent, PasswordEntry, Row, Secret};

use super::pages::{button, key};
use super::place::split_suffix;
use super::*;
use crate::forms::FormWindow;
use crate::lifecycle::Decision;
use crate::tests::{NoNativeParent, finish_job, hold_jobs};
use crate::{NativePickerPurpose, WorkspaceCommand};

/// An alert that New Archive showed.
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    pub question: String,
    pub detail: String,
    pub labels: Vec<String>,
    #[cfg(target_os = "macos")]
    close_requested: Option<Arc<std::sync::atomic::AtomicBool>>,
}

/// Whatever has a workspace whose New Archive a test uses.
pub(crate) trait UsesPages {
    fn workspace(&self) -> &ArchiveWorkspace;
    fn workspace_mut(&mut self) -> &mut ArchiveWorkspace;
    fn context(&self) -> egui::Context;

    fn creation(&self) -> &NewArchive {
        self.workspace()
            .new_archive
            .as_ref()
            .expect("New Archive is open")
    }

    #[allow(private_interfaces)]
    fn draft(&self) -> &Draft {
        &self.creation().draft
    }

    fn send(&mut self, event: FormEvent) {
        let context = self.context();
        self.workspace_mut()
            .apply_form_event(FormWindow::NewArchive, event, &context);
    }

    /// Let the worker and what New Archive asks go on until nothing moves.
    fn settle(&mut self) {
        let context = self.context();
        let workspace = self.workspace_mut();
        for _ in 0..12 {
            workspace.service_creation(&NoNativeParent, &context);
            if workspace.current.is_some() || workspace.operations.busy() {
                finish_job(workspace);
            }
            if let Some(creation) = &mut workspace.new_archive {
                creation.wait_for_answers();
            }
            if let Some((_, attributes)) = &mut workspace.left_behind {
                attributes.wait();
            }
        }
    }

    /// The place of a page in the list at the side.
    fn page_of(&self, step: Step) -> usize {
        self.workspace()
            .new_archive
            .as_ref()
            .expect("New Archive is open")
            .page_of(step)
    }

    fn form(&self) -> Form {
        self.workspace()
            .new_archive_form()
            .expect("the window is open")
    }

    /// Open the page `step` and return its row with `key`.
    fn find(&mut self, step: Step, key: u16) -> Option<Row> {
        self.send(FormEvent::Page(self.page_of(step)));
        self.form().row(key).cloned()
    }

    fn row(&mut self, step: Step, key: u16) -> Row {
        self.find(step, key).unwrap_or_else(|| {
            panic!(
                "{step:?} has no row {key}: {:#?}",
                self.form().pages[self.page_of(step)]
            )
        })
    }

    /// Choose the option of a pop-up, a slider or radio buttons by its title.
    fn choose(&mut self, step: Step, key: u16, title: &str) {
        let row = self.row(step, key);
        assert!(row.enabled, "{} is off", row.label);
        let titles: Vec<_> = match row.control {
            Control::Choice { options, .. } | Control::Scale { stops: options, .. } => options,
            Control::Radio { options, .. } => options
                .into_iter()
                .map(|option| {
                    if option.enabled {
                        option.title
                    } else {
                        String::new()
                    }
                })
                .collect(),
            other => panic!("{other:?} has no options"),
        };
        let option = titles.iter().position(|it| *it == title);
        let option = option.unwrap_or_else(|| panic!("no {title:?} in {titles:?}"));
        self.send(FormEvent::Choose { row: key, option });
        self.settle();
    }

    fn chosen(&mut self, step: Step, key: u16) -> String {
        match self.row(step, key).control {
            Control::Choice { options, selected } => options[selected].clone(),
            Control::Scale {
                stops, selected, ..
            } => stops[selected].clone(),
            Control::Radio { options, selected } => options[selected.unwrap()].title.clone(),
            other => panic!("{other:?} has no options"),
        }
    }

    fn toggle(&mut self, step: Step, key: u16, on: bool) {
        assert!(self.row(step, key).enabled);
        self.send(FormEvent::Toggle { row: key, on });
        self.settle();
    }

    /// Press the button of a note or a row.
    fn press(&mut self, step: Step, key: u16) {
        self.row(step, key);
        self.send(FormEvent::Press { row: key });
        self.settle();
    }

    fn text(&mut self, step: Step, key: u16, text: &str) {
        self.row(step, key);
        self.send(FormEvent::Edit {
            row: key,
            text: text.into(),
        });
        self.settle();
    }

    fn kind(&mut self, title: &str) {
        self.choose(Step::Purpose, key::PURPOSE, "I choose the format myself");
        let Control::Table(table) = self.row(Step::Purpose, key::KINDS).control else {
            panic!("a list of formats");
        };
        let row = table.rows.iter().find(|row| row.cells[0] == title);
        let item = row
            .unwrap_or_else(|| panic!("no {title} in {:?}", table.rows))
            .key;
        self.send(FormEvent::Select {
            row: key::KINDS,
            item: Some(item),
        });
        self.settle();
    }

    fn password(&mut self, entry: PasswordEntry) {
        self.row(Step::Protection, key::PASSWORD);
        self.send(FormEvent::Password {
            row: key::PASSWORD,
            entry,
        });
    }

    fn state(&self, step: Step) -> String {
        self.form().pages[self.page_of(step)].state.clone()
    }

    fn status(&self) -> String {
        self.form().assistant.unwrap().status
    }

    fn can_create(&self) -> bool {
        self.form().assistant.unwrap().can_finish
    }

    fn create(&mut self) {
        assert!(self.can_create(), "{}", self.status());
        self.send(FormEvent::Finish);
        self.settle();
    }
}

impl UsesPages for Window {
    fn workspace(&self) -> &ArchiveWorkspace {
        &self.workspace
    }

    fn workspace_mut(&mut self) -> &mut ArchiveWorkspace {
        &mut self.workspace
    }

    fn context(&self) -> egui::Context {
        self.context.clone()
    }
}

/// New Archive with real files in a folder of its own.
pub(crate) struct Window {
    pub workspace: ArchiveWorkspace,
    pub context: egui::Context,
    pub folder: tempfile::TempDir,
    asked: Arc<Mutex<Vec<Asked>>>,
    answers: Arc<Mutex<VecDeque<String>>>,
}

impl Window {
    pub(crate) fn new() -> Self {
        Self::with(ArchiveWorkspace::default())
    }

    pub(crate) fn with(mut workspace: ArchiveWorkspace) -> Self {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let answers = Arc::new(Mutex::new(VecDeque::<String>::new()));
        workspace.set_native_alerts(Box::new({
            let (asked, answers) = (asked.clone(), answers.clone());
            move |alert, _| {
                let labels: Vec<_> = alert
                    .actions
                    .iter()
                    .map(|action| action.label.to_string())
                    .collect();
                asked.lock().unwrap().push(Asked {
                    question: alert.question.to_string(),
                    detail: alert.detail.to_string(),
                    labels: labels.clone(),
                    #[cfg(target_os = "macos")]
                    close_requested: alert.close_requested.clone(),
                });
                let answers = answers.clone();
                Box::pin(std::future::poll_fn(move |_| {
                    let Some(answer) = answers.lock().unwrap().pop_front() else {
                        return Poll::Pending;
                    };
                    let at = labels.iter().position(|label| *label == answer);
                    Poll::Ready(at.map_or(NativeAlertAnswer::Cancel, NativeAlertAnswer::Action))
                }))
            }
        }));
        Self {
            workspace,
            context: egui::Context::default(),
            folder: tempfile::tempdir().unwrap(),
            asked,
            answers,
        }
    }

    /// Open New Archive with these files, by their names in the folder.
    pub(crate) fn open(files: &[&str]) -> Self {
        let mut window = Self::new();
        window.start(files);
        window
    }

    pub(crate) fn start(&mut self, files: &[&str]) {
        for file in files {
            self.write(
                file,
                format!("{file} {}", "meeting notes ".repeat(20)).as_bytes(),
            );
        }
        self.workspace
            .dispatch_command(WorkspaceCommand::NewArchive, &self.context);
        self.send(FormEvent::Files(
            files.iter().map(|file| self.path(file)).collect(),
        ));
        self.settle();
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub(crate) fn write(&self, name: &str, data: &[u8]) {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    pub(crate) fn asked(&self) -> MutexGuard<'_, Vec<Asked>> {
        self.asked.lock().unwrap()
    }

    /// Answer the alert on screen. An empty label is Escape.
    pub(crate) fn answer(&mut self, label: &str) {
        self.answers.lock().unwrap().push_back(label.to_owned());
        self.settle();
        assert!(self.answers.lock().unwrap().is_empty(), "nothing asked");
    }

    /// The names of the files in the open archive.
    pub(crate) fn entries(&self) -> Vec<String> {
        assert!(
            self.workspace.new_archive.is_none(),
            "{:?}",
            self.workspace.error
        );
        assert!(self.workspace.error.is_none(), "{:?}", self.workspace.error);
        let document = self
            .workspace
            .document
            .as_ref()
            .expect("the archive is open");
        let entries = document.snapshot.entries.iter();
        entries
            .map(|entry| entry.name.display.to_string())
            .collect()
    }

    pub(crate) fn archive(&self) -> PathBuf {
        self.workspace
            .document
            .as_ref()
            .expect("the archive is open")
            .snapshot
            .path()
            .to_path_buf()
    }

    fn files(&self) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(self.folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

pub(crate) fn same(password: &str) -> PasswordEntry {
    PasswordEntry::Same(Secret::new(password.into()))
}

fn cells(row: &Row) -> Vec<Vec<String>> {
    let Control::Table(table) = &row.control else {
        panic!("a list");
    };
    table.rows.iter().map(|row| row.cells.clone()).collect()
}

fn way_out(row: &Row) -> &str {
    match &row.control {
        Control::Note {
            button: Some(title),
            ..
        } => title,
        other => panic!("{other:?} has no button"),
    }
}

/// The most common case: files, then one click. The archive lies beside
/// them and has the name of the item.
#[test]
fn files_and_one_click_make_a_zip() {
    let mut window = Window::open(&["notes.txt"]);
    window.send(FormEvent::Detail(true));
    assert_eq!(window.form().page, 0);
    assert_eq!(window.state(Step::Purpose), "ZIP");
    assert_eq!(window.state(Step::Compression), "Normal");
    assert_eq!(window.state(Step::Protection), "No password");
    assert_eq!(window.state(Step::Parts), "One file");
    assert!(window.state(Step::Files).starts_with("1 file, "));
    window.create();
    assert_eq!(window.entries(), ["notes.txt"]);
    assert_eq!(window.archive(), window.path("notes.txt.zip"));
    assert!(window.asked().is_empty());
}

#[test]
fn nothing_can_be_made_of_nothing_but_an_empty_archive_can() {
    let mut window = Window::open(&[]);
    assert!(window.form().row(key::FILES).is_some());
    assert!(window.form().row(key::SHOW_FILES).is_none());
    assert!(!window.can_create());
    assert_eq!(window.status(), "Add files or folders first.");
    window.send(FormEvent::Detail(true));
    assert_eq!(window.state(Step::Files), "Nothing yet");
    window.press(Step::Files, key::EMPTY);
    assert_eq!(window.state(Step::Files), "Empty archive");
    assert_eq!(window.status(), "Choose a folder for the archive.");
    let folder = window.folder.path().to_path_buf();
    window.send(FormEvent::Choose {
        row: key::FOLDER,
        option: 0,
    });
    assert_eq!(
        window.workspace.native_picker_request.take(),
        Some(NativePickerPurpose::CreateFolder)
    );
    window
        .workspace
        .creation_folder_picked(Some(folder.clone()));
    window.settle();
    window.create();
    assert!(window.entries().is_empty());
    assert_eq!(window.archive(), folder.join("Archive.zip"));
}

#[test]
fn the_list_of_files_shows_what_was_chosen_what_is_in_it_and_what_is_not() {
    let mut window = Window::new();
    window.write("Field Notes/reading.csv", b"time,depth\n");
    window.write("Field Notes/data/log.txt", b"calm sea");
    window.write("notes.txt", b"meeting");
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.send(FormEvent::Files(vec![
        window.path("notes.txt"),
        window.path("Field Notes"),
        window.path("gone.txt"),
    ]));
    // Before the worker answers the names are there.
    let names = |window: &mut Window| -> Vec<String> {
        let row = window.row(Step::Files, key::FILES);
        cells(&row)
            .into_iter()
            .map(|cells| cells[0].clone())
            .collect()
    };
    assert_eq!(names(&mut window), ["Field Notes", "gone.txt", "notes.txt"]);
    assert_eq!(window.state(Step::Files), "Reading…");
    window.settle();
    assert_eq!(
        cells(&window.row(Step::Files, key::FILES))[0],
        ["Field Notes", "19 B", "Folder, 3 items"]
    );
    assert_eq!(
        cells(&window.row(Step::Files, key::FILES))[2][2],
        "TXT file"
    );
    let list = |window: &mut Window, filter| {
        window.send(FormEvent::Filter {
            row: key::FILES,
            filter,
        });
        names(window)
    };
    assert_eq!(
        list(&mut window, 1),
        [
            "Field Notes/",
            "Field Notes/data/",
            "Field Notes/data/log.txt",
            "Field Notes/reading.csv",
            "notes.txt"
        ]
    );
    assert_eq!(list(&mut window, 2), ["gone.txt"]);
    let row = window.row(Step::Files, key::FILES);
    assert_eq!(cells(&row)[0][2], "Does not exist.");

    // The way out of the note shows the same list.
    list(&mut window, 0);
    assert_eq!(
        way_out(&window.row(Step::Files, key::LEFT_OUT)),
        platform_case("Show Them")
    );
    window.press(Step::Files, key::LEFT_OUT);
    assert_eq!(names(&mut window), ["gone.txt"]);

    // Create says that something stays out, beside its button.
    assert_eq!(window.status(), "1 item cannot be packed.");
    assert_eq!(window.form().assistant.unwrap().finish, "Create Anyway");
    window.create();
    let said = window.workspace.error.take();
    assert_eq!(
        said.as_deref(),
        Some("“gone.txt” is not in the archive: it does not exist.")
    );
    assert_eq!(window.entries().len(), 5);
}

#[test]
fn removing_items_goes_on_with_the_next_one() {
    let mut window = Window::open(&["a.txt", "b.txt", "c.txt"]);
    let first = contents::key(&window.path("a.txt"));
    window.send(FormEvent::Select {
        row: key::FILES,
        item: Some(first),
    });
    for left in [2, 1, 0] {
        let selected = window.creation().view.selected;
        assert!(selected.is_some());
        window.send(FormEvent::TableButton {
            row: key::FILES,
            button: button::REMOVE,
            item: selected,
        });
        window.settle();
        assert_eq!(cells(&window.row(Step::Files, key::FILES)).len(), left);
    }
    assert_eq!(window.status(), "Add files or folders first.");
    assert!(!window.can_create());
}

#[test]
fn the_buttons_under_the_list_open_the_panels_of_the_system() {
    let mut window = Window::open(&[]);
    for (button, folders) in [(button::FILES, false), (button::FOLDERS, true)] {
        window.send(FormEvent::TableButton {
            row: key::FILES,
            button,
            item: None,
        });
        assert_eq!(
            window.workspace.native_picker_request.take(),
            Some(NativePickerPurpose::CreateSources { folders })
        );
    }
    // A canceled panel changes nothing.
    window.workspace.creation_sources_picked(None);
    assert!(window.creation().sources.is_empty());
}

#[test]
fn a_purpose_leads_to_its_format() {
    let mut window = Window::open(&["notes.txt", "data.csv"]);
    for (purpose, state, suffix) in [
        ("As small as possible", "7z", "7z"),
        ("A backup that can be repaired", "RAR 5", "rar"),
        ("For Linux and servers", "TAR, Zstandard", "tar.zst"),
        ("Send it to anyone", "ZIP", "zip"),
    ] {
        window.choose(Step::Purpose, key::PURPOSE, purpose);
        assert_eq!(window.state(Step::Purpose), state);
        assert!(window.creation().name().ends_with(suffix), "{purpose}");
    }
    window.choose(Step::Purpose, key::PURPOSE, "For Linux and servers");
    window.choose(Step::Purpose, key::STREAM, "gzip");
    assert_eq!(window.state(Step::Purpose), "TAR, gzip");
    assert_eq!(
        window.chosen(Step::Purpose, key::PURPOSE),
        "For Linux and servers"
    );
    window.create();
    assert_eq!(window.entries().len(), 2);
}

/// Every format can be written from the list, with the settings that the
/// pages show for it.
#[test]
fn every_format_of_the_list_writes_an_archive() {
    let kinds = {
        let window = Window::open(&["notes.txt"]);
        window.creation().kinds()
    };
    assert!(kinds.len() > 15);
    for kind in kinds {
        let mut window = Window::open(&["notes.txt"]);
        window.kind(&kind.title());
        assert_eq!(window.draft().kind, kind);
        for step in Step::ALL {
            window.send(FormEvent::Page(window.page_of(step)));
            assert!(!window.form().pages[window.page_of(step)].rows.is_empty());
        }
        window.toggle(Step::Compression, key::ADVANCED, true);
        let keeps = window.row(Step::Compression, key::KEEPS);
        assert!(!keeps.detail.is_empty(), "{kind:?}");
        window.create();
        assert_eq!(window.entries(), ["notes.txt"], "{kind:?}");
        let suffix = format!(".{}", kind.extension());
        assert!(window.archive().to_string_lossy().ends_with(&suffix));
    }
}

#[test]
fn a_format_for_one_file_says_so_and_has_a_way_out() {
    let mut window = Window::open(&["notes.txt"]);
    window.kind("gzip file");
    assert!(window.can_create());
    window.write("data.csv", b"1,2\n");
    window.send(FormEvent::Files(vec![window.path("data.csv")]));
    window.settle();
    assert_eq!(window.status(), "gzip packs one file. A TAR holds several.");
    assert!(!window.can_create());
    let list = window.row(Step::Purpose, key::KINDS);
    let gzip = cells(&list)
        .into_iter()
        .find(|cells| cells[0] == "gzip file");
    assert_eq!(gzip.unwrap()[1], "Only for a single file.");
    let note = window.row(Step::Purpose, key::ONE_FILE);
    assert_eq!(way_out(&note), "Use TAR with gzip");
    window.press(Step::Purpose, key::ONE_FILE);
    window.create();
    assert_eq!(window.entries().len(), 2);
}

#[test]
fn the_level_keeps_its_meaning_when_the_format_changes() {
    let mut window = Window::open(&["notes.txt"]);
    window.choose(Step::Compression, key::LEVEL, "Smallest");
    window.kind("RAR");
    assert_eq!(window.state(Step::Compression), "Smallest");
    window.kind("XZ file");
    assert_eq!(window.draft().level(), Some(6));
    window.kind("ZIP");
    assert_eq!(window.draft().level(), Some(9));
    window.choose(Step::Compression, key::LEVEL, "No compression");
    window.create();
    let document = window.workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.entries[0].compression_method, 0, "stored");
}

#[test]
fn a_format_without_compression_offers_one_that_has_it() {
    let mut window = Window::open(&["notes.txt"]);
    for (kind, way) in [("CAB", "Use ZIP"), ("TAR", "Use TAR with Zstandard")] {
        window.kind(kind);
        assert_eq!(window.state(Step::Compression), "Not compressed");
        assert!(window.find(Step::Compression, key::LEVEL).is_none());
        let note = window.row(Step::Compression, key::NO_LEVEL);
        assert_eq!(way_out(&note), way);
        window.press(Step::Compression, key::NO_LEVEL);
        assert!(window.find(Step::Compression, key::LEVEL).is_some());
    }
}

/// The settings behind Advanced reach the format.
#[test]
fn advanced_settings_are_written_into_the_options() {
    let mut window = Window::open(&["notes.txt"]);
    assert!(window.find(Step::Compression, key::ZIP64).is_none());
    window.toggle(Step::Compression, key::ADVANCED, true);
    window.choose(Step::Compression, key::ZIP64, "Never");
    assert_eq!(
        window.draft().options().size_mode,
        arcforge_core::archive::ZipSizeMode::Classic
    );

    window.kind("7z");
    window.toggle(Step::Compression, key::SOLID, true);
    window.choose(Step::Compression, key::BLOCK, "64 MiB");
    window.choose(Step::Compression, key::DICTIONARY, "1 MiB");
    window.choose(Step::Compression, key::THREADS, "2");
    let CreateFormat::SevenZip(sevenz) = window.draft().format() else {
        panic!("a 7z");
    };
    assert_eq!(
        (
            sevenz.solid,
            sevenz.solid_block_size,
            sevenz.dictionary_size,
            sevenz.threads
        ),
        (true, Some(64 << 20), Some(1 << 20), Some(2))
    );
    // Without compression two of them mean nothing.
    window.choose(Step::Compression, key::LEVEL, "No compression");
    assert!(!window.row(Step::Compression, key::DICTIONARY).enabled);
    assert!(!window.row(Step::Compression, key::THREADS).enabled);

    window.kind("TAR");
    window.choose(Step::Compression, key::TAR, "GNU");
    window.kind("RAR");
    window.choose(Step::Compression, key::RAR, "RAR 4");
    assert_eq!(window.state(Step::Purpose), "RAR 4");
    window.create();
    assert_eq!(window.entries(), ["notes.txt"]);
}

#[test]
fn a_solid_rar_4_warns_and_rar_5_is_the_way_out() {
    let mut window = Window::open(&["notes.txt"]);
    window.kind("RAR");
    window.toggle(Step::Compression, key::ADVANCED, true);
    window.toggle(Step::Compression, key::SOLID, true);
    assert!(window.find(Step::Compression, key::RAR_WARNING).is_none());
    window.choose(Step::Compression, key::RAR, "RAR 4");
    let note = window.row(Step::Compression, key::RAR_WARNING);
    assert_eq!(
        note.label,
        "Some programs, such as tar on Windows, cannot open a solid RAR 4."
    );
    window.press(Step::Compression, key::RAR_WARNING);
    assert_eq!(window.draft().rar, RarVersion::Rar5);
    assert!(window.draft().solid());
}

#[test]
fn the_write_limits_of_a_zip_are_the_ones_of_the_settings() {
    let mut window = Window::open(&["notes.txt"]);
    window.toggle(Step::Compression, key::ADVANCED, true);
    let standard = crate::preferences::write_profile_summary(ZipWriteProfile::Standard);
    window.choose(Step::Compression, key::LIMITS, &standard);
    assert_eq!(
        window.workspace.zip_write_profile,
        ZipWriteProfile::Standard
    );
    window.kind("TAR");
    assert!(window.find(Step::Compression, key::LIMITS).is_none());
}

#[test]
fn a_password_is_typed_twice_and_encrypts_the_archive() {
    let mut window = Window::open(&["notes.txt"]);
    window.choose(Step::Protection, key::PROTECT, "A password for the files");
    assert_eq!(window.state(Step::Protection), "Password missing");
    assert_eq!(window.status(), "The archive has no password yet.");
    assert!(!window.can_create());
    window.password(PasswordEntry::Differs);
    assert_eq!(window.status(), "The two passwords are not the same.");
    window.password(same("tree frog"));
    assert_eq!(window.state(Step::Protection), "Password");
    window.create();
    let document = window.workspace.document.as_ref().unwrap();
    assert!(document.snapshot.entries[0].encrypted);
    assert_eq!(document.snapshot.entries[0].name.display, "notes.txt");
}

#[test]
fn a_format_that_cannot_protect_the_files_never_drops_the_password() {
    let mut window = Window::open(&["notes.txt", "data.csv"]);
    window.choose(Step::Protection, key::PROTECT, "A password for the files");
    window.password(same("tree frog"));
    window.kind("TAR with gzip");
    assert!(!window.can_create());
    assert_eq!(
        window.status(),
        "TAR with gzip has no password. RAR, 7z and ZIP have one.".replace(
            "RAR, 7z and ZIP",
            &arcforge_core::archive::password_formats()
        )
    );
    let note = window.row(Step::Protection, key::NO_PASSWORD);
    assert_eq!(way_out(&note), "Use ZIP");
    window.press(Step::Protection, key::NO_PASSWORD);
    assert_eq!(
        window.state(Step::Protection),
        "Password",
        "it is still there"
    );
    assert!(window.can_create());
    // The other way out is to want none.
    window.kind("TAR");
    window.choose(Step::Protection, key::PROTECT, "No password");
    assert!(window.can_create());
    window.kind("ZIP");
    assert!(!window.draft().protected());
    assert!(matches!(window.creation().typed, Typed::Nothing));
}

#[test]
fn only_7z_and_rar_hide_the_names() {
    let mut window = Window::open(&["notes.txt"]);
    let note = window.row(Step::Protection, key::NO_PASSWORD);
    assert_eq!(note.label, "ZIP cannot hide names. 7z and RAR can.");
    window.press(Step::Protection, key::NO_PASSWORD);
    assert_eq!(window.state(Step::Purpose), "7z");
    window.choose(
        Step::Protection,
        key::PROTECT,
        "A password for the files and their names",
    );
    window.password(same("tree frog"));
    assert_eq!(window.state(Step::Protection), "Password, names hidden");
    // A change to ZIP would show the names, so the archive waits.
    window.kind("ZIP");
    assert!(!window.can_create());
    assert_eq!(window.status(), "ZIP cannot hide names. 7z and RAR can.");
    window.kind("RAR");
    window.create();
    let path = window.archive();
    let refused = arcforge_core::archive::open_archive(
        &path,
        &FilenamePolicy::default(),
        &arcforge_core::archive::ArchiveLimits::default(),
        &arcforge_core::archive::CancellationToken::new(),
    );
    assert!(refused.is_err(), "the list of names is encrypted");
}

#[test]
fn a_self_extracting_7z_is_offered_on_windows_only_and_without_a_password() {
    let mut window = Window::open(&["notes.txt"]);
    assert!(
        !window
            .creation()
            .kinds()
            .contains(&ArchiveKind::SevenZipSfx)
    );
    window
        .workspace
        .new_archive
        .as_mut()
        .unwrap()
        .self_extracting_host = true;
    window.kind("Self-extracting 7z");
    assert_eq!(window.creation().name(), "notes.txt.exe");
    let note = window.row(Step::Protection, key::NO_PASSWORD);
    assert_eq!(way_out(&note), "Use 7z");
    let parts = window.row(Step::Parts, key::NO_PARTS);
    assert_eq!(way_out(&parts), "Use 7z");
    window.toggle(Step::Compression, key::ADVANCED, true);
    assert!(window.find(Step::Compression, key::PROCESSOR).is_none());
    window.workspace.new_archive.as_mut().unwrap().arm64_host = true;
    window.choose(Step::Compression, key::PROCESSOR, "x64");
    let CreateFormat::SevenZip(sevenz) = window.draft().format() else {
        panic!("a 7z");
    };
    assert!(sevenz.self_extracting && sevenz.sfx_x64);
}

#[test]
fn a_rar_is_written_in_parts_with_spare_ones() {
    let mut window = Window::new();
    // Data that no format makes smaller.
    let mut state = 0x9e37_79b9_u32;
    let noise: Vec<u8> = (0..400_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    window.write("photo.raw", &noise);
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.send(FormEvent::Files(vec![window.path("photo.raw")]));
    window.settle();
    window.choose(Step::Purpose, key::PURPOSE, "A backup that can be repaired");
    assert_eq!(window.chosen(Step::Parts, key::RECOVERY), "5%");
    window.choose(Step::Parts, key::PARTS, "Several parts");
    assert_eq!(window.chosen(Step::Parts, key::PART_SIZE), "100 MB");
    assert_eq!(
        window.row(Step::Parts, key::PART_SIZE).detail,
        "All files fit into one part."
    );
    assert!(window.can_create());
    window.choose(Step::Parts, key::PART_SIZE, "Another size");
    window.text(Step::Parts, key::OWN_SIZE, "150 apples");
    assert!(!window.can_create());
    window.text(Step::Parts, key::OWN_SIZE, "150 KB");
    let sentence = window.row(Step::Parts, key::PART_SIZE).detail;
    assert!(
        sentence.starts_with("Up to 3 parts: photo.raw.part01.rar, photo.raw.part02.rar"),
        "{sentence}"
    );
    window.choose(Step::Parts, key::SPARE, "30% of the parts");
    window.create();
    let files = window.files();
    let count = |suffix: &str| files.iter().filter(|name| name.ends_with(suffix)).count();
    assert!(count(".rar") >= 3 && count(".rev") >= 1, "{files:?}");
    assert_eq!(window.entries(), ["photo.raw"]);
}

#[test]
fn the_parts_page_explains_what_a_format_has_not() {
    let mut window = Window::open(&["notes.txt"]);
    assert!(window.find(Step::Parts, key::RECOVERY).is_none());
    assert_eq!(
        way_out(&window.row(Step::Parts, key::NO_RECOVERY)),
        "Use RAR"
    );
    window.press(Step::Parts, key::NO_RECOVERY);
    assert_eq!(window.state(Step::Purpose), "RAR 5");
    window.choose(Step::Parts, key::RECOVERY, "3%");
    window.choose(Step::Parts, key::PARTS, "Several parts");
    window.toggle(Step::Compression, key::ADVANCED, true);
    window.choose(Step::Compression, key::RAR, "RAR 4");
    // The choice waits for a format that has it, and the pages say so.
    assert_eq!(window.draft().recovery(), None);
    let unused = window.row(Step::Purpose, key::UNUSED).label;
    assert_eq!(
        unused,
        "A RAR 4 in parts has no recovery data. This choice is not used."
    );
    assert_eq!(
        way_out(&window.row(Step::Parts, key::NO_RECOVERY)),
        "Use RAR 5"
    );
    window.press(Step::Parts, key::NO_RECOVERY);
    assert_eq!(window.chosen(Step::Parts, key::RECOVERY), "3%");
}

#[test]
fn a_zip_in_parts_can_be_cut_in_two_ways() {
    let mut window = Window::open(&["notes.txt"]);
    window.choose(Step::Parts, key::PARTS, "Several parts");
    assert_eq!(
        window.chosen(Step::Parts, key::CUT),
        "Split ZIP (.z01, .z02, .zip)"
    );
    window.choose(Step::Parts, key::CUT, "Numbered files (.zip.001)");
    let volumes = window.draft().options().volumes().unwrap();
    assert_eq!(volumes.kind, VolumeKind::Numbered);
    assert_eq!(window.state(Step::Parts), "Parts of 100 MB");
    window.kind("RAR");
    assert!(window.find(Step::Parts, key::CUT).is_none());
}

#[test]
fn the_name_and_the_format_go_together() {
    let mut window = Window::open(&["notes.txt", "data.csv"]);
    window.text(Step::Save, key::NAME, "Workshop");
    assert_eq!(window.creation().name(), "Workshop.zip");
    window.kind("TAR with gzip");
    assert_eq!(window.creation().name(), "Workshop.tar.gz");
    // A suffix that was typed chooses the format.
    window.text(Step::Save, key::NAME, "Workshop.7z");
    assert_eq!(window.draft().kind, ArchiveKind::SevenZip);
    window.text(Step::Save, key::NAME, "Workshop.txt");
    assert_eq!(window.creation().name(), "Workshop.txt.7z");
    // An empty name brings the proposed one back.
    window.text(Step::Save, key::NAME, " ");
    assert!(window.draft().name.is_none());
    window.text(Step::Save, key::NAME, "a/b");
    assert!(!window.can_create());
    window.text(Step::Save, key::NAME, "Report");
    window.create();
    assert_eq!(window.archive(), window.path("Report.7z"));
}

/// Notes.tar.gz is the gzip file of Notes.tar when only that was chosen.
#[test]
fn a_gzip_file_of_a_tar_keeps_its_name() {
    let mut window = Window::open(&["Notes.tar"]);
    window.kind("gzip file");
    assert_eq!(window.creation().name(), "Notes.tar.gz");
    window.text(Step::Save, key::NAME, "Notes.tar.gz");
    assert_eq!(window.draft().kind, ArchiveKind::Stream(StreamFormat::Gzip));
    window.text(Step::Save, key::NAME, "Other.tar.gz");
    assert_eq!(
        window.draft().kind,
        ArchiveKind::Tar(Some(StreamFormat::Gzip))
    );
}

#[test]
fn a_name_that_is_taken_is_asked_about_with_the_next_free_one() {
    let mut window = Window::open(&["notes.txt"]);
    window.write("notes.txt.zip", b"existing");
    window.write("notes.txt (1).zip", b"existing too");
    window.create();
    let asked = window.asked().last().cloned().unwrap();
    assert_eq!(asked.question, "“notes.txt.zip” is there already.");
    assert!(asked.detail.contains("“notes.txt (2).zip”"), "{asked:?}");
    assert_eq!(
        asked.labels,
        [
            "Save as “notes.txt (2).zip”".to_owned(),
            platform_case("Change Name…")
        ]
    );
    // Escape goes back to the page that Create was pressed on.
    window.answer("");
    assert_eq!(window.form().page, 0);
    window.create();
    window.answer(&platform_case("Change Name…"));
    assert_eq!(window.form().page, window.page_of(Step::Save));
    window.create();
    window.answer("Save as “notes.txt (2).zip”");
    assert_eq!(window.archive(), window.path("notes.txt (2).zip"));
    assert_eq!(
        std::fs::read(window.path("notes.txt.zip")).unwrap(),
        b"existing"
    );
}

#[test]
fn a_free_name_has_its_number_before_the_whole_suffix() {
    assert_eq!(split_suffix("Notes.tar.gz", "tar.gz"), ("Notes", ".tar.gz"));
    assert_eq!(split_suffix("Notes.ZIP", "zip"), ("Notes", ".ZIP"));
    assert_eq!(split_suffix("Notes", "zip"), ("Notes", ""));
    assert_eq!(split_suffix(".zip", "zip"), (".zip", ""));
    assert_eq!(split_suffix("日本", "zip"), ("日本", ""));
}

#[test]
fn parts_of_an_earlier_archive_are_named_before_anything_is_written() {
    let mut window = Window::open(&["notes.txt"]);
    window.write("notes.txt.part02.rar", b"an earlier part");
    window.kind("RAR");
    window.choose(Step::Parts, key::PARTS, "Several parts");
    window.create();
    let asked = window.asked().last().cloned().unwrap();
    assert_eq!(
        asked.question,
        "Parts of an earlier archive are in the way."
    );
    assert!(asked.detail.contains("“notes.txt.part02.rar”"), "{asked:?}");
    // This desktop has no Trash, so another name is the way.
    assert_eq!(asked.labels.len(), 2);
    window.answer(&asked.labels[0]);
    assert_eq!(window.entries(), ["notes.txt"]);
    assert!(window.path("notes.txt.part02.rar").exists());
}

/// Records what it shows in the file manager.
#[derive(Default)]
struct Shows(Mutex<Vec<PathBuf>>);

impl crate::Desktop for Shows {
    #[cfg(target_os = "macos")]
    fn reveal_files(&self, files: &[PathBuf]) -> Result<(), String> {
        let mut selection = self.0.lock().unwrap();
        assert!(selection.is_empty(), "expected one request");
        selection.extend_from_slice(files);
        Ok(())
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        self.0.lock().unwrap().push(path.to_owned());
        Ok(())
    }

    fn system(&self) -> String {
        "TestOS".into()
    }

    fn trash(&self, _: Option<raw_window_handle::RawWindowHandle>) -> crate::TrashFile {
        Box::new(|_| Err("no Trash in tests".into()))
    }
}

/// Once the parts have their names the archive is there, whatever happens
/// after that. The result says so and shows it, and nothing is moved.
#[test]
fn an_archive_that_was_not_opened_is_there_all_the_same() {
    for (reason, said) in [
        (
            NotOpened::Canceled,
            "It was not opened, because you canceled that. The packed files stay where they are.",
        ),
        (
            NotOpened::Failed(ArchiveError::Io("the disk is gone".into())),
            "It could not be opened. Archive I/O failed: the disk is gone.",
        ),
    ] {
        let mut window = Window::open(&["notes.txt"]);
        let desktop = Arc::new(Shows::default());
        window.workspace.set_desktop(desktop.clone());
        let creation = window.workspace.new_archive.as_mut().unwrap();
        creation.draft.after.sources = SourceAction::Trash;
        creation.order = Some(creation.order().unwrap());
        creation.stage = Stage::Writing;
        let Some(CreationPlan::Combined(inputs)) = creation.inputs.clone() else {
            panic!("one archive");
        };
        let path = window.path("Shots.zip");
        let created = arcforge_core::archive::create_archive(
            &inputs,
            &path,
            &CreateOptions::default(),
            &arcforge_core::archive::StreamLimits::user_started(),
            &arcforge_core::archive::CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        window
            .workspace
            .creation_finished(created.report, &path, ViewMode::List, Err(reason));
        window.settle();
        let asked = window.asked().last().cloned().unwrap();
        assert_eq!(asked.question, "“Shots.zip” was created.");
        assert_eq!(asked.detail, said);
        assert!(window.workspace.status.starts_with("Created Shots.zip"));
        assert!(window.workspace.error.is_none());
        window.answer(&asked.labels[0]);
        assert!(window.workspace.new_archive.is_none());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while desktop.0.lock().unwrap().is_empty() {
            assert!(std::time::Instant::now() < deadline, "it was not shown");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(*desktop.0.lock().unwrap(), [path]);
        assert!(window.path("notes.txt").exists());
    }
}

/// Every format but the self-extracting one is written in parts, and the new
/// archive opens from them.
#[test]
fn an_archive_in_parts_is_written_and_opens() {
    // Bytes that do not compress, so that there are several parts.
    let mut state = 0x2545_f491_u32;
    let noise: Vec<u8> = (0..200_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect();
    for (kind, first, last) in [
        ("ZIP", "Shots.z01", "Shots.zip"),
        ("7z", "Shots.7z.001", "Shots.7z.003"),
        (
            "TAR with Zstandard",
            "Shots.tar.zst.001",
            "Shots.tar.zst.003",
        ),
    ] {
        let mut window = Window::new();
        window.write("Shots/photo.raw", &noise);
        window
            .workspace
            .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
        window.send(FormEvent::Files(vec![window.path("Shots")]));
        window.settle();
        window.kind(kind);
        window.choose(Step::Parts, key::PARTS, "Several parts");
        window.choose(Step::Parts, key::PART_SIZE, "Another size");
        window.send(FormEvent::Edit {
            row: key::OWN_SIZE,
            text: "80 KB".into(),
        });
        window.create();
        assert!(
            window.path(first).exists(),
            "{kind}: {:?}",
            window.workspace.error
        );
        assert!(window.path(last).exists(), "{kind}");
        assert_eq!(
            window.entries().last().unwrap(),
            "Shots/photo.raw",
            "{kind}"
        );
    }
}

/// The files are holes, which take no room on these systems.
#[cfg(unix)]
#[test]
fn more_parts_than_a_split_zip_can_number_are_refused_on_the_page() {
    let mut window = Window::new();
    for name in ["Film/one.raw", "Film/two.raw"] {
        window.write(name, b"");
        let file = std::fs::File::options()
            .write(true)
            .open(window.path(name))
            .unwrap();
        file.set_len(2_200_000_000).unwrap();
    }
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.send(FormEvent::Files(vec![window.path("Film")]));
    window.settle();
    window.choose(Step::Compression, key::LEVEL, "No compression");
    window.toggle(Step::Compression, key::ADVANCED, true);
    window.choose(Step::Compression, key::ZIP64, "Never");
    window.choose(Step::Parts, key::PARTS, "Several parts");
    assert!(window.can_create());
    window.choose(Step::Parts, key::PART_SIZE, "Another size");
    window.text(Step::Parts, key::OWN_SIZE, "64 KiB");
    let reason = window.row(Step::Parts, key::OWN_SIZE).detail;
    assert!(reason.starts_with("These files need at least"), "{reason}");
    assert!(reason.contains("at most 65,535"), "{reason}");
    assert!(!window.can_create());

    window.text(Step::Parts, key::OWN_SIZE, "1 MB");
    let sentence = window.row(Step::Parts, key::PART_SIZE).detail;
    assert!(sentence.contains("parts: Film.z01"), "{sentence}");
    assert!(window.can_create());
}

#[test]
fn each_item_becomes_an_archive_of_its_own() {
    let mut window = Window::new();
    window.write("notes.txt", b"meeting notes, meeting notes");
    window.write("data.csv", b"time,depth\n");
    window.write("Field Notes/reading.csv", b"time,depth\n");
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.send(FormEvent::Files(
        ["notes.txt", "data.csv", "Field Notes"]
            .map(|name| window.path(name))
            .to_vec(),
    ));
    window.settle();
    window.toggle(Step::Save, key::EACH, true);
    assert!(matches!(
        window.row(Step::Save, key::NAME).control,
        Control::Note { .. }
    ));
    let output = window.path("output");
    std::fs::create_dir(&output).unwrap();
    window
        .workspace
        .creation_folder_picked(Some(output.clone()));

    // A compressed file holds one file, so the folder is named as left out.
    window.kind("XZ file");
    assert_eq!(window.creation().contents.problems, 1);
    window.create();
    let asked = window.asked().last().cloned().unwrap();
    assert_eq!(asked.question, platform_case("New Compressed Files"));
    assert_eq!(
        asked.detail.lines().next(),
        Some(
            "Created 2 XZ files. Skipped 1 item. “Field Notes/” is not in the archive: it is a folder, and a compressed file holds one file."
        )
    );
    window.answer("");
    assert!(window.workspace.new_archive.is_none());
    let mut written: Vec<_> = std::fs::read_dir(&output)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    written.sort();
    assert_eq!(written, ["data.csv.xz", "notes.txt.xz"]);
}

/// Of several archives in parts, one that fits is one file, and the result
/// names the file that opens each.
#[test]
fn each_item_can_be_in_parts() {
    let mut window = Window::new();
    let noise: Vec<u8> = (0..100_000_u32)
        .map(|at| (at.wrapping_mul(2_654_435_761) >> 24) as u8)
        .collect();
    window.write("photo.raw", &noise);
    window.write("notes.txt", b"meeting");
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.send(FormEvent::Files(
        ["photo.raw", "notes.txt"]
            .map(|name| window.path(name))
            .to_vec(),
    ));
    window.settle();
    window.toggle(Step::Save, key::EACH, true);
    window.choose(Step::Compression, key::LEVEL, "No compression");
    window.choose(Step::Parts, key::PARTS, "Several parts");
    window.settle();
    let size = window.row(Step::Parts, key::PART_SIZE).detail;
    assert_eq!(size, "Each archive fits into one part.");
    window.choose(Step::Parts, key::PART_SIZE, "Another size");
    window.text(Step::Parts, key::OWN_SIZE, "64 KiB");
    let size = window.row(Step::Parts, key::PART_SIZE).detail;
    assert!(size.starts_with("An archive that is larger gets several parts."));
    window.choose(Step::Parts, key::CUT, "Numbered files (.zip.001)");
    window.create();
    let asked = window.asked().last().cloned().unwrap();
    assert!(asked.detail.contains("photo.raw.zip.001"), "{asked:?}");
    assert!(window.path("photo.raw.zip.002").exists());
}

#[test]
fn a_format_for_one_archive_offers_zip_for_several() {
    let mut window = Window::open(&["a.txt", "b.txt"]);
    window.kind("7z");
    assert!(!window.row(Step::Save, key::EACH).enabled);
    let note = window.row(Step::Save, key::NOT_EACH);
    assert_eq!(way_out(&note), "Use ZIP");
    window.press(Step::Save, key::NOT_EACH);
    assert!(window.draft().each());
    window.create();
    window.answer("");
    assert!(window.path("a.txt.zip").exists() && window.path("b.txt.zip").exists());
    // One chosen item has no such question.
    let mut window = Window::open(&["a.txt"]);
    assert!(window.find(Step::Save, key::EACH).is_none());
}

#[test]
fn create_waits_for_the_plan_and_then_goes_on() {
    let mut window = Window::new();
    window.write("notes.txt", b"meeting");
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.send(FormEvent::Files(vec![window.path("notes.txt")]));
    assert!(window.can_create(), "{}", window.status());
    window.send(FormEvent::Finish);
    assert!(!window.can_create(), "it was pressed");
    window.settle();
    assert_eq!(window.entries(), ["notes.txt"]);
}

#[test]
fn the_pages_keep_what_was_entered() {
    let mut window = Window::open(&["notes.txt", "data.csv"]);
    window.choose(Step::Protection, key::PROTECT, "A password for the files");
    window.password(same("tree frog"));
    window.text(Step::Save, key::NAME, "Workshop.zip");
    let before = window.draft().clone();
    for step in Step::ALL {
        window.send(FormEvent::Page(window.page_of(step)));
    }
    // A page that does not exist is no page.
    window.send(FormEvent::Page(99));
    assert_eq!(*window.draft(), before);
    assert!(matches!(window.creation().typed, Typed::Password { .. }));
}

#[test]
fn the_summary_has_all_pages_in_sentences() {
    let mut window = Window::open(&["notes.txt", "data.csv"]);
    let summary = |window: &mut Window| window.row(Step::Save, key::SUMMARY).label;
    let folder = window
        .folder
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let size = crate::display::format_bytes(window.creation().contents.bytes);
    assert_eq!(
        summary(&mut window),
        format!("2 files, {size}, in “{folder}.zip” in {folder}. Normal compression. No password.")
    );
    window.choose(Step::Purpose, key::PURPOSE, "A backup that can be repaired");
    window.choose(Step::Compression, key::LEVEL, "Good");
    window.choose(Step::Parts, key::PARTS, "Several parts");
    let text = summary(&mut window);
    assert!(
        text.ends_with("Compression: Good. No password. In parts of 100 MB. 5% recovery data."),
        "{text}"
    );
    // What the files have is named only when they have it.
    let creation = window.workspace.new_archive.as_mut().unwrap();
    let (mut attributes, answer) = Aside::held(Attributes {
        plan: creation.inputs.clone().unwrap(),
        sources: creation.sources.clone(),
        filter: None,
        gitignore: false,
    });
    let found = arcforge_core::archive::InputExtras {
        attributes: true,
        other_owner: true,
        ..Default::default()
    };
    answer.send(found).unwrap();
    attributes.poll();
    creation.attributes = Some(attributes);
    let text = summary(&mut window);
    assert!(
        text.ends_with("The archive does not keep them. Some files belong to other users. The archive does not keep who owns them."),
        "{text}"
    );
}

/// Escape and Cancel end it, whatever it does, and nothing is written.
#[test]
fn cancel_ends_new_archive_and_leaves_the_open_archive() {
    let mut window = Window::open(&["notes.txt"]);
    window.create();
    let archive = window.archive();
    let original = std::fs::read(&archive).unwrap();
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewFolder, &window.context);
    finish_job(&mut window.workspace);
    assert!(window.workspace.has_unsaved_changes());

    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    assert!(window.workspace.transition.is_some(), "it asks first");
    window
        .workspace
        .answer_transition(Decision::Proceed, &window.context);
    window.send(FormEvent::Files(vec![window.path("notes.txt")]));
    window.send(FormEvent::Closed);
    assert!(window.workspace.new_archive.is_none());
    window.settle();
    assert_eq!(window.workspace.status, "New Archive canceled.");
    assert!(window.workspace.has_unsaved_changes());
    assert_eq!(window.archive(), archive);
    assert_eq!(std::fs::read(&archive).unwrap(), original);
    // A late event of the window that is gone does nothing.
    window.send(FormEvent::Finish);
    assert!(window.workspace.new_archive.is_none());
}

#[test]
fn a_folder_that_is_gone_brings_the_window_back_at_the_page_save() {
    let mut window = Window::open(&["notes.txt"]);
    let gone = window.path("gone");
    std::fs::create_dir(&gone).unwrap();
    window.workspace.creation_folder_picked(Some(gone.clone()));
    window.settle();
    std::fs::remove_dir(&gone).unwrap();
    window.create();
    assert_eq!(window.form().page, window.page_of(Step::Save));
    let problem = window.row(Step::Save, key::PROBLEM);
    assert!(problem.label.contains("is not there"), "{}", problem.label);
    assert!(matches!(
        problem.control,
        Control::Note { warning: true, .. }
    ));
    // Another folder takes the reason away.
    let folder = window.folder.path().to_path_buf();
    window.workspace.creation_folder_picked(Some(folder));
    assert!(window.find(Step::Save, key::PROBLEM).is_none());
    window.create();
    assert_eq!(window.entries(), ["notes.txt"]);
}

/// A queued job writes the new archive (#46): the window closes, the
/// window's worker stays free, and Stop reaches the job. A failure brings
/// the window back with everything in it.
#[test]
fn a_queued_job_writes_the_archive_and_a_failure_brings_the_window_back() {
    let mut window = Window::open(&["notes.txt"]);
    let held = hold_jobs(&mut window.workspace);
    let step = |window: &mut Window| {
        window.send(FormEvent::Finish);
        for _ in 0..4 {
            window
                .workspace
                .service_creation(&NoNativeParent, &window.context);
            while window.workspace.current.is_some() {
                window.workspace.poll();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        held.try_recv().expect("the creation started")
    };
    let request = step(&mut window);
    assert!(matches!(request.task, Task::Create { .. }));
    assert!(
        window.workspace.new_archive_form().is_none(),
        "the window closed"
    );
    assert!(window.workspace.toolbar_state().can_cancel);
    held.send(crate::jobs::Reply {
        ticket: request.ticket,
        result: Err(ArchiveError::DestinationExists("notes.txt.zip".into())),
    });
    window.workspace.poll();
    assert_eq!(window.form().page, window.page_of(Step::Save));
    assert!(window.find(Step::Save, key::PROBLEM).is_some());
    assert_eq!(cells(&window.row(Step::Files, key::FILES)).len(), 1);

    let request = step(&mut window);
    window
        .workspace
        .dispatch_command(WorkspaceCommand::CancelOperation, &window.context);
    assert!(request.cancel.is_cancelled());
    held.send(crate::jobs::Reply {
        ticket: request.ticket,
        result: Err(ArchiveError::Cancelled),
    });
    window.workspace.poll();
    assert!(window.workspace.new_archive.is_none());
    assert_eq!(window.workspace.status, "New Archive canceled.");
}

/// The next New Archive starts with the format and the level of the last
/// one, and never with its password, parts or name.
#[test]
fn the_last_choices_are_remembered_without_the_password() {
    let mut window = Window::open(&["notes.txt"]);
    window.kind("RAR");
    window.choose(Step::Compression, key::LEVEL, "Best");
    window.choose(Step::Protection, key::PROTECT, "A password for the files");
    window.password(same("tree frog"));
    window.choose(Step::Parts, key::PARTS, "Several parts");
    let output = window.path("output");
    std::fs::create_dir(&output).unwrap();
    window
        .workspace
        .creation_folder_picked(Some(output.clone()));
    window.settle();
    window.create();
    let stored = format!("{:?}", window.workspace.stored);
    assert!(!stored.contains("tree frog"));

    window.start(&["data.csv"]);
    window.send(FormEvent::Detail(true));
    assert_eq!(window.state(Step::Purpose), "RAR 5");
    assert_eq!(window.state(Step::Compression), "Best");
    assert_eq!(window.state(Step::Protection), "No password");
    assert_eq!(window.state(Step::Parts), "One file");
    // The archive goes beside its files; the last folder is one click away.
    assert_eq!(
        window.creation().folder(),
        Some(window.folder.path().to_path_buf())
    );
    window.choose(Step::Save, key::FOLDER, "output");
    window.create();
    assert_eq!(window.archive(), output.join("data.csv.rar"));
}

/// What a level leaves out is not there, and nothing says that it could be bought.
#[test]
fn the_free_level_offers_what_it_writes_and_nothing_else() {
    let mut window = Window::new();
    window.workspace.edition = BuildVariant::Free.into();
    window.start(&["notes.txt", "data.csv"]);
    let Control::Radio { options, .. } = window.row(Step::Purpose, key::PURPOSE).control else {
        panic!("radio buttons");
    };
    assert!(options.iter().all(|option| option.enabled));
    let titles: Vec<_> = options.iter().map(|option| option.title.as_str()).collect();
    assert_eq!(titles.len(), 4, "{titles:?}");
    assert!(
        !titles.iter().any(|title| title.contains("repair")),
        "{titles:?}"
    );
    window.choose(Step::Purpose, key::PURPOSE, "As small as possible");
    assert_eq!(window.state(Step::Purpose), "TAR, XZ");
    for kind in window.creation().kinds() {
        assert!(matches!(
            kind,
            ArchiveKind::Zip | ArchiveKind::Tar(None | Some(StreamFormat::Gzip | StreamFormat::Xz))
        ));
    }
    let titles: Vec<_> = window
        .form()
        .pages
        .into_iter()
        .map(|page| page.title)
        .collect();
    assert_eq!(titles, ["Files", "Purpose", "Compression", "Save"]);
    window.send(FormEvent::Page(3));
    let form = window.form();
    assert_eq!(form.pages[form.page].question, "Where does it go?");
    assert!(window.find(Step::Files, key::LEAVE_OUT).is_none());
    assert!(window.find(Step::Save, key::SAVE_PRESET).is_none());

    // The job refuses parts too, whoever asks for them.
    let check = |volumes| {
        let mut options = window.draft().options();
        options.set_volumes(volumes);
        let task = crate::jobs::Task::CheckCreation {
            inputs: window.creation().inputs.clone().unwrap(),
            options,
            encrypted: false,
            place: None,
        };
        crate::edition::check(BuildVariant::Free.into(), &task)
    };
    assert!(check(None).is_ok());
    assert!(
        check(Some(VolumeOptions {
            size: 100_000_000,
            kind: VolumeKind::Numbered,
        }))
        .is_err()
    );
    window.create();
    assert_eq!(window.entries().len(), 2);
}

/// An open archive keeps a level that ended. A new one is another document.
#[test]
fn a_new_archive_has_the_level_of_now() {
    let mut window = Window::new();
    window.workspace.edition = BuildVariant::Free.into();
    window.workspace.kept_level = arcforge_core::Level::Ultimate;
    window.start(&["notes.txt"]);
    for kind in window.creation().kinds() {
        assert!(matches!(kind, ArchiveKind::Zip | ArchiveKind::Tar(_)));
    }
}

#[test]
fn a_preset_brings_no_parts_into_the_free_edition() {
    let kept = CreatePreset {
        volume_size: Some(100_000_000),
        volume_kind: Some(VolumeKind::Numbered),
        password: Some(PasswordPolicy::Ask),
        ..CreatePreset::of(&CreateOptions::default())
    };
    for (edition, parts) in [(BuildVariant::Full, true), (BuildVariant::Free, false)] {
        let mut window = Window::new();
        window.workspace.edition = edition.into();
        window.start(&["notes.txt"]);
        let creation = window.workspace.new_archive.as_mut().unwrap();
        creation.start_with(&kept);
        assert_eq!(creation.draft.options().volumes().is_some(), parts);
        assert_eq!(creation.draft.protected(), parts);
    }
}

/// The files are holes, larger together than the disk of the test. Stored in
/// a WIM they need their size there, before the first part is cut.
#[cfg(unix)]
#[test]
fn a_place_without_room_for_a_wim_in_parts_is_named_with_the_folder() {
    let mut window = Window::new();
    for number in 0..8 {
        let name = format!("Film/{number}.raw");
        window.write(&name, b"");
        let file = std::fs::File::options()
            .write(true)
            .open(window.path(&name))
            .unwrap();
        file.set_len(4 << 40).unwrap();
    }
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.send(FormEvent::Files(vec![window.path("Film")]));
    window.settle();
    window.kind("WIM");
    window.choose(Step::Compression, key::LEVEL, "No compression");
    window.settle();
    assert!(window.find(Step::Save, key::ROOM).is_none(), "one file");
    window.choose(Step::Parts, key::PARTS, "Several parts");
    window.settle();
    let note = window.row(Step::Save, key::ROOM).label;
    // Create measures the volume again. Concurrent writers can change
    // the available space between the preview and the final check.
    fn reason(message: &str) -> &str {
        let (available, rest) = message
            .strip_prefix("The destination has ")
            .and_then(|text| text.split_once(" free, and writing "))
            .unwrap_or_else(|| panic!("missing space warning: {message}"));
        let (amount, unit) = available.split_once(' ').unwrap();
        assert!(
            amount
                .parse::<f64>()
                .is_ok_and(|value| value.is_finite() && value >= 0.0)
        );
        assert!(matches!(
            unit,
            "bytes" | "KiB" | "MiB" | "GiB" | "TiB" | "PiB"
        ));
        assert!(rest.ends_with("ArcForge keeps free; nothing was written."));
        rest
    }
    window.create();
    let form = window.form();
    assert_eq!(form.page, window.page_of(Step::Save));
    let problem = window.row(Step::Save, key::PROBLEM).label;
    assert_eq!(reason(&problem), reason(&note));
    assert!(window.find(Step::Save, key::ROOM).is_none());
    let mut entries = std::fs::read_dir(window.folder.path()).unwrap();
    assert_eq!(entries.next().unwrap().unwrap().file_name(), "Film");
    assert!(entries.next().is_none(), "Create left an output or stage");
    // Nothing looks into the folder for a format without such a reason.
    window.kind("ZIP");
    window.settle();
    assert!(window.draft().part_size().is_some());
    assert!(window.creation().room.is_none());
    assert!(window.find(Step::Save, key::ROOM).is_none());
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_out_is_named_and_a_format_without_links_leaves_it_out() {
    let mut window = Window::new();
    window.write("Notes/readme.txt", b"hello");
    std::os::unix::fs::symlink("readme.txt", window.path("Notes/latest")).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", window.path("Notes/hosts")).unwrap();
    window
        .workspace
        .dispatch_command(WorkspaceCommand::NewArchive, &window.context);
    window.send(FormEvent::Files(vec![window.path("Notes")]));
    window.settle();
    let note = window.row(Step::Files, key::LINKS).label;
    assert_eq!(
        note,
        "“Notes/hosts” is a link to “/etc/hosts”. On another computer it can lead somewhere else or nowhere."
    );
    window.kind("7z");
    assert!(window.find(Step::Files, key::LINKS).is_none());
    assert_eq!(window.creation().contents.count(contents::View::LeftOut), 2);
    assert!(window.can_create(), "links are left out by rule");
    window.kind("ZIP");
    window.create();
    let error = window.workspace.error.take().expect("a warning after it");
    assert!(error.contains("/etc/hosts"), "{error}");
    assert_eq!(window.entries().len(), 4);
}

#[test]
fn compressing_one_file_reports_its_phase_share_and_bytes() {
    let sample = |phase, done, total| CreateProgress {
        phase,
        entries_done: 0,
        entries_total: 1,
        bytes_done: done,
        bytes_total: total,
    };
    let file = Some(std::ffi::OsStr::new("Agenda.txt"));
    for (sample, format, file, number, text) in [
        (
            sample(CreatePhase::Writing, 3 << 20, 8 << 20),
            "XZ",
            file,
            None,
            "Compressing Agenda.txt as XZ · 37% · 3.0 MiB of 8.0 MiB",
        ),
        (
            sample(CreatePhase::Verifying, 8 << 20, 8 << 20),
            "XZ",
            file,
            None,
            "Verifying the XZ file · 100% · 8.0 MiB of 8.0 MiB",
        ),
        (
            sample(CreatePhase::Publishing, 0, 8 << 20),
            "gzip",
            file,
            None,
            "Saving the gzip file…",
        ),
        (
            sample(CreatePhase::Writing, 1 << 20, 4 << 20),
            "gzip",
            file,
            Some((2, 5)),
            "Compressing Agenda.txt as gzip, 2 of 5 · 25% · 1.0 MiB of 4.0 MiB",
        ),
        // An empty file is done as soon as it starts.
        (
            sample(CreatePhase::Writing, 0, 0),
            "gzip",
            None,
            None,
            "Compressing the file as gzip · 100% · 0 B of 0 B",
        ),
    ] {
        assert_eq!(stream_progress(sample, format, file, number), text);
    }
}

/// Labels of rows are in sentence case on every system; only headings and
/// buttons follow it.
#[test]
fn row_labels_are_in_sentence_case() {
    let names = ["RAR", "TAR", "ZIP", "ZIP64", "Git"];
    let mut window = Window::open(&["notes.txt", "data.csv"]);
    let mut seen = 0;
    for kind in ["ZIP", "7z", "TAR", "RAR"] {
        window.kind(kind);
        window.toggle(Step::Compression, key::ADVANCED, true);
        window.choose(Step::Parts, key::PARTS, "Several parts");
        for step in Step::ALL {
            window.send(FormEvent::Page(window.page_of(step)));
            let form = window.form();
            for row in &form.pages[form.page].rows {
                if matches!(row.control, Control::Heading | Control::Note { .. }) {
                    continue;
                }
                for word in row.label.split(' ').skip(1) {
                    let titled = word.starts_with(|first: char| first.is_uppercase());
                    assert!(!titled || names.contains(&word), "{}", row.label);
                }
                seen += 1;
            }
        }
    }
    assert!(seen > 40, "{seen}");
}

#[test]
fn windows_labels_are_in_sentence_case() {
    for (title, sentence) in [
        ("New Archive", "New archive"),
        ("Add Files…", "Add files…"),
        ("ZIP Write Limits", "ZIP write limits"),
        ("Use TAR with Zstandard", "Use TAR with Zstandard"),
        ("Save as Preset…", "Save as preset…"),
    ] {
        assert_eq!(windows_case(title), sentence);
    }
}

#[test]
fn a_spare_part_replaces_a_share_of_the_parts() {
    let draft = Draft {
        kind: ArchiveKind::Rar,
        parts: Some(1_000_000),
        spare: Some(RarRecoveryVolumes::Percent(30)),
        ..Draft::default()
    };
    let CreateFormat::Rar(rar) = draft.format() else {
        panic!("a RAR");
    };
    assert_eq!(rar.recovery_volumes, Some(RarRecoveryVolumes::Percent(30)));
}

/// Desktops with X11 still send the archive window its input under a window
/// that the app draws.
#[test]
fn the_archive_window_takes_no_input_beside_the_window() {
    let press = || egui::RawInput {
        events: vec![egui::Event::Text("a".into())],
        ..Default::default()
    };
    let mut workspace = ArchiveWorkspace::default();
    let context = egui::Context::default();
    let mut input = press();
    workspace.hold_input_under_a_dialog(&mut input);
    assert_eq!(input.events.len(), 1);
    workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
    workspace.hold_input_under_a_dialog(&mut input);
    assert!(input.events.is_empty());
    workspace.apply_form_event(FormWindow::NewArchive, FormEvent::Closed, &context);
    let mut input = press();
    workspace.hold_input_under_a_dialog(&mut input);
    assert_eq!(input.events.len(), 1);
}

/// The text under the list says what a person wants to know, without the
/// words of the format.
#[test]
fn the_text_of_a_file_has_its_place_time_and_permissions() {
    let mut window = Window::open(&["notes.txt"]);
    let Control::Table(files) = window.row(Step::Files, key::FILES).control else {
        panic!("the page Files has a list");
    };
    assert_eq!(files.selected, Some(0), "the text is never empty");
    let text = &files.rows[0].detail;
    assert!(text.starts_with(&native_path::display(&window.path("notes.txt"))));
    assert!(text.contains("\nChanged 20"), "{text}");
    assert_eq!(text.contains(" · Permissions 0"), cfg!(unix), "{text}");
    assert!(!text.contains("mode") && !text.contains("disk"), "{text}");
    assert_eq!(contents::counted(3000, "file", "files"), "3,000 files");
}

/// One way to change an answer behind the window, in the state itself.
type Change = (&'static str, fn(&mut NewArchive));

/// Every answer that Create reads, each changed alone.
fn changes() -> Vec<Change> {
    vec![
        ("the format", |it| it.draft.kind = ArchiveKind::Tar(None)),
        ("the purpose", |it| {
            it.draft
                .choose_purpose(kinds::Purpose::Linux, BuildVariant::Full.into());
        }),
        ("the protection", |it| {
            it.draft.password = PasswordPolicy::None
        }),
        ("the hidden names", |it| it.draft.hide_names = false),
        ("the password, gone", |it| it.typed = Typed::Nothing),
        ("the password, two different", |it| {
            it.typed = Typed::Differs;
        }),
        ("the password, another", |it| {
            it.typed = Typed::Password {
                password: ArchivePassword::new("other".into()).unwrap(),
                text: None,
            };
        }),
        ("the stored password", |it| {
            it.stored = ArchivePassword::new("stored".into());
        }),
        ("what is remembered", |it| it.remember_password = true),
        ("the level", |it| {
            it.draft.effort = Some(kinds::Effort::Store);
        }),
        ("solid blocks", |it| it.draft.solid = Some(true)),
        ("the dictionary", |it| {
            it.draft.dictionary = Some(1 << 20);
        }),
        ("the parts", |it| it.draft.parts = Some(1 << 20)),
        ("the kind of parts", |it| {
            it.draft.cut = Some(VolumeKind::Numbered);
        }),
        ("the recovery data", |it| it.draft.recovery = Some(Some(10))),
        ("one for each", |it| {
            it.draft.kind = ArchiveKind::Zip;
            it.draft.each = true;
        }),
        ("the name", |it| it.draft.name = Some("Other.7z".into())),
        ("the folder", |it| {
            it.draft.folder = Some(std::env::temp_dir());
        }),
        ("what follows", |it| {
            it.draft.after.sources = SourceAction::Trash;
        }),
        ("the filter", |it| it.draft.gitignore = true),
        ("the files", |it| it.sources = Default::default()),
        ("the plan", |it| {
            it.inputs = None;
            it.planned = None;
            it.summary = PlanSummary::default();
        }),
        ("an own size", |it| {
            it.view.own_size = Some(("x".into(), Some("wrong".into())));
        }),
        ("everything", |it| {
            it.draft = Draft::default();
            it.typed = Typed::Nothing;
            it.stored = None;
            it.sources = Default::default();
            it.inputs = None;
            it.view = Default::default();
        }),
    ]
}

/// What the job was started with. The passwords stay out of the texts.
fn started(request: &crate::jobs::Request) -> (String, Option<(ArchivePassword, bool)>) {
    let Task::Create {
        inputs,
        destination,
        options,
        protection,
        after,
        ..
    } = &request.task
    else {
        panic!("a creation");
    };
    let mut files = Vec::new();
    inputs.for_each(&mut |plan| {
        files.extend(plan.items.iter().map(|item| item.source.clone()));
    });
    let encryption = protection.encryption().unwrap();
    let encryption = encryption.map(|it| (it.password.share(), it.encrypt_names));
    let what = format!("{files:?} {destination:?} {options:?} {}", after.is_some());
    (what, encryption)
}

/// Create is pressed for a 7z whose names are hidden. Then an answer changes,
/// at each moment before the job starts. The job is the one that Create was
/// pressed for, with its password.
#[test]
fn no_answer_that_changes_after_create_reaches_the_archive() {
    /// When the answer changes.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum When {
        Never,
        /// While the worker looks at the place.
        Checking,
        /// While the question about the name is on screen.
        Asked,
        /// After the check, before the work starts.
        Checked,
    }
    let run = |when: When, change: Option<Change>| {
        let mut window = Window::open(&["notes.txt"]);
        window.kind("7z");
        window.choose(
            Step::Protection,
            key::PROTECT,
            "A password for the files and their names",
        );
        window.password(same("tree frog"));
        window.settle();
        if when == When::Asked {
            window.write("notes.txt.7z", b"another archive");
        }
        let root = window.folder.path().display().to_string();
        let held = hold_jobs(&mut window.workspace);
        let apply = |window: &mut Window| {
            if let Some((_, change)) = change {
                change(window.workspace.new_archive.as_mut().unwrap());
            }
        };
        window.send(FormEvent::Finish);
        assert!(window.creation().locked());
        if when == When::Checking {
            assert_eq!(window.creation().stage, Stage::Checking);
            apply(&mut window);
        }
        while window.workspace.current.is_some() {
            window.workspace.poll();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        if when == When::Checked {
            assert_eq!(window.creation().stage, Stage::Checked);
            apply(&mut window);
        }
        if when == When::Asked {
            window
                .workspace
                .service_creation(&NoNativeParent, &window.context);
            assert_eq!(window.creation().stage, Stage::Taken);
            apply(&mut window);
            let label = window.asked().last().unwrap().labels[0].clone();
            window.answers.lock().unwrap().push_back(label);
        }
        for _ in 0..2 {
            window
                .workspace
                .service_creation(&NoNativeParent, &window.context);
        }
        let request = held
            .try_recv()
            .unwrap_or_else(|_| panic!("{when:?} {:?}: no job", change.map(|it| it.0)));
        let (what, encryption) = started(&request);
        // The text has the paths as Debug writes them.
        let root = root.escape_debug().to_string();
        (what.replace(&root, "ROOT"), encryption)
    };
    for when in [When::Checking, When::Checked, When::Asked] {
        let place = if when == When::Asked {
            when
        } else {
            When::Never
        };
        let (expected, _) = run(place, None);
        for change in changes() {
            let (what, encryption) = run(when, Some(change));
            assert_eq!(what, expected, "{when:?}: {}", change.0);
            let (password, names) =
                encryption.unwrap_or_else(|| panic!("{when:?}: {}: no password", change.0));
            assert!(names, "{when:?}: {}: the names are readable", change.0);
            assert!(password.matches(b"tree frog"), "{when:?}: {}", change.0);
        }
    }
}

/// The same to the end: the password is gone from the window, and the archive
/// still needs it.
#[test]
fn an_archive_that_lost_its_password_on_the_way_is_encrypted_all_the_same() {
    let mut window = Window::open(&["notes.txt"]);
    window.choose(Step::Protection, key::PROTECT, "A password for the files");
    window.password(same("tree frog"));
    window.send(FormEvent::Finish);
    // What the system's fields and lists still had to say.
    window.send(FormEvent::Password {
        row: key::PASSWORD,
        entry: PasswordEntry::Empty,
    });
    window.send(FormEvent::Choose {
        row: key::PROTECT,
        option: 0,
    });
    window.settle();
    let document = window.workspace.document.clone().expect("it is written");
    assert!(
        document
            .snapshot
            .entries
            .iter()
            .all(|entry| entry.encrypted)
    );
}

/// What the window sends while the check runs waits until the pages are open
/// again: then they have it, and the archive that failed never did.
#[test]
fn a_late_answer_waits_for_the_pages() {
    let mut window = Window::open(&["notes.txt"]);
    window.write("notes.txt.zip", b"another archive");
    window.send(FormEvent::Finish);
    window.settle();
    assert_eq!(window.creation().stage, Stage::Taken);
    window.send(FormEvent::Choose {
        row: key::PROTECT,
        option: 1,
    });
    window.send(FormEvent::Files(vec![window.path("gone.txt")]));
    let folder = window.path("output");
    std::fs::create_dir(&folder).unwrap();
    window
        .workspace
        .creation_folder_picked(Some(folder.clone()));
    assert!(!window.draft().protected());
    assert_eq!(window.creation().sources.len(), 1);
    window.answer("");
    window.settle();
    assert!(window.draft().protected());
    assert_eq!(window.creation().sources.len(), 2);
    assert_eq!(window.creation().folder(), Some(folder));
    assert!(!window.can_create(), "the password is missing");
}

/// The job looks itself: an archive that was to have a password is not
/// written without one, or with readable names.
#[test]
fn the_job_refuses_an_archive_without_its_protection() {
    let password = || ArchivePassword::new("tree frog".into());
    let draft = |kind, hide_names| Draft {
        kind,
        hide_names,
        password: PasswordPolicy::Ask,
        ..Draft::default()
    };
    for (draft, password, works) in [
        (draft(ArchiveKind::Zip, false), password(), true),
        (draft(ArchiveKind::SevenZip, true), password(), true),
        (draft(ArchiveKind::Zip, false), None, false),
        (draft(ArchiveKind::Zip, true), password(), false),
        (draft(ArchiveKind::Tar(None), false), password(), false),
        (Draft::default(), password(), true),
        (Draft::default(), None, true),
    ] {
        let protected = draft.protected();
        let protection = Protection::of(&draft, password);
        assert_eq!(protection.encryption().is_ok(), works, "{draft:?}");
        assert_eq!(protection.is_asked(), protected);

        let mut window = Window::open(&["notes.txt"]);
        window.settle();
        let mut order = window.creation().order().unwrap();
        order.protection = protection.clone();
        let refusal = order.refusal();
        assert_eq!(refusal.is_none(), works);
        if let Some(refusal) = refusal {
            assert_eq!(refusal.step, Step::Protection);
        }
        // Without the window: the job alone.
        let request = crate::jobs::Request {
            ticket: crate::jobs::Ticket {
                generation: 1,
                request: 1,
            },
            edition: BuildVariant::Full.into(),
            order: Default::default(),
            cancel: arcforge_core::archive::CancellationToken::new(),
            task: Task::Create {
                inputs: order.inputs.clone(),
                destination: window.path("made.zip"),
                options: draft.options(),
                protection,
                mode: ViewMode::List,
                after: None,
            },
            zip_write_profile: ZipWriteProfile::NoLimits,
        };
        let result = crate::jobs::execute(&request, &(Arc::new(|_| {}) as _));
        assert_eq!(result.is_ok(), works, "{draft:?}");
        assert_eq!(window.path("made.zip").exists(), works);
    }
}

/// A name leads to no other folder, whoever puts it into the answers.
#[test]
fn a_name_never_leaves_the_folder() {
    let mut window = Window::open(&["notes.txt"]);
    window.settle();
    let creation = window.workspace.new_archive.as_mut().unwrap();
    creation.draft.name = Some("../up.zip".into());
    let obstacle = creation.order().err().unwrap();
    assert_eq!(obstacle.step, Step::Save);
    creation.draft.name = None;
    let mut order = creation.order().unwrap();
    let found = PlaceFindings {
        free: Some("/elsewhere/free.zip".into()),
        ..PlaceFindings::default()
    };
    order.rename(&found).unwrap();
    let folder = window.folder.path();
    assert_eq!(order.destination().unwrap(), folder.join("free.zip"));
}

/// While Create works the window is locked: nothing can be chosen, no other
/// page opens and a second Create does nothing. A reason opens it again.
#[test]
fn the_pages_are_locked_while_create_works() {
    let mut window = Window::open(&["notes.txt"]);
    window.send(FormEvent::Page(window.page_of(Step::Save)));
    assert!(!window.form().assistant.unwrap().locked);
    window.write("notes.txt.zip", b"another archive");
    window.send(FormEvent::Finish);
    for _ in 0..2 {
        let form = window.form();
        let assistant = form.assistant.clone().unwrap();
        assert!(assistant.locked && !assistant.can_finish);
        let open = form.pages.iter().flat_map(|page| &page.rows);
        assert!(open.into_iter().all(|row| !row.enabled));
        window.send(FormEvent::Page(0));
        window.send(FormEvent::Finish);
        assert_eq!(window.form().page, form.page);
        // The second time the question about the name is on screen.
        window.settle();
    }
    assert_eq!(window.creation().stage, Stage::Taken);
    window.answer(platform_case("Change Name…").as_str());
    let assistant = window.form().assistant.unwrap();
    assert!(!assistant.locked && assistant.can_finish);
    assert!(window.creation().order.is_none());
}

/// Create that waits for the files is not pressed any more once an answer
/// changes, because nobody has seen the two together.
#[test]
fn a_change_while_create_waits_for_the_files_takes_it_back() {
    let mut window = Window::open(&["notes.txt"]);
    window.write("more.txt", b"more");
    window.send(FormEvent::Files(vec![window.path("more.txt")]));
    window.send(FormEvent::Finish);
    assert!(window.creation().create_when_ready && window.creation().locked());
    window.send(FormEvent::Toggle {
        row: key::EACH,
        on: true,
    });
    assert!(!window.creation().create_when_ready);
    window.settle();
    assert_eq!(window.creation().stage, Stage::Open);
    assert!(!window.path("notes.txt.zip").exists());
}

/// The archive window closes while New Archive is open. Nobody is asked about
/// answers that nobody gave; answers of a person are asked about once.
#[test]
fn the_archive_window_asks_before_the_answers_are_lost() {
    let mut window = Window::new();
    window.write("notes.txt", b"notes");
    let files = vec![window.path("notes.txt")];
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    window
        .workspace
        .new_archive_from_files(files.clone(), &window.context);
    window.settle();
    window.send(FormEvent::Page(window.page_of(Step::Compression)));
    window.send(FormEvent::Toggle {
        row: key::ADVANCED,
        on: true,
    });
    assert!(
        !window.workspace.hold_window_close(),
        "nothing was answered"
    );
    assert!(window.asked().is_empty());

    for (label, stays) in [("", true), ("Discard", false)] {
        let mut window = Window::open(&["notes.txt"]);
        window.choose(Step::Compression, key::LEVEL, "Smallest");
        assert!(window.workspace.hold_window_close());
        assert!(window.workspace.hold_window_close(), "it waits");
        window.settle();
        let asked = window.asked().clone();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].question, "Discard the new archive?");
        window.answer(label);
        assert_eq!(window.workspace.new_archive.is_some(), stays);
        assert_eq!(window.workspace.take_window_close_canceled(), stays);
        if stays {
            assert_eq!(window.chosen(Step::Compression, key::LEVEL), "Smallest");
        } else {
            assert!(!window.workspace.hold_window_close());
        }
        assert_eq!(window.asked().len(), 1, "once");
    }
}

#[test]
fn changed_inputs_are_reported_separately_from_omissions() {
    let message = super::contents::changed_text;
    let shown = message(["one", "two", "three"].into_iter()).unwrap();
    assert!(shown.contains("“one” and 2 more items changed"), "{shown}");
    assert!(super::contents::changed_text(std::iter::empty()).is_none());
}

#[test]
fn short_form_opens_on_the_name_and_creates_without_changing_a_setting() {
    let mut window = Window::open(&["letter.txt"]);
    let form = window.form();
    assert_eq!(form.brief().unwrap().focus, key::NAME);
    assert!(matches!(
        form.row(key::PURPOSE).unwrap().control,
        Control::Choice { .. }
    ));
    assert!(matches!(
        form.row(key::PROTECT).unwrap().control,
        Control::Toggle(false)
    ));
    assert!(form.row(key::FILES).is_none());
    assert!(form.row(key::PASSWORD).is_none());
    assert!(form.row(key::PRESET).is_none());
    assert_eq!(form.next_page(), None);
    window.create();
    assert_eq!(window.entries(), ["letter.txt"]);
}

#[test]
fn short_form_keeps_the_advanced_choices_and_explains_them() {
    let mut window = Window::open(&["letter.txt", "a.txt"]);
    window.send(FormEvent::Detail(true));
    assert!(window.form().brief().is_none());
    window.send(FormEvent::Page(window.page_of(Step::Parts)));
    window.send(FormEvent::Choose {
        row: key::PARTS,
        option: 1,
    });
    let size = window.draft().parts.unwrap();
    window.send(FormEvent::Detail(false));
    assert!(window.form().brief().unwrap().notice.contains("parts of"));
    assert_eq!(window.draft().parts, Some(size));
    window.send(FormEvent::Toggle {
        row: key::PROTECT,
        on: true,
    });
    assert!(window.form().row(key::PASSWORD).is_some());
    window.send(FormEvent::Detail(true));
    assert!(window.draft().protected());
    assert_eq!(window.draft().parts, Some(size));
}

#[test]
fn short_form_is_per_window_and_the_preference_starts_on_files() {
    let mut window = Window::new();
    window.workspace.stored.set_new_archive_steps(true);
    window.start(&["one.txt"]);
    assert!(window.form().brief().is_none());
    assert_eq!(window.form().page, 0);
    window.send(FormEvent::Detail(false));
    assert!(window.form().brief().is_some());
    assert!(window.workspace.stored.new_archive_steps());
}

#[test]
fn short_form_has_only_the_choices_of_the_level() {
    let mut window = Window::new();
    window.workspace.edition = BuildVariant::Free.into();
    window.start(&["one.txt"]);
    let form = window.form();
    assert!(form.brief().is_some());
    assert!(form.row(key::PROTECT).is_none());
    let Control::Choice { options, .. } = &form.row(key::PURPOSE).unwrap().control else {
        panic!("a list of purposes");
    };
    assert!(!options.iter().any(|option| option.contains("repaired")));
    window.send(FormEvent::Toggle {
        row: key::SHOW_FILES,
        on: true,
    });
    assert_eq!(cells(window.form().row(key::FILES).unwrap()).len(), 1);
}
