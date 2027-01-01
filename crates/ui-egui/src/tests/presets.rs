//! Saved presets (#48): the page in Settings, the window that edits one, and
//! what they leave in the settings file and the credential store.

use std::collections::VecDeque;
use std::sync::Mutex;

use arcforge_core::archive::credentials::{
    CredentialId, CredentialKey, MemoryStore, RememberedPasswords, StoreKind,
};
use arcforge_core::archive::post_action::{Placeholder, ProgramArgument, SourceAction};
#[cfg(any(target_os = "macos", arcforge_variant = "app-store"))]
use arcforge_core::archive::post_action::{PostActionPlan, ProgramAction};
use arcforge_core::archive::preset::{
    CreateOutputs, CreatePreset, DestinationPolicy, PasswordPolicy, Preset, PresetFile,
    PresetFormat, PresetKind, PresetLevel,
};
use arcforge_core::archive::rar::RarVersion;
use arcforge_core::settings::{self, Settings, saved::Saved};
use arcforge_form::{Control, Form, FormEvent, Row, Table};
use zeroize::Zeroizing;

use super::*;
use crate::forms::PresetPath;
use crate::new_archive::platform_case;
use crate::{FormHost, FormUpdate, FormWindow, PasswordAnswer, SettingsPage};

const PRESET: FormWindow = FormWindow::Preset;
const SETTINGS: FormWindow = FormWindow::Settings;

/// A workspace with Settings open at Presets and a settings file.
struct Desk {
    workspace: ArchiveWorkspace,
    context: egui::Context,
    folder: tempfile::TempDir,
}

impl Desk {
    fn new(host: FormHost) -> Self {
        Self::with(host, &Settings::default())
    }

    fn with(host: FormHost, settings: &Settings) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.json");
        settings.save(&file).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace {
            repaint: Some(context.clone()),
            ..Default::default()
        };
        workspace.set_form_host(host);
        workspace.load_settings(file, &context);
        workspace.open_settings(Some(SettingsPage::Presets));
        Self {
            workspace,
            context,
            folder,
        }
    }

    fn file(&self) -> PathBuf {
        self.folder.path().join("settings.json")
    }

    fn form(&mut self, window: FormWindow) -> Form {
        self.workspace
            .form(window, &self.context)
            .expect("the window is open")
    }

    fn rows(&mut self, window: FormWindow) -> Vec<Row> {
        let form = self.form(window);
        form.pages.into_iter().flat_map(|page| page.rows).collect()
    }

    fn row(&mut self, window: FormWindow, label: &str) -> Row {
        self.rows(window)
            .into_iter()
            .find(|row| row.label == label)
            .unwrap_or_else(|| panic!("no row {label:?}"))
    }

    fn send(&mut self, window: FormWindow, event: FormEvent) {
        self.workspace
            .apply_form_event(window, event, &self.context);
    }

    fn press(&mut self, window: FormWindow, label: &str, title: &str) {
        let row = self.row(window, label);
        let table = table(&row);
        let button = table
            .buttons
            .iter()
            .find(|button| button.title == platform_case(title))
            .unwrap_or_else(|| panic!("no button {title:?}"));
        assert!(button.enabled, "{title} is unavailable");
        self.send(
            window,
            FormEvent::TableButton {
                row: row.key,
                button: button.key,
                item: table.selection().map(|row| row.key),
            },
        );
    }

    fn choose(&mut self, label: &str, option: &str) {
        let row = self.row(PRESET, label);
        let Control::Choice { options, .. } = &row.control else {
            panic!("{label} is no choice")
        };
        let option = options
            .iter()
            .position(|shown| *shown == platform_case(option) || shown == option)
            .unwrap_or_else(|| panic!("{label} has no {option:?}: {options:?}"));
        self.send(
            PRESET,
            FormEvent::Choose {
                row: row.key,
                option,
            },
        );
    }

    fn type_in(&mut self, label: &str, text: &str) {
        let row = self.row(PRESET, label);
        self.send(
            PRESET,
            FormEvent::Edit {
                row: row.key,
                text: text.into(),
            },
        );
    }

    /// Take `path` in the panel that was asked for. A headless window has
    /// no native handle to show one over.
    fn pick(&mut self, path: Option<PathBuf>) -> PresetPath {
        let asked = self.workspace.native_picker_request.take();
        let Some(NativePickerPurpose::Preset { purpose, id }) = asked else {
            panic!("{asked:?}")
        };
        if let Some(path) = path {
            self.workspace
                .preset_path_picked(purpose, &id, path, &self.context);
        }
        self.workspace.finish_preset_jobs(&self.context);
        purpose
    }

    fn saved(&self, name: &str) -> Saved<Preset> {
        self.workspace
            .presets
            .named(name)
            .unwrap_or_else(|| panic!("no preset {name:?}"))
            .clone()
    }

    fn preset(&self, name: &str) -> Preset {
        self.saved(name).value.expect("it can be read")
    }

    /// Wait until every change is in the file, and read it.
    fn written(&mut self) -> Settings {
        #[cfg(target_os = "macos")]
        if self.workspace.appkit_forms() {
            self.workspace.await_preset_write();
        }
        // Dropping the saver waits for what it has not written.
        self.workspace.settings_saver = None;
        Settings::load(&self.file()).unwrap()
    }
}

#[track_caller]
fn table(row: &Row) -> &Table {
    match &row.control {
        Control::Table(table) => table,
        _ => panic!("expected a table in the preset form"),
    }
}

#[track_caller]
fn selected(row: &Row) -> &str {
    match &row.control {
        Control::Choice { options, selected } => &options[*selected],
        _ => panic!("expected a choice in the preset form"),
    }
}

// The non-AppKit editor commits individual actions immediately.
fn immediate_host() -> FormHost {
    if cfg!(target_os = "macos") {
        FormHost::Drawn
    } else {
        FormHost::Modeless
    }
}

fn full(name: &str) -> PathBuf {
    std::env::temp_dir().join(name)
}

#[test]
fn a_new_preset_is_edited_in_its_window_and_saved_as_it_is_changed() {
    let mut desk = Desk::new(immediate_host());
    desk.press(SETTINGS, "Presets", "New…");
    assert_eq!(desk.form(PRESET).title, "Preset “New archive”");
    let listed = desk.row(SETTINGS, "Presets");
    assert_eq!(table(&listed).selected, Some(0));
    assert_eq!(
        table(&listed).rows[0].cells,
        ["New archive", "", "", "Nothing yet"]
    );

    // Windows writes titles in sentence case, but a name is the user's own.
    desk.type_in("Name", "Team Release");
    assert_eq!(desk.form(PRESET).title, "Preset “Team Release”");
    assert_eq!(desk.form(PRESET).subtitle, "Team Release");
    desk.type_in("Name", "Release");
    desk.choose("Format", "RAR 5");
    desk.choose("Level", "Smallest");
    desk.choose("Destination", "Choose Folder…");
    assert_eq!(desk.pick(Some(full("releases"))), PresetPath::Destination);
    let toggle = desk.row(PRESET, "Start new archives with this preset");
    desk.send(
        PRESET,
        FormEvent::Toggle {
            row: toggle.key,
            on: true,
        },
    );
    let Preset::Create(values) = desk.preset("Release") else {
        panic!("it is for new archives")
    };
    assert_eq!(values.format, Some(PresetFormat::Rar(RarVersion::Rar5)));
    assert_eq!(values.level, Some(PresetLevel::Smallest));
    assert_eq!(
        values.destination,
        Some(DestinationPolicy::Folder(full("releases")))
    );

    // The Drop Bar of a window without an archive shows it (#103).
    let drop_bar = desk.row(PRESET, "Show in the Drop Bar");
    desk.send(
        PRESET,
        FormEvent::Toggle {
            row: drop_bar.key,
            on: true,
        },
    );

    let listed = desk.row(SETTINGS, "Presets");
    let cells = &table(&listed).rows[0].cells;
    assert_eq!(cells[1], "Yes", "the default");
    assert_eq!(cells[2], "Yes", "in the Drop Bar");
    assert!(cells[3].starts_with("RAR 5, Smallest"), "{cells:?}");

    let written = desk.written();
    let default = written.default_preset(PresetKind::Create).unwrap();
    assert_eq!(default.name, "Release");
    assert_eq!(default.value.unwrap(), desk.preset("Release"));
    let shown: Vec<_> = written
        .drop_bar_presets()
        .into_iter()
        .map(|preset| preset.name)
        .collect();
    assert_eq!(shown, ["Release"]);
}

#[test]
fn every_choice_shows_what_was_chosen() {
    for kind in PresetKind::ALL {
        let mut desk = Desk::new(immediate_host());
        let list = desk.row(SETTINGS, "Presets");
        let filter = PresetKind::ALL.iter().position(|other| *other == kind);
        desk.send(
            SETTINGS,
            FormEvent::Filter {
                row: list.key,
                filter: filter.unwrap(),
            },
        );
        desk.press(SETTINGS, "Presets", "New…");
        let formats = match kind {
            PresetKind::Create => PresetFormat::writable(),
            PresetKind::Extract => vec![PresetFormat::Zip],
        };
        for format in formats {
            if kind == PresetKind::Create {
                desk.choose("Format", &format.label());
            }
            for row in desk.rows(PRESET) {
                let Control::Choice { options, .. } = &row.control else {
                    continue;
                };
                if row.label == "Format" || !row.enabled {
                    continue;
                }
                for option in (0..options.len()).rev() {
                    if options[option].ends_with('…') {
                        continue;
                    }
                    desk.send(
                        PRESET,
                        FormEvent::Choose {
                            row: row.key,
                            option,
                        },
                    );
                    let now = desk.row(PRESET, &row.label);
                    assert_eq!(selected(&now), options[option], "{format:?} {}", row.label);
                }
                // The first option sets nothing, so the next format starts
                // as a new preset does.
            }
        }
        let presets = desk.workspace.presets.clone();
        let [only] = presets.items() else {
            panic!("{presets:?}")
        };
        match only.value.as_ref().unwrap() {
            Preset::Create(values) => {
                assert_eq!(values.level, None);
                assert_eq!(values.password, None);
                assert_eq!(values.after, None, "an empty plan is none");
            }
            Preset::Extract(values) => {
                assert_eq!(*values, Default::default());
            }
        }
    }
}

#[test]
fn another_format_takes_the_options_it_cannot_use_with_it() {
    let mut desk = Desk::new(immediate_host());
    desk.press(SETTINGS, "Presets", "New…");
    desk.choose("Format", "RAR 5");
    desk.choose("Volume size", "100 MB");
    desk.choose("Recovery volumes", "10% of the volumes");
    desk.choose("Password", "Ask each time");
    desk.choose("Encrypt the names", "On");
    desk.choose("Format", "ZIP");
    // A ZIP keeps the password, and cannot hide the names.
    assert_eq!(selected(&desk.row(PRESET, "Password")), "Ask each time");
    let names = desk.row(PRESET, "Encrypt the names");
    assert!(!names.enabled);
    assert!(names.detail.contains("cannot hide"), "{}", names.detail);
    desk.choose("Archives", "One archive for each item");
    desk.choose("Format", "7z");
    let Preset::Create(values) = desk.preset("New archive") else {
        panic!("it is for new archives")
    };
    assert_eq!(
        values,
        arcforge_core::archive::preset::CreatePreset {
            format: Some(PresetFormat::SevenZip),
            // A 7z has volumes too.
            volume_size: Some(100_000_000),
            password: Some(PasswordPolicy::Ask),
            ..Default::default()
        }
    );
    let password = desk.row(PRESET, "Password");
    assert!(password.enabled);
    assert_eq!(selected(&password), "Ask each time");
    assert!(!desk.row(PRESET, "Archives").detail.contains("Cannot"));

    // What cannot work is said at its setting and can be taken out.
    desk.choose("Archives", "One archive for each item");
    let outputs = desk.row(PRESET, "Archives");
    assert_eq!(selected(&outputs), "One archive for each item");
    assert!(
        outputs.detail.starts_with("Cannot be used: "),
        "{}",
        outputs.detail
    );
    desk.choose("Archives", "Not set");
    let Preset::Create(values) = desk.preset("New archive") else {
        panic!("it is for new archives")
    };
    assert_eq!(values.outputs, None::<CreateOutputs>);
}

#[cfg_attr(arcforge_variant = "app-store", ignore = "it runs no programs")]
#[test]
fn programs_are_chosen_ordered_and_given_arguments() {
    let mut desk = Desk::new(immediate_host());
    desk.press(SETTINGS, "Presets", "New…");
    for name in ["scan", "upload"] {
        desk.press(PRESET, "Programs to run", "Add…");
        assert_eq!(desk.pick(Some(full(name))), PresetPath::Program);
    }
    desk.type_in("Arguments", "--to \"a b\" {result}");
    desk.choose("Time limit", "1 hour");
    let plan = desk.preset("New archive").after().unwrap().clone();
    assert_eq!(plan.programs[0].program, full("scan"));
    assert!(plan.programs[0].arguments.is_empty());
    assert_eq!(plan.programs[1].time_limit_seconds, 3600);
    assert_eq!(
        plan.programs[1].arguments,
        [
            ProgramArgument::Text("--to".into()),
            ProgramArgument::Text("a b".into()),
            ProgramArgument::Placeholder(Placeholder::Result),
        ]
    );
    let shown = desk.row(PRESET, "Programs to run");
    assert_eq!(
        table(&shown).rows[1].cells,
        ["upload", "--to \"a b\" {result}"]
    );
    assert_eq!(table(&shown).selected, Some(1));
    // A path in the list is the one in the field (#794).
    let path = full("tools").join("copy.sh").display().to_string();
    desk.type_in("Arguments", &path);
    let shown = desk.row(PRESET, "Programs to run");
    assert_eq!(table(&shown).rows[1].cells[1], path);
    desk.type_in("Arguments", "--to \"a b\" {result}");

    // A typing error stays in the field with the reason, and saves nothing.
    desk.type_in("Arguments", "{reslt}");
    let refused = desk.row(PRESET, "Arguments");
    assert!(refused.detail.contains("{result}"), "{}", refused.detail);
    assert!(matches!(&refused.control, Control::Text { value, .. } if value == "{reslt}"));
    assert_eq!(desk.preset("New archive").after(), Some(&plan));

    desk.press(PRESET, "Programs to run", "Move Up");
    let moved = desk.preset("New archive").after().unwrap().clone();
    assert_eq!(moved.programs[0], plan.programs[1]);
    desk.press(PRESET, "Programs to run", "Remove");
    desk.press(PRESET, "Programs to run", "Remove");
    assert_eq!(desk.preset("New archive").after(), None);
    assert!(!desk.row(PRESET, "Arguments").enabled);

    // The user chose each of them here, so they were approved all along.
    desk.press(PRESET, "Programs to run", "Add…");
    desk.pick(Some(full("scan")));
    let written = desk.written();
    assert!(written.preset_programs_approved(&desk.saved("New archive")));
}

#[test]
fn the_sources_go_to_a_chosen_folder() {
    let mut desk = Desk::new(immediate_host());
    desk.press(SETTINGS, "Presets", "New…");
    desk.choose("Source files", "Move to a Folder…");
    // Cancel changes nothing.
    desk.pick(None);
    assert_eq!(desk.preset("New archive").after(), None);
    desk.choose("Source files", "Move to a Folder…");
    desk.pick(Some(full("done")));
    assert_eq!(
        desk.preset("New archive").after().unwrap().sources,
        SourceAction::Move {
            folder: full("done")
        }
    );
    assert!(selected(&desk.row(PRESET, "Source files")).ends_with("done"));
    desk.choose("Source files", "Stay where they are");
    assert_eq!(desk.preset("New archive").after(), None);
}

#[cfg_attr(arcforge_variant = "app-store", ignore = "it runs no programs")]
#[test]
fn an_imported_preset_runs_no_program_before_the_user_allows_it() {
    let source = {
        let mut desk = Desk::new(immediate_host());
        desk.press(SETTINGS, "Presets", "New…");
        desk.type_in("Name", "Release");
        desk.press(PRESET, "Programs to run", "Add…");
        desk.pick(Some(full("upload")));
        desk.press(SETTINGS, "Presets", "Export…");
        let target = desk.folder.path().join("release.json");
        let id = desk.saved("Release").id;
        assert_eq!(desk.workspace.preset_file_name(&id), "Release.json");
        assert_eq!(desk.pick(Some(target.clone())), PresetPath::Export);
        let note = desk.row(SETTINGS, "Presets").detail;
        assert!(note.starts_with("Exported to “release.json”"), "{note}");
        fs::read(target).unwrap()
    };
    assert_eq!(PresetFile::from_json(&source).unwrap().presets.len(), 1);

    let mut desk = Desk::new(immediate_host());
    let file = desk.folder.path().join("from a friend.json");
    fs::write(&file, &source).unwrap();
    let import = desk.row(SETTINGS, "Presets from a file");
    desk.send(SETTINGS, FormEvent::Press { row: import.key });
    desk.pick(Some(file.clone()));
    let list = desk.row(SETTINGS, "Presets");
    assert!(
        list.detail.contains("“Release”") && list.detail.contains("Allow their programs"),
        "{}",
        list.detail
    );
    assert_eq!(table(&list).selected, Some(0));
    let approved = |desk: &Desk| {
        desk.workspace
            .stored
            .preset_programs_approved(&desk.saved("Release"))
    };
    assert!(!approved(&desk));

    // A change here is not a permission for what came with the file.
    desk.press(SETTINGS, "Presets", "Edit…");
    desk.press(PRESET, "Programs to run", "Add…");
    desk.pick(Some(full("scan")));
    assert!(!approved(&desk));
    let allow = desk.row(PRESET, "Programs from another computer");
    desk.send(PRESET, FormEvent::Press { row: allow.key });
    assert!(approved(&desk));
    assert!(
        desk.rows(PRESET)
            .iter()
            .all(|row| row.label != "Programs from another computer")
    );
    let saved = desk.saved("Release");
    assert!(desk.written().preset_programs_approved(&saved));

    // The same file again gets another name, and a broken one adds nothing.
    desk.send(SETTINGS, FormEvent::Press { row: import.key });
    desk.pick(Some(file.clone()));
    assert!(
        !desk
            .workspace
            .stored
            .preset_programs_approved(&desk.saved("Release 2"))
    );
    fs::write(&file, "{}").unwrap();
    desk.send(SETTINGS, FormEvent::Press { row: import.key });
    desk.pick(Some(file));
    let note = desk.row(SETTINGS, "Presets").detail;
    assert!(note.starts_with("Nothing was imported from"), "{note}");
    assert_eq!(desk.workspace.presets.items().len(), 2);
}

#[test]
fn a_remembered_password_is_only_in_the_store_and_goes_with_its_preset() {
    let mut desk = Desk::new(immediate_host());
    let store = RememberedPasswords::new(Arc::new(MemoryStore::new(StoreKind::Keychain)));
    desk.workspace.set_credential_store(store.clone());
    let typed = Arc::new(Mutex::new(VecDeque::from([
        ("one", "two"),
        ("secret", "secret"),
        ("another", "another"),
    ])));
    desk.workspace
        .set_native_password_prompt(Box::new(move |_, _| {
            let (password, confirmation) = typed.lock().unwrap().pop_front().unwrap();
            Box::pin(std::future::ready(PasswordAnswer::Typed {
                password: Zeroizing::new(password.into()),
                confirmation: Some(Zeroizing::new(confirmation.into())),
                remember: false,
            }))
        }));
    let answer = |desk: &mut Desk| {
        desk.workspace
            .service_native_picker(&NoNativeParent, &desk.context);
        desk.workspace.finish_preset_jobs(&desk.context);
        // The former password is forgotten after the new one is saved.
        desk.workspace.finish_preset_jobs(&desk.context);
    };
    let kept = |desk: &Desk, name: &str| match desk.preset(name).password() {
        Some(PasswordPolicy::Stored(id)) => id.clone(),
        _ => panic!("expected a stored credential"),
    };
    let found = |id| {
        store
            .find(&CredentialKey::for_preset(id))
            .unwrap()
            .is_some()
    };

    desk.press(SETTINGS, "Presets", "New…");
    desk.choose("Format", "RAR 5");
    desk.choose("Password", "Remember a Password…");
    assert_eq!(
        desk.workspace.question_window(),
        (immediate_host() == FormHost::Modeless).then_some(PRESET)
    );
    // The two fields differ, so it is asked again.
    answer(&mut desk);
    assert!(desk.preset("New archive").password().is_none());
    answer(&mut desk);
    let first = kept(&desk, "New archive");
    assert!(found(&first));
    assert_eq!(
        selected(&desk.row(PRESET, "Password")),
        "The remembered password"
    );
    let text = fs::read_to_string({
        desk.written();
        desk.file()
    })
    .unwrap();
    assert!(!text.contains("secret"), "{text}");

    desk.press(SETTINGS, "Presets", "Duplicate");
    desk.choose("Password", "Remember Another One…");
    answer(&mut desk);
    let second = kept(&desk, "New archive");
    assert_ne!(first, second);
    assert!(found(&first), "the copy of the preset uses it");
    assert!(found(&second));

    // The copy is selected in the list.
    desk.press(SETTINGS, "Presets", "Remove");
    desk.written();
    assert!(!found(&first));
    desk.press(SETTINGS, "Presets", "Remove");
    desk.written();
    assert!(!found(&second));
    assert!(
        !desk.workspace.form_window_open(PRESET),
        "its window closes"
    );
    assert_eq!(desk.written().presets().items().len(), 0);
}

/// Nothing can find a password in the store once no preset refers to it.
#[test]
fn a_password_no_preset_uses_any_more_leaves_the_store() {
    let start = || {
        let mut desk = Desk::new(immediate_host());
        let memory = Arc::new(MemoryStore::new(StoreKind::Keychain));
        desk.workspace
            .set_credential_store(RememberedPasswords::new(memory.clone()));
        desk.workspace.set_native_password_prompt(Box::new(|_, _| {
            Box::pin(std::future::ready(PasswordAnswer::Typed {
                password: Zeroizing::new("secret".into()),
                confirmation: Some(Zeroizing::new("secret".into())),
                remember: false,
            }))
        }));
        desk.press(SETTINGS, "Presets", "New…");
        desk.choose("Format", "RAR 5");
        desk.choose("Password", "Remember a Password…");
        desk.workspace
            .service_native_picker(&NoNativeParent, &desk.context);
        (desk, memory)
    };
    type Change = fn(&mut Desk);
    let changes: [(&str, Change); 4] = [
        ("No password", |desk| desk.choose("Password", "No password")),
        ("Ask", |desk| {
            let row = desk.row(PRESET, "Password");
            let Control::Choice { options, .. } = &row.control else {
                panic!("no choice")
            };
            let ask = options
                .iter()
                .find(|option| option.starts_with("Ask"))
                .expect("a choice to ask")
                .clone();
            desk.choose("Password", &ask);
        }),
        ("not set", |desk| desk.choose("Password", "Not set")),
        ("a format without passwords", |desk| {
            desk.choose("Format", "CAB");
        }),
    ];
    for (what, change) in changes {
        let (mut desk, store) = start();
        desk.workspace.finish_preset_jobs(&desk.context);
        assert!(store.holds(b"secret"), "{what}");
        change(&mut desk);
        desk.written();
        assert!(!store.holds(b"secret"), "{what}");
        assert!(desk.workspace.error.is_none(), "{what}");
    }

    let (mut desk, store) = start();
    desk.workspace.finish_preset_jobs(&desk.context);
    assert!(store.holds(b"secret"));
    #[cfg(target_os = "macos")]
    let before = desk.preset("New archive");
    desk.workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    desk.workspace.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
    desk.workspace
        .service_reset_settings(&NoNativeParent, &desk.context);
    #[cfg(target_os = "macos")]
    {
        settle_settings_reset(&mut desk.workspace, &desk.context);
        let saved = desk.written();
        assert!(matches!(before.password(), Some(PasswordPolicy::Stored(_))));
        assert_eq!(
            saved
                .presets()
                .named("New archive")
                .unwrap()
                .value
                .as_ref()
                .unwrap(),
            &before
        );
        assert!(
            store.holds(b"secret"),
            "reset must keep the preset's credential"
        );
    }
    #[cfg(not(target_os = "macos"))]
    {
        desk.written();
        assert!(!store.holds(b"secret"), "a reset");
    }
    assert!(desk.workspace.error.is_none());

    // An unrelated setting or another format that supports passwords keeps it.
    let (mut desk, store) = start();
    desk.workspace.finish_preset_jobs(&desk.context);
    let preset = desk.preset("New archive");
    let Some(PasswordPolicy::Stored(credential)) = preset.password() else {
        panic!("the preset should refer to a stored password");
    };
    desk.choose("Level", "Smallest");
    desk.workspace.finish_preset_jobs(&desk.context);
    assert!(store.holds(b"secret"));
    desk.choose("Format", "7z");
    desk.workspace.finish_preset_jobs(&desk.context);
    assert!(store.holds(b"secret"));
    let Preset::Create(values) = desk.preset("New archive") else {
        panic!("it is for new archives");
    };
    assert_eq!(values.format, Some(PresetFormat::SevenZip));
    assert_eq!(
        values.password,
        Some(PasswordPolicy::Stored(credential.clone()))
    );

    // The preset is removed while its password is on the way to the store.
    let (mut desk, store) = start();
    desk.press(SETTINGS, "Presets", "Remove");
    desk.workspace.finish_preset_jobs(&desk.context);
    desk.workspace.finish_preset_jobs(&desk.context);
    assert_eq!(desk.written().presets().items().len(), 0);
    assert!(!store.holds(b"secret"));
}

#[test]
fn a_newer_settings_file_replacing_this_windows_copy_keeps_its_preset_password() {
    let id = CredentialId::new().unwrap();
    let key = CredentialKey::for_preset(&id);
    let store = RememberedPasswords::new(Arc::new(MemoryStore::new(StoreKind::Keychain)));
    let password = arcforge_core::archive::ArchivePassword::from_utf8(b"secret".to_vec()).unwrap();
    store.remember(&key, &password).unwrap();
    let mut settings = Settings::default();
    let mut presets = settings.presets();
    presets
        .add(
            "Work",
            Preset::Create(CreatePreset {
                format: Some(PresetFormat::Zip),
                password: Some(PasswordPolicy::Stored(id)),
                ..CreatePreset::default()
            }),
        )
        .unwrap();
    settings.set_presets(&presets);
    let mut desk = Desk::with(immediate_host(), &settings);
    desk.workspace.set_credential_store(store.clone());

    let mut future: serde_json::Value =
        serde_json::from_slice(&fs::read(desk.file()).unwrap()).unwrap();
    future["schema_version"] = 99.into();
    let bytes = serde_json::to_vec(&future).unwrap();
    fs::write(desk.file(), &bytes).unwrap();

    let row = desk.row(SETTINGS, "Presets");
    desk.send(
        SETTINGS,
        FormEvent::Select {
            row: row.key,
            item: Some(table(&row).rows[0].key),
        },
    );
    desk.press(SETTINGS, "Presets", "Remove");
    assert!(desk.workspace.presets.named("Work").is_none());
    desk.workspace.finish_preset_jobs(&desk.context);
    desk.written();
    assert_eq!(fs::read(desk.file()).unwrap(), bytes);
    assert!(store.find(&key).unwrap().is_some());
}

#[test]
fn a_newer_file_rejecting_a_preset_save_does_not_leave_its_new_password() {
    let mut desk = Desk::new(immediate_host());
    let memory = Arc::new(MemoryStore::new(StoreKind::Keychain));
    desk.workspace
        .set_credential_store(RememberedPasswords::new(memory.clone()));
    desk.workspace.set_native_password_prompt(Box::new(|_, _| {
        Box::pin(std::future::ready(PasswordAnswer::Typed {
            password: Zeroizing::new("secret".into()),
            confirmation: Some(Zeroizing::new("secret".into())),
            remember: false,
        }))
    }));
    desk.press(SETTINGS, "Presets", "New…");
    desk.choose("Format", "ZIP");
    desk.written();
    let mut future: serde_json::Value =
        serde_json::from_slice(&fs::read(desk.file()).unwrap()).unwrap();
    future["schema_version"] = 99.into();
    let bytes = serde_json::to_vec(&future).unwrap();
    fs::write(desk.file(), &bytes).unwrap();

    desk.choose("Password", "Remember a Password…");
    desk.workspace
        .service_native_picker(&NoNativeParent, &desk.context);
    desk.workspace.finish_preset_jobs(&desk.context);
    desk.written();

    assert_eq!(fs::read(desk.file()).unwrap(), bytes);
    assert!(!memory.holds(b"secret"));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_unreadable_settings_cannot_orphan_a_new_preset_password() {
    let mut desk = Desk::new(FormHost::Modeless);
    let memory = Arc::new(MemoryStore::new(StoreKind::Keychain));
    desk.workspace
        .set_credential_store(RememberedPasswords::new(memory.clone()));
    desk.workspace.set_native_password_prompt(Box::new(|_, _| {
        Box::pin(std::future::ready(PasswordAnswer::Typed {
            password: Zeroizing::new("temporary".into()),
            confirmation: Some(Zeroizing::new("temporary".into())),
            remember: false,
        }))
    }));
    desk.press(SETTINGS, "Presets", "New…");
    desk.choose("Format", "ZIP");
    desk.written();
    desk.choose("Password", "Remember a Password…");
    desk.workspace
        .service_native_picker(&NoNativeParent, &desk.context);
    // The response can arrive after this window has lost write access.
    desk.workspace.settings_recovery = Some(crate::preferences::SettingsRecovery::Unreadable);
    desk.workspace.finish_preset_jobs(&desk.context);
    desk.workspace.finish_preset_jobs(&desk.context);
    assert!(!memory.holds(b"temporary"));
    let Control::Choice { options, .. } = desk.row(PRESET, "Password").control else {
        panic!("no password choice")
    };
    assert!(!options.iter().any(|label| label.starts_with("Remember")));
    assert!(options.iter().any(|label| label.starts_with("Ask")));
}

#[test]
fn where_settings_is_a_dialog_the_preset_takes_its_place_and_gives_it_back() {
    let mut desk = Desk::new(FormHost::Modal);
    let windows = |desk: &mut Desk| {
        desk.workspace
            .take_form_updates(&desk.context)
            .into_iter()
            .map(|(window, update)| {
                let shown = match update {
                    FormUpdate::Show { .. } => "show",
                    FormUpdate::Update(_) => "update",
                    FormUpdate::Activate => "activate",
                    FormUpdate::Close => "close",
                };
                (window, shown)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(windows(&mut desk), [(SETTINGS, "show")]);
    desk.press(SETTINGS, "Presets", "New…");
    // One dialog closes before the next one opens.
    assert_eq!(windows(&mut desk), [(SETTINGS, "close")]);
    assert_eq!(windows(&mut desk), [(PRESET, "show")]);
    desk.choose("Destination", "Choose Folder…");
    assert_eq!(windows(&mut desk), [(PRESET, "close")]);
    desk.pick(Some(full("backup")));
    assert_eq!(windows(&mut desk), [(PRESET, "show")]);
    assert_eq!(
        selected(&desk.row(PRESET, "Destination")),
        crate::native_path::bounded(&full("backup"))
    );
    desk.send(PRESET, FormEvent::Closed);
    assert_eq!(windows(&mut desk), [(SETTINGS, "show")]);
    let form = desk.form(SETTINGS);
    assert_eq!(form.pages[form.page].title, "Presets");
}

#[test]
fn a_name_in_use_is_refused_and_stays_in_the_field() {
    let mut desk = Desk::new(immediate_host());
    desk.press(SETTINGS, "Presets", "New…");
    desk.type_in("Name", "Release");
    desk.press(SETTINGS, "Presets", "New…");
    desk.type_in("Name", "release");
    let name = desk.row(PRESET, "Name");
    assert_eq!(name.detail, "This name is in use. Choose another one.");
    assert!(matches!(&name.control, Control::Text { value, .. } if value == "release"));
    desk.type_in("Name", "Nightly");
    assert!(desk.row(PRESET, "Name").detail.is_empty());
    assert_eq!(desk.saved("Nightly").name, "Nightly");
}

#[test]
fn what_the_command_line_changes_meanwhile_is_kept_and_shown() {
    let mut desk = Desk::new(immediate_host());
    let file = desk.file();
    settings::update(&file, |settings| {
        let mut presets = settings.presets();
        presets
            .add("From the CLI", Preset::Create(Default::default()))
            .unwrap();
        settings.set_presets(&presets);
    })
    .unwrap();
    desk.press(SETTINGS, "Presets", "New…");
    desk.type_in("Name", "From the window");
    let names = |settings: &Settings| {
        settings
            .presets()
            .items()
            .iter()
            .map(|item| item.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&desk.written()), ["From the CLI", "From the window"]);

    // The window reads the file when it gets the keyboard again.
    let frame = |desk: &mut Desk, focused| {
        let input = egui::RawInput {
            focused,
            ..Default::default()
        };
        let workspace = &mut desk.workspace;
        let mut output = desk.context.run_ui(input, |ui| workspace.show(ui));
        output.textures_delta.clear();
    };
    frame(&mut desk, false);
    frame(&mut desk, true);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while desk.workspace.presets.items().len() < 2 {
        assert!(std::time::Instant::now() < deadline, "the file is not read");
        std::thread::sleep(std::time::Duration::from_millis(5));
        frame(&mut desk, true);
    }
    assert_eq!(
        names(&desk.workspace.stored),
        ["From the CLI", "From the window"]
    );
}

#[test]
fn a_preset_of_a_newer_version_is_listed_with_the_reason_and_kept() {
    let mut values = serde_json::to_value(serde_json::json!({
        "presets": [{"id": "x", "name": "Later", "value": {"version": 99, "kind": "create"}}]
    }))
    .unwrap();
    values["schema_version"] = settings::CURRENT_SETTINGS_VERSION.into();
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("settings.json");
    fs::write(&file, values.to_string()).unwrap();
    let mut desk = Desk::with(immediate_host(), &Settings::load(&file).unwrap());
    let row = desk.row(SETTINGS, "Presets");
    let list = table(&row);
    assert_eq!(list.rows[0].cells[0], "Later");
    assert!(list.rows[0].cells[3].starts_with("Cannot be used: "));
    let key = list.rows[0].key;
    desk.send(
        SETTINGS,
        FormEvent::Select {
            row: row.key,
            item: Some(key),
        },
    );
    let row = desk.row(SETTINGS, "Presets");
    let enabled: Vec<_> = table(&row)
        .buttons
        .iter()
        .filter(|button| button.enabled)
        .map(|button| button.title.clone())
        .collect();
    assert_eq!(enabled, ["New…", "Remove", "Export…"]);
    desk.press(SETTINGS, "Presets", "New…");
    let text = fs::read_to_string({
        desk.written();
        desk.file()
    })
    .unwrap();
    assert!(text.contains("99"), "{text}");
}

/// A preset made in another edition keeps its programs until the user takes
/// them out, and nothing here adds one.
#[cfg(arcforge_variant = "app-store")]
#[test]
fn a_sandboxed_edition_offers_no_programs() {
    let mut desk = Desk::new(immediate_host());
    desk.press(SETTINGS, "Presets", "New…");
    let labels = |desk: &mut Desk| -> Vec<String> {
        let rows = desk.rows(PRESET).into_iter();
        rows.map(|row| row.label).collect()
    };
    let without = labels(&mut desk);
    for label in ["Programs to run", "Arguments", "Time limit"] {
        assert!(without.iter().all(|shown| shown != label), "{label}");
    }

    let mut item = desk.saved("New archive");
    let Ok(Preset::Create(values)) = &mut item.value else {
        panic!("it is for new archives")
    };
    values.after = Some(PostActionPlan {
        programs: vec![ProgramAction::new(full("upload"))],
        notify: true,
        ..PostActionPlan::default()
    });
    let text = PresetFile::export(&[&item]).unwrap();
    let file = desk.folder.path().join("from another edition.json");
    fs::write(&file, text).unwrap();
    desk.press(SETTINGS, "Presets", "Remove");
    let import = desk.row(SETTINGS, "Presets from a file");
    assert!(!import.detail.contains("programs"), "{}", import.detail);
    desk.send(SETTINGS, FormEvent::Press { row: import.key });
    desk.pick(Some(file));
    let list = desk.row(SETTINGS, "Presets");
    assert!(
        list.detail.contains("does not run their programs"),
        "{}",
        list.detail
    );
    desk.press(SETTINGS, "Presets", "Edit…");
    let row = desk.row(PRESET, "Programs to run");
    assert_eq!(
        row.detail,
        "Cannot be used: this edition of ArcForge does not run programs."
    );
    desk.send(PRESET, FormEvent::Press { row: row.key });
    assert_eq!(labels(&mut desk), without);
    let after = desk.preset("New archive").after().cloned().unwrap();
    assert!(after.programs.is_empty() && after.notify);
}

/// A profile stays valid when the user changes method, grouping or writer.
#[test]
fn compression_controls_follow_the_writer_and_survive_reopening_the_settings() {
    let mut desk = Desk::new(immediate_host());
    desk.press(SETTINGS, "Presets", "New…");
    desk.choose("Format", "7z");
    assert!(!desk.row(PRESET, "Solid block size").enabled);
    desk.choose("Solid", "On");
    assert!(desk.row(PRESET, "Solid block size").enabled);
    desk.choose("Solid block size", "8 MiB");
    desk.choose("Dictionary limit", "64 KiB");
    desk.choose("Compression threads", "2");
    let written = desk.written();
    let mut desk = Desk::with(immediate_host(), &written);
    let Preset::Create(values) = desk.preset("New archive") else {
        panic!("creation preset")
    };
    assert_eq!(values.dictionary_size, Some(65536));
    assert_eq!(values.threads, Some(2));
    assert_eq!(values.solid_block_size, Some(8 << 20));
    let row = desk.row(SETTINGS, "Presets");
    assert_eq!(
        table(&row).rows[0].cells[3],
        "7z, 64 KiB dictionary, 2 threads, 8 MiB blocks"
    );
    desk.send(
        SETTINGS,
        FormEvent::Select {
            row: row.key,
            item: Some(table(&row).rows[0].key),
        },
    );
    desk.press(SETTINGS, "Presets", "Edit…");
    desk.choose("Level", "Store");
    for label in ["Compression threads", "Dictionary limit"] {
        let row = desk.row(PRESET, label);
        assert!(!row.enabled);
        assert_eq!(selected(&row), "Not set");
        assert!(row.detail.contains("Store"));
    }
    assert_eq!(selected(&desk.row(PRESET, "Solid block size")), "8 MiB");
    desk.choose("Solid", "Off");
    assert_eq!(selected(&desk.row(PRESET, "Solid block size")), "Not set");
    desk.choose("Level", "Level 4");
    desk.choose("Compression threads", "4");
    desk.choose("Dictionary limit", "16 MiB");
    desk.choose("Format", "ZIP");
    let Preset::Create(values) = desk.preset("New archive") else {
        panic!("creation preset")
    };
    assert_eq!(values.dictionary_size, None);
    assert_eq!(values.threads, None);
    assert_eq!(values.solid_block_size, None);
    assert!(desk.row(PRESET, "Compression").detail.contains("32 KiB"));
}

#[test]
fn name_pattern_edits_keep_only_the_last_valid_rule_on_disk() {
    let mut desk = Desk::new(immediate_host());
    desk.press(SETTINGS, "Presets", "New…");
    desk.type_in("Name pattern", "Weekly-{name}-final");
    let good = desk.preset("New archive");
    let Preset::Create(options) = &good else {
        unreachable!()
    };
    assert_eq!(
        options.name_pattern.as_ref().unwrap().as_str(),
        "Weekly-{name}-final"
    );
    desk.type_in("Name pattern", "../{name}");
    let row = desk.row(PRESET, "Name pattern");
    assert!(matches!(&row.control, Control::Text {value,..} if value == "../{name}"));
    assert_eq!(desk.preset("New archive"), good);
    assert_eq!(
        desk.written()
            .presets()
            .named("New archive")
            .unwrap()
            .value
            .as_ref(),
        Ok(&good)
    );
    desk.type_in("Name pattern", "");
    let Preset::Create(options) = desk.preset("New archive") else {
        unreachable!()
    };
    assert!(options.name_pattern.is_none());
}

#[test]
fn windows_review_keeps_imported_presets_out_of_the_profile_until_confirmed() {
    let mut desk = Desk::new(FormHost::Modeless);
    desk.workspace.windows_workspace = true;
    let path = desk.folder.path().join("Studio.json");
    let source = r#"{"version":1,"presets":[
        {"name":"Release","preset":{"version":2,"kind":"create","format":"zip","name_pattern":"Release-{name}"}},
        {"name":"Review copies","preset":{"version":1,"kind":"extract","existing_files":"keep_both"}}
    ]}"#;
    let start = |desk: &mut Desk| {
        fs::write(&path, source).unwrap();
        let row = desk.row(SETTINGS, "Presets from a file").key;
        desk.send(SETTINGS, FormEvent::Press { row });
        desk.pick(Some(path.clone()));
    };
    let size = egui::vec2(920., 620.);
    let frame = |desk: &mut Desk, tick, events| {
        native_workspace_frame(&desk.context, &mut desk.workspace, size, tick, events)
    };
    start(&mut desk);
    assert!(desk.workspace.presets.items().is_empty());
    let screen = frame(&mut desk, 0, vec![]);
    assert!(painted_text_rect(&screen, "Review presets").is_some());
    frame(
        &mut desk,
        1,
        archive_key(egui::Key::Escape, egui::Modifiers::NONE),
    );
    assert!(desk.workspace.form_window_open(SETTINGS));
    assert!(desk.workspace.presets.items().is_empty());
    assert!(
        Settings::load(&desk.file())
            .unwrap()
            .presets()
            .items()
            .is_empty()
    );

    start(&mut desk);
    // Confirmation uses the already reviewed contents.
    fs::write(&path, b"changed after review").unwrap();
    let screen = frame(&mut desk, 2, vec![]);
    let import = painted_text_rect(&screen, "Import 2 presets").unwrap().0;
    click_workspace(
        &desk.context,
        &mut desk.workspace,
        size,
        import.center(),
        egui::PointerButton::Primary,
        3,
    );
    assert_eq!(desk.workspace.presets.items().len(), 2);

    start(&mut desk);
    let screen = frame(&mut desk, 6, vec![]);
    assert!(painted_text_rect(&screen, "Release 2").is_some());
    assert!(painted_text_rect(&screen, "Review copies 2").is_some());
    let cancel = painted_text_rect(&screen, "Cancel").unwrap().0;
    click_workspace(
        &desk.context,
        &mut desk.workspace,
        size,
        cancel.center(),
        egui::PointerButton::Primary,
        7,
    );
    assert_eq!(desk.written().presets().items().len(), 2);
}

#[test]
fn windows_closing_settings_drops_an_unanswered_import() {
    let mut desk = Desk::new(FormHost::Modeless);
    desk.workspace.windows_workspace = true;
    let path = desk.folder.path().join("Imported.json");
    fs::write(
        &path,
        r#"{"version":1,"presets":[{"name":"Release","preset":{"version":1,"kind":"create"}}]}"#,
    )
    .unwrap();
    desk.workspace
        .preset_path_picked(PresetPath::Import, "", path, &desk.context);
    desk.send(SETTINGS, FormEvent::Closed);
    desk.workspace.open_settings(Some(SettingsPage::Presets));
    desk.workspace.finish_preset_jobs(&desk.context);
    assert!(desk.workspace.presets.items().is_empty());
    let screen = native_workspace_frame(
        &desk.context,
        &mut desk.workspace,
        egui::vec2(920., 620.),
        0,
        vec![],
    );
    assert!(painted_text_rect(&screen, "Review presets").is_none());
}

#[test]
fn windows_creation_preset_examples_follow_the_resolved_name_and_format() {
    let mut desk = Desk::new(FormHost::Modeless);
    desk.workspace.windows_workspace = true;
    desk.press(SETTINGS, "Presets", "New…");
    desk.type_in("Name pattern", "Release-{name}");
    let row = desk.row(PRESET, "Name pattern");
    assert!(matches!(row.control, Control::Text { live: true, .. }));
    assert!(
        row.detail.contains("Release-Field notes.zip"),
        "{}",
        row.detail
    );
    let before = desk.preset("New archive");
    let save = desk.row(PRESET, "Output name");
    assert!(save.enabled);
    desk.type_in("Name pattern", "../{name}");
    assert!(!desk.row(PRESET, "Output name").enabled);
    assert!(
        !desk
            .row(PRESET, "Name pattern")
            .detail
            .contains("Release-Field notes.zip")
    );
    desk.type_in("Name pattern", "Rejected-{name}");
    desk.send(PRESET, FormEvent::Closed);
    assert_eq!(desk.preset("New archive"), before);
    desk.press(SETTINGS, "Presets", "Edit…");
    desk.type_in("Name pattern", "Release-{name}");
    desk.send(PRESET, FormEvent::Press { row: save.key });
    assert!(!desk.workspace.form_window_open(PRESET));
    let Preset::Create(options) = desk.preset("New archive") else {
        unreachable!()
    };
    assert_eq!(options.name_pattern.unwrap().as_str(), "Release-{name}");
}
#[cfg(target_os = "macos")]
#[test]
fn mac_extraction_presets_keep_their_own_default_and_reject_a_stale_edit() {
    let mut settings = Settings::default();
    let mut list = settings.presets();
    let create = list
        .add("Release", Preset::Create(CreatePreset::default()))
        .unwrap();
    settings.set_presets(&list);
    settings.set_default_preset(&create).unwrap();
    let mut desk = Desk::with(FormHost::Modeless, &settings);
    let filter = PresetKind::ALL
        .iter()
        .position(|kind| *kind == PresetKind::Extract)
        .unwrap();
    let row = desk.row(SETTINGS, "Presets").key;
    desk.send(SETTINGS, FormEvent::Filter { row, filter });
    desk.press(SETTINGS, "Presets", "New…");
    desk.type_in("Name", "Review copies");
    let row = desk.row(PRESET, "Start extractions with this preset").key;
    desk.send(PRESET, FormEvent::Toggle { row, on: true });
    desk.choose("Destination", "Choose Folder…");
    desk.pick(Some(full("review")));
    desk.send(PRESET, FormEvent::Finish);
    let mut saved = desk.written();
    assert_eq!(
        saved.default_preset_id(PresetKind::Create),
        Some(create.as_str())
    );
    let extract = saved.default_preset(PresetKind::Extract).unwrap();
    let Preset::Extract(options) = extract.value.unwrap() else {
        unreachable!()
    };
    assert_eq!(
        options.destination,
        Some(DestinationPolicy::Folder(full("review")))
    );
    for finish in [false, true] {
        desk.press(SETTINGS, "Presets", "Edit…");
        desk.type_in("Name", "Revised");
        desk.send(PRESET, FormEvent::Toggle { row, on: false });
        if finish {
            let mut list = saved.presets();
            list.rename(&extract.id, "From another window").unwrap();
            saved.set_presets(&list);
            saved.save(&desk.file()).unwrap();
            desk.send(PRESET, FormEvent::Finish);
        } else {
            desk.send(PRESET, FormEvent::Closed);
        }
        let current = desk.written();
        assert_eq!(current.presets(), saved.presets());
        assert_eq!(
            current.default_preset_id(PresetKind::Extract),
            Some(extract.id.as_str())
        );
        assert_eq!(
            current.default_preset_id(PresetKind::Create),
            Some(create.as_str())
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_preset_password_reaches_the_store_only_when_saved() {
    use arcforge_core::archive::credentials::MemoryState;
    let mut desk = Desk::new(FormHost::Modeless);
    let memory = Arc::new(MemoryStore::new(StoreKind::Keychain));
    desk.workspace
        .set_credential_store(RememberedPasswords::new(memory.clone()));
    desk.workspace.set_native_password_prompt(Box::new(|_, _| {
        Box::pin(std::future::ready(PasswordAnswer::Typed {
            password: Zeroizing::new("temporary".into()),
            confirmation: Some(Zeroizing::new("temporary".into())),
            remember: false,
        }))
    }));
    for (save, state) in [
        (false, MemoryState::Unlocked),
        (true, MemoryState::Locked),
        (true, MemoryState::Unlocked),
    ] {
        memory.set_state(state);
        desk.press(SETTINGS, "Presets", "New…");
        desk.choose("Format", "ZIP");
        desk.choose("Password", "Remember a Password…");
        assert_eq!(desk.workspace.question_window(), Some(PRESET));
        desk.workspace
            .service_native_picker(&NoNativeParent, &desk.context);
        desk.workspace.finish_preset_jobs(&desk.context);
        assert!(!memory.holds(b"temporary"));
        if save {
            let path = desk.workspace.settings_path.take();
            desk.send(PRESET, FormEvent::Finish);
            assert!(desk.workspace.form_window_open(PRESET));
            assert!(!memory.holds(b"temporary"));
            desk.workspace.settings_path = path;
        }
        desk.send(
            PRESET,
            if save {
                FormEvent::Finish
            } else {
                FormEvent::Closed
            },
        );
        desk.workspace.finish_preset_jobs(&desk.context);
        let saved = desk.written();
        let kept = save && state == MemoryState::Unlocked;
        assert_eq!(saved.presets().items().len(), usize::from(kept));
        assert_eq!(memory.holds(b"temporary"), kept);
        assert!(
            !fs::read_to_string(desk.file())
                .unwrap()
                .contains("temporary")
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_edit_a_preset_as_one_change_and_cancel_without_touching_defaults() {
    let mut desk = Desk::new(FormHost::Modeless);
    desk.press(SETTINGS, "Presets", "New…");
    desk.type_in("Name", "Release");
    desk.type_in("Name pattern", "Release-{name}");
    desk.choose("Format", "7z");
    assert!(
        desk.row(PRESET, "Name pattern")
            .detail
            .contains("Release-Photos.7z")
    );
    desk.send(PRESET, FormEvent::Closed);
    assert!(desk.written().presets().items().is_empty());
    assert!(desk.workspace.presets.items().is_empty());

    desk.press(SETTINGS, "Presets", "New…");
    desk.type_in("Name", "Release");
    desk.type_in("Name pattern", "Release-{name}");
    desk.send(PRESET, FormEvent::Finish);
    let initial = desk.written();
    let saved = initial.presets().named("Release").unwrap().clone();
    assert!(initial.default_preset(PresetKind::Create).is_none());
    for save in [false, true] {
        desk.press(SETTINGS, "Presets", "Edit…");
        let toggle = desk.row(PRESET, "Start new archives with this preset");
        desk.send(
            PRESET,
            FormEvent::Toggle {
                row: toggle.key,
                on: true,
            },
        );
        desk.choose("Destination", "Choose Folder…");
        desk.pick(Some(full("releases")));
        desk.type_in("Name", "Delivery");
        desk.type_in("Name pattern", "invalid");
        desk.type_in("Name", "");
        assert!(!desk.form(PRESET).editor.unwrap().can_save);
        desk.type_in("Name", "Delivery");
        assert!(!desk.form(PRESET).editor.unwrap().can_save);
        desk.send(PRESET, FormEvent::Finish);
        assert!(desk.workspace.form_window_open(PRESET));
        assert_eq!(desk.written().presets().get(&saved.id), Some(&saved));
        desk.type_in("Name pattern", "Delivery-{name}");
        assert_eq!(desk.written().presets().get(&saved.id), Some(&saved));
        desk.send(
            PRESET,
            if save {
                FormEvent::Finish
            } else {
                FormEvent::Closed
            },
        );
        assert!(!desk.workspace.form_window_open(PRESET));
        let on_disk = desk.written();
        assert!(on_disk.default_preset(PresetKind::Extract).is_none());
        if !save {
            assert_eq!(on_disk.presets().get(&saved.id), Some(&saved));
            assert!(on_disk.default_preset(PresetKind::Create).is_none());
        } else {
            let item = on_disk.default_preset(PresetKind::Create).unwrap();
            assert_eq!(item.name, "Delivery");
            let Preset::Create(options) = item.value.unwrap() else {
                unreachable!()
            };
            assert_eq!(
                options.destination,
                Some(DestinationPolicy::Folder(full("releases")))
            );
            assert_eq!(options.name_pattern.unwrap().as_str(), "Delivery-{name}");
        }
    }
}

#[cfg(target_os = "macos")]
fn imported_program_on_mac() -> Desk {
    let mut desk = Desk::new(FormHost::Modeless);
    let mut list = Settings::default().presets();
    let id = list
        .add(
            "Print handoff",
            Preset::Create(CreatePreset {
                after: Some(PostActionPlan {
                    programs: vec![ProgramAction::new(full("print"))],
                    notify: true,
                    ..Default::default()
                }),
                ..Default::default()
            }),
        )
        .unwrap();
    let file = desk.folder.path().join("Studio presets.json");
    fs::write(
        &file,
        PresetFile::export(&[list.get(&id).unwrap()]).unwrap(),
    )
    .unwrap();
    let import = desk.row(SETTINGS, "Presets from a file");
    desk.send(SETTINGS, FormEvent::Press { row: import.key });
    desk.pick(Some(file));
    desk.workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    desk.workspace
        .service_preset_import(&NoNativeParent, &desk.context);
    assert!(
        !desk
            .written()
            .preset_programs_approved(&desk.saved("Print handoff"))
    );
    desk
}

#[cfg(all(target_os = "macos", arcforge_variant = "app-store"))]
#[test]
fn mac_sandbox_removes_imported_programs_only_after_save() {
    let mut desk = imported_program_on_mac();
    for save in [false, true] {
        desk.press(SETTINGS, "Presets", "Edit…");
        assert!(
            desk.rows(PRESET)
                .iter()
                .all(|row| row.label != "Programs from another computer")
        );
        let row = desk.row(PRESET, "Programs to run").key;
        desk.send(PRESET, FormEvent::Press { row });
        assert_eq!(
            desk.preset("Print handoff").after().unwrap().programs.len(),
            1
        );
        desk.send(
            PRESET,
            if save {
                FormEvent::Finish
            } else {
                FormEvent::Closed
            },
        );
        let saved = desk.written().presets();
        let after = saved
            .named("Print handoff")
            .unwrap()
            .value
            .as_ref()
            .unwrap()
            .after()
            .unwrap();
        assert_eq!(after.programs.is_empty(), save);
        assert!(after.notify);
    }
}

#[cfg(all(target_os = "macos", not(arcforge_variant = "app-store")))]
#[test]
fn mac_program_arguments_follow_their_row_until_removed() {
    let mut desk = imported_program_on_mac();
    desk.press(SETTINGS, "Presets", "Edit…");
    let programs = desk.row(PRESET, "Programs to run").key;
    let select = |desk: &mut Desk, index| {
        desk.send(
            PRESET,
            FormEvent::Select {
                row: programs,
                item: Some(index),
            },
        );
    };
    select(&mut desk, 0);
    for (field, input) in [
        ("Name", "Print handoff"),
        ("Arguments", "--first \"two words"),
    ] {
        for end in 1..=input.len() {
            desk.type_in(field, &input[..end]);
            let Control::Text { value, .. } = desk.row(PRESET, field).control else {
                unreachable!()
            };
            assert_eq!(value, input[..end]);
        }
    }
    desk.press(PRESET, "Programs to run", "Add…");
    desk.pick(Some(full("other")));
    select(&mut desk, 1);
    let allow = desk.row(PRESET, "Programs from another computer");
    assert!(!allow.enabled);
    desk.send(PRESET, FormEvent::Press { row: allow.key });
    assert!(!desk.form(PRESET).editor.unwrap().can_save);
    select(&mut desk, 0);
    desk.press(PRESET, "Programs to run", "Move Down");
    let Control::Text { value, .. } = desk.row(PRESET, "Arguments").control else {
        unreachable!()
    };
    assert_eq!(value, "--first \"two words");
    desk.press(PRESET, "Programs to run", "Remove");
    assert!(desk.form(PRESET).editor.unwrap().can_save);
    assert!(desk.row(PRESET, "Programs from another computer").enabled);
    desk.type_in("Arguments", "\"");
    assert!(!desk.form(PRESET).editor.unwrap().can_save);
    desk.press(PRESET, "Programs to run", "Remove");
    assert!(desk.form(PRESET).editor.unwrap().can_save);
}

#[cfg(all(target_os = "macos", not(arcforge_variant = "app-store")))]
#[test]
fn mac_failed_preset_write_cannot_enable_an_imported_program_or_default() {
    let mut desk = imported_program_on_mac();
    let before = fs::read(desk.file()).unwrap();
    desk.press(SETTINGS, "Presets", "Edit…");
    let allow = desk.row(PRESET, "Programs from another computer");
    desk.send(PRESET, FormEvent::Press { row: allow.key });
    let toggle = desk.row(PRESET, "Start new archives with this preset");
    desk.send(
        PRESET,
        FormEvent::Toggle {
            row: toggle.key,
            on: true,
        },
    );
    // A regular file in place of a directory also fails for a privileged test process.
    desk.workspace.settings_path = Some(desk.file().join("unwritable"));
    desk.send(PRESET, FormEvent::Finish);
    desk.workspace.await_preset_write();
    assert!(
        desk.workspace.status.contains("could not be saved"),
        "{}",
        desk.workspace.status
    );
    assert!(
        !desk
            .workspace
            .stored
            .preset_programs_approved(&desk.saved("Print handoff"))
    );
    assert!(
        desk.workspace
            .stored
            .default_preset_id(PresetKind::Create)
            .is_none()
    );
    assert_eq!(fs::read(desk.file()).unwrap(), before);
}

#[cfg(all(target_os = "macos", not(arcforge_variant = "app-store")))]
#[test]
fn mac_allow_only_the_reviewed_program_and_revoke_after_an_edit() {
    let mut desk = imported_program_on_mac();
    for change in ["arguments", "time limit", "program"] {
        desk.press(SETTINGS, "Presets", "Edit…");
        let allow = desk.row(PRESET, "Programs from another computer");
        desk.send(PRESET, FormEvent::Press { row: allow.key });
        assert!(
            !desk
                .written()
                .preset_programs_approved(&desk.saved("Print handoff"))
        );
        desk.send(PRESET, FormEvent::Finish);
        assert!(
            desk.written()
                .preset_programs_approved(&desk.saved("Print handoff"))
        );
        desk.press(SETTINGS, "Presets", "Edit…");
        let programs = desk.row(PRESET, "Programs to run");
        desk.send(
            PRESET,
            FormEvent::Select {
                row: programs.key,
                item: Some(0),
            },
        );
        match change {
            "arguments" => desk.type_in("Arguments", "--review"),
            "time limit" => desk.choose("Time limit", "1 hour"),
            _ => {
                desk.press(PRESET, "Programs to run", "Add…");
                desk.pick(Some(full("show")));
            }
        }
        desk.send(PRESET, FormEvent::Finish);
        assert!(
            !desk
                .written()
                .preset_programs_approved(&desk.saved("Print handoff")),
            "{change}"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn mac_reviews_names_and_imports_the_confirmed_batch_or_nothing() {
    let mut existing = Settings::default();
    let mut list = existing.presets();
    let create = || Preset::Create(CreatePreset::default());
    let original = list.add("Weekly", create()).unwrap();
    existing.set_presets(&list);
    existing.set_default_preset(&original).unwrap();
    let mut desk = Desk::with(FormHost::Modeless, &existing);
    let transfer = desk.folder.path().join("Studio presets.json");
    let file = br#"{"version":1,"presets":[{"name":"Weekly","preset":{"version":1,"kind":"create","format":"zip"}},{"name":"Print handoff","preset":{"version":1,"kind":"extract"}}]}"#;
    let review = |desk: &mut Desk| {
        fs::write(&transfer, file).unwrap();
        let import = desk.row(SETTINGS, "Presets from a file");
        desk.send(SETTINGS, FormEvent::Press { row: import.key });
        desk.pick(Some(transfer.clone()));
        assert_eq!(desk.workspace.question_window(), Some(SETTINGS));
        assert_eq!(desk.workspace.presets.items().len(), 1);
        assert_eq!(desk.written().presets().items().len(), 1);
    };
    let answer = |desk: &mut Desk, response: NativeAlertAnswer| {
        desk.workspace.set_native_alerts(Box::new(move |alert, _| {
            assert!(alert.question.contains("Studio presets.json"));
            assert!(alert.detail.contains("“Weekly” → “Weekly 2”"));
            assert!(alert.detail.contains("Print handoff"));
            assert_eq!(alert.actions[0].label, "Import");
            Box::pin(std::future::ready(response.clone()))
        }));
        desk.workspace
            .service_native_picker(&NoNativeParent, &desk.context);
        assert_eq!(desk.workspace.question_window(), None);
    };
    review(&mut desk);
    answer(&mut desk, NativeAlertAnswer::Cancel);
    assert_eq!(desk.written().presets().items().len(), 1);
    review(&mut desk);
    // Another writer leaves space for only the first item after review.
    let mut changed = existing.clone();
    for index in 1..settings::saved::MAX_SAVED_ITEMS - 1 {
        list.add(&format!("Other {index}"), create()).unwrap();
    }
    changed.set_presets(&list);
    changed.save(&desk.file()).unwrap();
    use std::os::unix::fs::MetadataExt as _;
    let before = fs::metadata(desk.file()).unwrap().ino();
    answer(&mut desk, NativeAlertAnswer::Action(0));
    let after = desk.written();
    assert_eq!(fs::metadata(desk.file()).unwrap().ino(), before);
    assert_eq!(after.presets().items(), changed.presets().items());
    assert_eq!(
        after.default_preset_id(PresetKind::Create),
        Some(original.as_str())
    );
    assert!(
        desk.row(SETTINGS, "Presets")
            .detail
            .contains("Nothing was imported")
    );

    let mut desk = Desk::with(FormHost::Modeless, &existing);
    review(&mut desk);
    // Confirm only what was validated, even if the transfer file is replaced.
    fs::write(&transfer, b"changed").unwrap();
    answer(&mut desk, NativeAlertAnswer::Action(0));
    desk.workspace.poll_before_preset_refresh(&desk.context);
    let after = desk.written();
    assert_eq!(after.presets().items().len(), 3);
    assert_eq!(
        after.default_preset_id(PresetKind::Create),
        Some(original.as_str())
    );
    assert_eq!(
        after.presets().named("Weekly"),
        existing.presets().named("Weekly")
    );
    assert!(after.presets().named("Weekly 2").is_some());
    assert!(after.presets().named("Print handoff").is_some());
    let row = desk.row(SETTINGS, "Presets");
    assert_eq!(table(&row).selection().unwrap().cells[0], "Weekly 2");
}

#[cfg(target_os = "macos")]
#[test]
fn mac_import_waits_for_the_read_and_releases_the_picker_on_failure() {
    let mut desk = Desk::new(FormHost::Modeless);
    let import = desk.row(SETTINGS, "Presets from a file").key;
    desk.send(SETTINGS, FormEvent::Press { row: import });
    desk.workspace.native_picker_request.take().unwrap();
    desk.workspace.preset_path_picked(
        PresetPath::Import,
        "",
        desk.folder.path().join("Missing.json"),
        &desk.context,
    );
    assert!(!desk.row(SETTINGS, "Presets from a file").enabled);
    desk.send(SETTINGS, FormEvent::Press { row: import });
    assert!(desk.workspace.native_picker_request.is_none());
    desk.workspace.finish_preset_jobs(&desk.context);
    assert!(desk.row(SETTINGS, "Presets from a file").enabled);
    assert!(
        desk.row(SETTINGS, "Presets")
            .detail
            .contains("Missing.json")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn mac_import_numbers_collisions_even_when_the_suffix_needs_space() {
    let mut settings = Settings::default();
    for name in ["x".repeat(193), "é".repeat(100)] {
        let mut list = settings.presets();
        let id = list
            .add(&name, Preset::Create(CreatePreset::default()))
            .unwrap();
        settings.set_presets(&list);
        let file = PresetFile::export(&[list.get(&id).unwrap()]).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Transfer.json");
        PresetFile::write(&path, &file).unwrap();
        let file = PresetFile::read(&path).unwrap();
        for n in 2..=3 {
            let imported = settings.import_presets(&file, Default::default()).unwrap();
            assert!(imported[0].name.ends_with(&format!(" {n}")), "{imported:?}");
            assert!(imported[0].name.len() <= settings::saved::MAX_SAVED_NAME_BYTES);
        }
    }
}
