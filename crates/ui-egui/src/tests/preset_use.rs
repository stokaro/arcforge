//! Starting a new archive and an extraction with a saved preset (#48).

use std::collections::VecDeque;
use std::sync::Mutex;

use arcforge_core::activity::{ActivityKind, ActivityOutcome};
use arcforge_core::archive::credentials::{
    CredentialId, CredentialKey, MemoryStore, RememberedPasswords, StoreKind,
};
use arcforge_core::archive::post_action::{PostActionPlan, ProgramAction, SourceAction};
use arcforge_core::archive::preset::{
    CreatePreset, DestinationPolicy, ExtractPreset, PasswordPolicy, Preset, PresetFormat,
    PresetKind,
};
use arcforge_core::archive::rar::RarVersion;
use arcforge_core::archive::{ArchivePassword, FilterRules, PasswordStatus, Placement};
use arcforge_core::settings::Settings;
use zeroize::Zeroizing;

use super::*;
use crate::new_archive::{PanelFormat, platform_case};
use crate::{FormHost, FormWindow, PasswordAnswer, WorkspaceCommand as C};

struct Shown {
    question: String,
    detail: String,
    labels: Vec<String>,
}

/// A workspace with saved presets whose alerts the test answers by label.
struct Stage {
    workspace: ArchiveWorkspace,
    context: egui::Context,
    folder: tempfile::TempDir,
    desktop: Arc<super::post_actions::FakeDesktop>,
    shown: Arc<Mutex<Vec<Shown>>>,
    answers: Arc<Mutex<VecDeque<String>>>,
}

impl Stage {
    fn new(prepare: impl FnOnce(&mut Settings, &std::path::Path)) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("Field Notes");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("notes.txt"), b"Read me.\n").unwrap();
        fs::write(source.join("debug.log"), b"noise\n").unwrap();
        fs::create_dir(folder.path().join("Archives")).unwrap();
        let mut settings = Settings::default();
        prepare(&mut settings, folder.path());
        let file = folder.path().join("settings.json");
        settings.save(&file).unwrap();
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace {
            repaint: Some(context.clone()),
            ..Default::default()
        };
        workspace.set_form_host(FormHost::Modeless);
        let desktop = super::post_actions::desktop(&mut workspace, folder.path());
        workspace.load_settings(file, &context);
        let shown = Arc::new(Mutex::new(Vec::new()));
        let answers = Arc::new(Mutex::new(VecDeque::<String>::new()));
        workspace.set_native_alerts(Box::new({
            let (shown, answers) = (shown.clone(), answers.clone());
            move |alert, _| {
                let labels: Vec<String> = alert
                    .actions
                    .iter()
                    .map(|action| action.label.to_string())
                    .collect();
                shown.lock().unwrap().push(Shown {
                    question: alert.question.to_string(),
                    detail: alert.detail.to_string(),
                    labels: labels.clone(),
                });
                let answers = answers.clone();
                Box::pin(std::future::poll_fn(move |_| {
                    let Some(answer) = answers.lock().unwrap().pop_front() else {
                        return Poll::Pending;
                    };
                    if answer.is_empty() {
                        return Poll::Ready(NativeAlertAnswer::Cancel);
                    }
                    let index = labels.iter().position(|label| *label == answer);
                    Poll::Ready(NativeAlertAnswer::Action(
                        index.unwrap_or_else(|| panic!("no {answer:?} in {labels:?}")),
                    ))
                }))
            }
        }));
        Self {
            workspace,
            context,
            folder,
            desktop,
            shown,
            answers,
        }
    }

    fn source(&self) -> PathBuf {
        self.folder.path().join("Field Notes")
    }

    fn archives(&self) -> PathBuf {
        self.folder.path().join("Archives")
    }

    fn service(&mut self) {
        for _ in 0..4 {
            self.workspace
                .service_creation_alert(&NoNativeParent, &self.context);
            if self.workspace.current.is_some() || self.workspace.operations.busy() {
                finish_job(&mut self.workspace);
            }
        }
    }

    fn answer(&mut self, label: &str) {
        self.answers.lock().unwrap().push_back(platform_case(label));
        self.service();
        assert!(self.answers.lock().unwrap().is_empty(), "nothing asked");
    }

    /// Escape on the alert that is shown.
    fn dismiss(&mut self) {
        self.answers.lock().unwrap().push_back(String::new());
        self.service();
    }

    /// New Archive with the preset of `command`, up to its review.
    fn review(&mut self, command: C) {
        self.workspace.dispatch_command(command, &self.context);
        assert!(self.workspace.new_archive.is_some(), "nothing started");
        let source = self.source();
        self.workspace.creation_sources_picked(Some(vec![source]));
        self.service();
        self.answer("Review Contents…");
    }

    fn last(&self) -> std::sync::MutexGuard<'_, Vec<Shown>> {
        self.shown.lock().unwrap()
    }

    fn detail(&self) -> String {
        self.last().last().unwrap().detail.clone()
    }

    fn labels(&self) -> Vec<String> {
        self.last().last().unwrap().labels.clone()
    }

    fn extraction_error(&self) -> Option<ArchiveError> {
        match &self.workspace.extraction.state {
            ExtractionState::Finished(result) => result.as_ref().err().cloned(),
            _ => panic!("it did not finish: {}", self.workspace.status),
        }
    }

    fn written_names(&self) -> Vec<String> {
        let document = self.workspace.document.as_ref().expect("it opened");
        document
            .snapshot
            .entries
            .iter()
            .map(|entry| entry.name.display.clone())
            .collect()
    }
}

fn add(settings: &mut Settings, name: &str, preset: Preset) -> String {
    let mut presets = settings.presets();
    let id = presets.add(name, preset).unwrap();
    settings.set_presets(&presets);
    id
}

fn no_logs() -> FilterRules {
    FilterRules::from_json(
        br#"{ "version": 1, "include": "everything",
             "exclude": { "name": { "test": "ends_with", "value": ".log" } } }"#,
    )
    .unwrap()
}

/// A 7z archive of everything but logs, in Archives, and the sources go to
/// the Trash.
fn tidy(folder: &std::path::Path) -> Preset {
    Preset::Create(CreatePreset {
        format: Some(PresetFormat::SevenZip),
        destination: Some(DestinationPolicy::Folder(folder.join("Archives"))),
        filter: Some(no_logs()),
        after: Some(PostActionPlan {
            sources: SourceAction::Trash,
            ..PostActionPlan::default()
        }),
        ..CreatePreset::default()
    })
}

fn rar(password: PasswordPolicy) -> Preset {
    Preset::Create(CreatePreset {
        format: Some(PresetFormat::Rar(RarVersion::Rar5)),
        password: Some(password),
        encrypt_names: Some(true),
        ..CreatePreset::default()
    })
}

const LISTED: C = C::NewArchiveWith(PresetChoice::Listed(0));

#[test]
fn a_preset_writes_a_new_archive_where_and_how_it_says() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Tidy", tidy(folder));
    });
    stage.review(LISTED);
    let detail = stage.detail();
    for expected in [
        "Preset “Tidy”",
        "Filter: ",
        "Saved as “Field Notes.7z” in “",
        "Afterward: ",
    ] {
        assert!(detail.contains(expected), "no {expected:?} in {detail}");
    }
    assert_eq!(stage.labels()[0], platform_case("Create Archive"));
    stage.answer("Create Archive");
    assert!(
        stage.workspace.error.is_none(),
        "{:?}",
        stage.workspace.error
    );
    assert!(
        stage.workspace.native_picker_request.is_none(),
        "the preset says where"
    );
    let document = stage.workspace.document.as_ref().unwrap();
    assert_eq!(
        document.snapshot.path(),
        stage.archives().join("Field Notes.7z")
    );
    let names = stage.written_names();
    assert!(names.iter().any(|name| name.ends_with("notes.txt")));
    assert!(
        !names.iter().any(|name| name.ends_with(".log")),
        "{names:?}"
    );
    assert!(
        !stage.workspace.actions_ready.is_empty(),
        "the sources go to the Trash now"
    );
    assert!(stage.source().exists());
}

#[test]
fn the_actions_of_a_preset_run_once_the_archive_is_written() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Tidy", tidy(folder));
    });
    fs::remove_file(stage.source().join("debug.log")).unwrap();
    stage.review(LISTED);
    stage.answer("Create Archive");
    super::post_actions::finish(&mut stage.workspace, &stage.context);
    assert_eq!(stage.desktop.asked.lock().unwrap().trashed.len(), 1);
    assert!(!stage.source().exists());
    let document = stage.workspace.document.as_ref().unwrap();
    assert_eq!(
        document.snapshot.path(),
        stage.archives().join("Field Notes.7z")
    );
}

/// Each archive of a selection is compared through the file that opens it,
/// which is not the planned name for one in numbered files.
#[test]
fn the_actions_follow_archives_in_volumes() {
    use arcforge_core::archive::VolumeKind;
    use arcforge_core::archive::preset::CreateOutputs;
    for (outputs, kind) in [
        (CreateOutputs::Each, VolumeKind::Numbered),
        (CreateOutputs::Each, VolumeKind::Native),
        (CreateOutputs::One, VolumeKind::Numbered),
    ] {
        let mut stage = Stage::new(|settings, folder| {
            add(
                settings,
                "Volumes",
                Preset::Create(CreatePreset {
                    format: Some(PresetFormat::Zip),
                    volume_size: Some(64 * 1024),
                    volume_kind: Some(kind),
                    destination: Some(DestinationPolicy::Folder(folder.join("Archives"))),
                    outputs: Some(outputs),
                    after: Some(PostActionPlan {
                        sources: SourceAction::Trash,
                        reveal: true,
                        ..PostActionPlan::default()
                    }),
                    ..CreatePreset::default()
                }),
            );
        });
        let sources = vec![
            stage.source().join("notes.txt"),
            stage.source().join("debug.log"),
        ];
        stage.workspace.dispatch_command(LISTED, &stage.context);
        stage
            .workspace
            .creation_sources_picked(Some(sources.clone()));
        stage.service();
        stage.answer("Review Contents…");
        stage.answer(if outputs == CreateOutputs::Each {
            "Create Archives"
        } else {
            "Create Archive"
        });
        super::post_actions::finish(&mut stage.workspace, &stage.context);
        for source in sources {
            assert!(!source.exists(), "{outputs:?} {kind:?}: {source:?}");
        }
        let asked = stage.desktop.asked.lock().unwrap();
        assert!(!asked.revealed.is_empty());
        for path in &asked.revealed {
            assert!(path.is_file(), "{path:?}");
            let numbered = path.extension().is_some_and(|number| number == "001");
            assert_eq!(numbered, kind == VolumeKind::Numbered, "{path:?}");
        }
    }
}

/// The filter of the preset leaves the log out, and it is in no archive.
#[test]
fn a_file_the_filter_left_out_keeps_its_folder_out_of_the_trash() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Tidy", tidy(folder));
    });
    stage.review(LISTED);
    stage.answer("Create Archive");
    stage.answers.lock().unwrap().push_back(String::new());
    super::post_actions::finish(&mut stage.workspace, &stage.context);
    assert!(stage.desktop.asked.lock().unwrap().trashed.is_empty());
    assert!(stage.source().join("debug.log").exists());
    assert!(stage.source().join("notes.txt").exists());
    assert!(stage.workspace.document.is_some());
    assert!(stage.detail().contains("Field Notes"), "{}", stage.detail());
}

#[test]
fn what_follows_a_new_archive_can_be_skipped_and_its_folder_changed() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Tidy", tidy(folder));
    });
    stage.review(LISTED);
    option(&mut stage, "Skip Actions Afterward");
    assert!(stage.detail().contains("Nothing is done afterward."));
    option(&mut stage, "Choose Destination…");
    assert!(matches!(
        stage.workspace.native_picker_request,
        Some(NativePickerPurpose::CreateDestination { separate: false })
    ));
    let elsewhere = stage.folder.path().join("Elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let output = elsewhere.join("Field Notes.7z");
    stage
        .workspace
        .creation_destination_picked(Some(output.clone()), None, &stage.context);
    finish_job(&mut stage.workspace);
    assert!(output.exists());
    assert!(!stage.archives().join("Field Notes.7z").exists());
    assert!(stage.source().join("notes.txt").exists());
    assert!(stage.workspace.document.is_some());
    assert!(stage.workspace.actions_ready.is_empty());
}

#[test]
fn a_name_that_is_taken_in_the_folder_of_the_preset_is_asked_for() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Tidy", tidy(folder));
    });
    let taken = stage.archives().join("Field Notes.7z");
    fs::write(&taken, b"mine").unwrap();
    stage.review(LISTED);
    stage.answer("Create Archive");
    assert!(stage.workspace.document.is_none());
    assert!(
        stage.detail().contains("already exists"),
        "{}",
        stage.detail()
    );
    assert_eq!(stage.labels()[0], platform_case("Choose Destination…"));
    stage.answer("Choose Destination…");
    assert!(matches!(
        stage.workspace.native_picker_request,
        Some(NativePickerPurpose::CreateDestination { separate: false })
    ));
    let other = stage.archives().join("Field Notes 2.7z");
    stage
        .workspace
        .creation_destination_picked(Some(other.clone()), None, &stage.context);
    finish_job(&mut stage.workspace);
    assert!(other.exists());
    assert_eq!(fs::read(taken).unwrap(), b"mine");
    assert!(!stage.workspace.actions_ready.is_empty());
}

#[test]
fn the_default_preset_is_used_unless_the_menu_says_otherwise() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Plain", rar(PasswordPolicy::None));
        let id = add(settings, "Tidy", tidy(folder));
        settings.set_default_preset(&id).unwrap();
    });
    let menu = stage.workspace.preset_menu(PresetKind::Create);
    let default = if cfg!(windows) {
        "Tidy (default)"
    } else {
        "Tidy (Default)"
    };
    assert_eq!(menu.titles, ["Plain", default]);
    assert!(menu.has_default);
    assert_eq!(
        stage.workspace.preset_menu(PresetKind::Extract),
        PresetMenu::default()
    );

    stage.review(C::NewArchive);
    assert!(stage.detail().contains("Preset “Tidy”"));
    stage.workspace.cancel_new_archive();
    stage.review(C::NewArchiveWith(PresetChoice::Nothing));
    assert!(!stage.detail().contains("Preset"), "{}", stage.detail());
    assert_eq!(stage.labels()[0], platform_case("Choose Destination…"));
    assert_eq!(
        stage.last().last().unwrap().question,
        platform_case("Review New ZIP Archive")
    );
}

/// The free edition shares the settings file: its New Archive writes a ZIP,
/// and the presets of the full edition stay in the file as they are (#784).
#[test]
fn the_free_edition_leaves_the_default_preset_alone() {
    let mut stage = Stage::new(|settings, folder| {
        let mut filters = settings.saved::<FilterRules>();
        filters.add("Without logs", no_logs()).unwrap();
        settings.set_saved(&filters);
        let id = add(settings, "Tidy", tidy(folder));
        settings.set_default_preset(&id).unwrap();
    });
    stage.workspace.edition = arcforge_core::BuildVariant::Free;
    let file = stage.folder.path().join("settings.json");
    let before = fs::read(&file).unwrap();
    for kind in [PresetKind::Create, PresetKind::Extract] {
        assert_eq!(stage.workspace.preset_menu(kind), PresetMenu::default());
    }
    stage.review(C::NewArchive);
    assert!(!stage.detail().contains("Preset"), "{}", stage.detail());
    assert_eq!(
        stage.last().last().unwrap().question,
        platform_case("Review New ZIP Archive")
    );
    assert_eq!(fs::read(&file).unwrap(), before);
    stage.workspace.cancel_new_archive();
    stage.workspace.dispatch_command(LISTED, &stage.context);
    assert!(stage.workspace.new_archive.is_none(), "{LISTED:?}");

    // A real change must reach disk without rewriting any of the full
    // edition's presets, defaults, post actions, or saved filters.
    let original = Settings::load(&file).unwrap();
    let mut changed = original.clone();
    changed.set_show_hidden_files(true);
    assert_ne!(original, changed);
    stage.workspace.save_setting(
        crate::preferences::Change::ShowHiddenFiles(true),
        &stage.context,
    );
    // Dropping the saver waits for queued writes.
    stage.workspace.settings_saver = None;
    assert_eq!(Settings::load(&file).unwrap(), changed);

    // Reset Settings removes only the shared choice we changed.
    stage.workspace.save_setting(
        crate::preferences::Change::ResetOwned(stage.workspace.edition()),
        &stage.context,
    );
    stage.workspace.settings_saver = None;
    let kept = Settings::load(&file).unwrap();
    assert_eq!(kept, original);
    let default = kept.default_preset(PresetKind::Create).unwrap();
    assert_eq!(default.name, "Tidy");
}

#[cfg_attr(arcforge_variant = "app-store", ignore = "it runs no programs")]
#[test]
fn a_preset_with_programs_nobody_allowed_starts_nothing() {
    let untrusted = || {
        Preset::Create(CreatePreset {
            after: Some(PostActionPlan {
                programs: vec![ProgramAction {
                    program: std::env::temp_dir().join("upload"),
                    arguments: Vec::new(),
                    time_limit_seconds: 60,
                }],
                ..PostActionPlan::default()
            }),
            ..CreatePreset::default()
        })
    };
    let mut stage = Stage::new(|settings, _| {
        add(settings, "Upload", untrusted());
    });
    stage.workspace.dispatch_command(LISTED, &stage.context);
    assert!(stage.workspace.new_archive.is_none());
    assert!(stage.workspace.form_window_open(FormWindow::Preset));
    let error = stage.workspace.error.clone().unwrap();
    assert!(error.contains("“Upload”") && error.contains("Allow them"));
    let form = stage.workspace.form(FormWindow::Preset, &stage.context);
    let page = form.map(|form| form.pages[form.page].clone()).unwrap();
    assert_eq!(page.title, "Afterward", "the page that has the button");
    let mut rows = page.rows.iter();
    assert!(rows.any(|row| row.label == "Programs from another computer"));

    // As the default it is left out, and the first question says so.
    let mut stage = Stage::new(|settings, _| {
        let id = add(settings, "Upload", untrusted());
        settings.set_default_preset(&id).unwrap();
    });
    stage
        .workspace
        .dispatch_command(C::NewArchive, &stage.context);
    let source = stage.source();
    stage.workspace.creation_sources_picked(Some(vec![source]));
    stage.service();
    let detail = stage.detail();
    assert!(
        detail.contains("The preset “Upload” cannot be used."),
        "{detail}"
    );
    assert!(!stage.workspace.form_window_open(FormWindow::Preset));
}

#[test]
fn the_password_of_a_preset_comes_from_the_store_or_is_asked_for() {
    let id = CredentialId::new().unwrap();
    let store = RememberedPasswords::new(Arc::new(MemoryStore::new(StoreKind::Keychain)));
    let start = |id: &CredentialId| {
        let mut stage = Stage::new(|settings, _| {
            add(settings, "Secret", rar(PasswordPolicy::Stored(id.clone())));
        });
        stage.workspace.set_credential_store(store.clone());
        stage
    };
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let typed = |stage: &mut Stage, answers: Vec<Option<&'static str>>| {
        let mut answers = answers.into_iter();
        let log = asked.clone();
        stage
            .workspace
            .set_native_password_prompt(Box::new(move |request, _| {
                log.lock().unwrap().push(request.detail);
                let answer = match answers.next().expect("one prompt more than expected") {
                    Some(password) => PasswordAnswer::Typed {
                        password: Zeroizing::new(password.into()),
                        confirmation: Some(Zeroizing::new(password.into())),
                        remember: false,
                    },
                    None => PasswordAnswer::Cancel,
                };
                Box::pin(std::future::ready(answer))
            }));
    };

    // Nothing in the store: the prompt comes before the review and says so.
    // Without a password nothing is written, unless the user says No
    // Password, and Choose Destination… asks again.
    let mut stage = start(&id);
    typed(&mut stage, vec![None, Some("typed")]);
    stage.review(LISTED);
    let first = asked.lock().unwrap()[0].clone();
    assert!(
        first.starts_with("The password of the preset is not in ")
            && first.contains("files and their names"),
        "{first}"
    );
    assert_eq!(stage.labels()[0], platform_case("No Password"));
    stage.dismiss();
    assert!(
        stage.detail().contains("asks for a password"),
        "{}",
        stage.detail()
    );
    stage.answer("Choose Destination…");
    assert!(stage.workspace.native_picker_request.is_none());
    assert!(
        stage
            .detail()
            .contains("Password protected; file names are encrypted too."),
        "{}",
        stage.detail()
    );
    let target = stage.archives().join("typed.rar");
    stage.answer("Choose Destination…");
    stage
        .workspace
        .creation_destination_picked(Some(target), None, &stage.context);
    finish_job(&mut stage.workspace);
    let document = stage.workspace.document.as_ref().unwrap();
    assert_ne!(
        document.snapshot.password_status(),
        PasswordStatus::NotNeeded
    );

    // With the password in the store nothing is asked.
    store
        .remember(
            &CredentialKey::for_preset(&id),
            &ArchivePassword::new("sentinel".into()).unwrap(),
        )
        .unwrap();
    let mut stage = start(&id);
    typed(&mut stage, Vec::new());
    stage.review(LISTED);
    assert!(
        stage
            .detail()
            .contains("Password protected; file names are encrypted too."),
        "{}",
        stage.detail()
    );
    assert!(!format!("{:?}", stage.detail()).contains("sentinel"));
}

const NO_PASSWORDS: &str = "ArcForge writes a password in ZIP, RAR and 7z archives only.";
const NO_HIDDEN_NAMES: &str = "A ZIP archive cannot hide the names of its files.";

/// Answer the save panel with a name in Archives and a type of its list.
fn pick(stage: &mut Stage, name: &str, wanted: PanelFormat) {
    stage.workspace.native_picker_request = None;
    let path = stage.archives().join(name);
    let creation = stage.workspace.new_archive.as_ref().unwrap();
    let offered = creation.panel_formats();
    let index = offered.iter().position(|format| *format == wanted);
    assert!(index.is_some(), "{offered:?}");
    stage
        .workspace
        .creation_destination_picked(Some(path), index, &stage.context);
    stage.service();
}

/// Choose `label` behind the review's Options….
fn option(stage: &mut Stage, label: &str) {
    stage.answer("Options…");
    let first_page = stage.labels();
    while !stage.labels().contains(&platform_case(label)) {
        stage.answer("More Options…");
        assert_ne!(stage.labels(), first_page, "no {label:?} on any page");
    }
    stage.answer(label);
}

/// The same for a password the user typed: TAR and single-file formats do not
/// take it, and nothing is written before the user says No Password. ZIP
/// takes it, also one ZIP per item.
#[test]
fn a_type_without_passwords_never_drops_a_typed_password() {
    let mut stage = Stage::new(|_, _| {});
    stage.workspace.set_native_password_prompt(Box::new(|_, _| {
        Box::pin(std::future::ready(PasswordAnswer::Typed {
            password: Zeroizing::new("sentinel".into()),
            confirmation: Some(Zeroizing::new("sentinel".into())),
            remember: false,
        }))
    }));
    stage.review(C::NewArchive);
    stage.answer("Choose Destination…");
    pick(&mut stage, "Notes.rar", PanelFormat::Rar);
    for answer in ["RAR 5…", "Normal", "Not Solid"] {
        stage.answer(answer);
    }
    option(&mut stage, "Password…");
    stage.answer("Encrypt Files…");
    assert!(stage.detail().contains("Password protected;"));
    stage.answer("Choose Destination…");
    pick(&mut stage, "Notes.tar", PanelFormat::Tar(None));
    stage.answer("PAX");
    assert!(stage.detail().contains(NO_PASSWORDS), "{}", stage.detail());
    stage.answer("Choose Destination…");
    pick(&mut stage, "Notes.zip", PanelFormat::Zip);
    stage.answer("Store");
    stage.answer("Classic ZIP");
    option(&mut stage, "One ZIP per Input…");
    let detail = stage.detail();
    assert!(
        detail.contains("Password protected; file names stay visible.")
            && !detail.contains(NO_PASSWORDS),
        "{detail}"
    );
    stage.answer("Add More Inputs…");
    let file = stage.source().join("notes.txt");
    stage.workspace.creation_sources_picked(Some(vec![file]));
    stage.service();
    stage.answer("Review Contents…");
    option(&mut stage, "Format…");
    stage.answer("gzip Files");
    stage.answer("Level 6");
    let detail = stage.detail();
    assert!(
        detail.contains(NO_PASSWORDS) && detail.contains(&platform_case("ZIP Archives")),
        "{detail}"
    );
    stage.workspace.native_picker_request = None;
    stage.answer("Use Eligible Items…");
    assert!(
        stage.workspace.native_picker_request.is_none(),
        "there is nothing to choose a folder for"
    );
    assert!(
        stage
            .workspace
            .error
            .as_ref()
            .unwrap()
            .contains(NO_PASSWORDS)
    );
    option(&mut stage, "No Password");
    stage.answer("Use Eligible Items…");
    assert!(stage.workspace.native_picker_request.is_some());
}

/// The preset is for a RAR archive with a password, and the user chooses
/// a type without passwords: the archive is not written without the
/// password until No Password is chosen, and RAR brings the password back.
#[test]
fn a_type_without_passwords_never_drops_the_password_of_a_preset() {
    let id = CredentialId::new().unwrap();
    let store = RememberedPasswords::new(Arc::new(MemoryStore::new(StoreKind::Keychain)));
    store
        .remember(
            &CredentialKey::for_preset(&id),
            &ArchivePassword::new("sentinel".into()).unwrap(),
        )
        .unwrap();
    let start = |folder: bool| {
        let mut stage = Stage::new(|settings, root| {
            let Preset::Create(mut preset) = rar(PasswordPolicy::Stored(id.clone())) else {
                unreachable!();
            };
            preset.destination = folder.then(|| DestinationPolicy::Folder(root.join("Archives")));
            add(settings, "Secret", Preset::Create(preset));
        });
        stage.workspace.set_credential_store(store.clone());
        stage.review(LISTED);
        stage
    };
    let written = |stage: &Stage| fs::read_dir(stage.archives()).unwrap().count();

    // A type chosen in the save panel, with the panel as the only way to
    // write: the panel may choose RAR again, and nothing else is written.
    let mut stage = start(false);
    assert!(!stage.detail().contains(NO_PASSWORDS));
    stage.answer("Choose Destination…");
    pick(&mut stage, "Notes.tar", PanelFormat::Tar(None));
    stage.answer("PAX");
    let detail = stage.detail();
    assert!(
        detail.contains(NO_PASSWORDS)
            && detail.contains(&platform_case("Choose Destination…"))
            && detail.contains(&platform_case("No Password")),
        "{detail}"
    );
    stage.answer("Choose Destination…");
    assert!(stage.workspace.native_picker_request.is_some());
    pick(&mut stage, "Notes.tar", PanelFormat::Tar(None));
    assert!(stage.workspace.document.is_none());
    assert_eq!(written(&stage), 0);
    assert!(
        stage
            .workspace
            .error
            .as_ref()
            .unwrap()
            .contains(NO_PASSWORDS)
    );
    // Back to RAR: the password is still there.
    stage.answer("Choose Destination…");
    pick(&mut stage, "Notes.rar", PanelFormat::Rar);
    for answer in ["RAR 5…", "Normal", "Not Solid"] {
        stage.answer(answer);
    }
    let detail = stage.detail();
    assert!(
        detail.contains("Password protected; file names are encrypted too.")
            && !detail.contains(NO_PASSWORDS),
        "{detail}"
    );
    stage.answer("Choose Destination…");
    pick(&mut stage, "Notes.rar", PanelFormat::Rar);
    let document = stage.workspace.document.as_ref().unwrap();
    assert_ne!(
        document.snapshot.password_status(),
        PasswordStatus::NotNeeded
    );

    // With the folder of the preset, Create Archive asks for no place, so
    // it is refused itself.
    let mut stage = start(true);
    option(&mut stage, "Choose Destination…");
    pick(&mut stage, "Notes.tar", PanelFormat::Tar(None));
    stage.answer("PAX");
    stage.answer("Create Archive");
    assert!(stage.workspace.document.is_none());
    assert_eq!(written(&stage), 0);
    assert!(
        stage
            .workspace
            .error
            .as_ref()
            .unwrap()
            .contains(NO_PASSWORDS)
    );
    option(&mut stage, "No Password");
    assert!(!stage.detail().contains(NO_PASSWORDS), "{}", stage.detail());
    stage.answer("Create Archive");
    assert!(stage.workspace.document.is_some());
    assert_eq!(written(&stage), 1);
}

/// The preset hides the names of the files too, which a ZIP cannot: nothing
/// is written before the user chooses to leave them readable (#77).
#[test]
fn a_zip_never_shows_names_a_preset_hides_without_asking() {
    let mut stage = Stage::new(|settings, root| {
        let Preset::Create(mut preset) = rar(PasswordPolicy::Ask) else {
            unreachable!();
        };
        preset.destination = Some(DestinationPolicy::Folder(root.join("Archives")));
        add(settings, "Hidden", Preset::Create(preset));
    });
    stage.workspace.set_native_password_prompt(Box::new(|_, _| {
        Box::pin(std::future::ready(PasswordAnswer::Typed {
            password: Zeroizing::new("sentinel".into()),
            confirmation: Some(Zeroizing::new("sentinel".into())),
            remember: false,
        }))
    }));
    stage.review(LISTED);
    assert!(stage.detail().contains("file names are encrypted too."));
    option(&mut stage, "Choose Destination…");
    pick(&mut stage, "Notes.zip", PanelFormat::Zip);
    stage.answer("Store");
    stage.answer("Classic ZIP");
    let detail = stage.detail();
    assert!(
        detail.contains(NO_HIDDEN_NAMES) && detail.contains(&platform_case("Encrypt Files…")),
        "{detail}"
    );
    stage.answer("Create Archive");
    assert!(stage.workspace.document.is_none());
    assert_eq!(fs::read_dir(stage.archives()).unwrap().count(), 0);
    assert!(
        stage
            .workspace
            .error
            .as_ref()
            .unwrap()
            .contains(NO_HIDDEN_NAMES)
    );
    option(&mut stage, "Password…");
    stage.answer("Encrypt Files…");
    let detail = stage.detail();
    assert!(
        detail.contains("Password protected; file names stay visible.")
            && !detail.contains(NO_HIDDEN_NAMES),
        "{detail}"
    );
    stage.answer("Create Archive");
    let document = stage.workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
}

/// Into its new folder in Archives, without logs, and the archive goes to
/// the Trash.
fn unpack(folder: &std::path::Path) -> ExtractPreset {
    ExtractPreset {
        destination: Some(DestinationPolicy::Folder(folder.join("Archives"))),
        placement: Some(Placement::NewDirectory),
        skip_empty_folders: Some(true),
        preserve_metadata: Some(false),
        filter: Some(no_logs()),
        after: Some(PostActionPlan {
            sources: SourceAction::Trash,
            ..PostActionPlan::default()
        }),
        ..ExtractPreset::default()
    }
}

#[test]
fn a_preset_fills_in_the_extraction_form_and_narrows_what_is_extracted() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Unpack", Preset::Extract(unpack(folder)));
    });
    let archive = stage.folder.path().join("field.zip");
    fs::write(
        &archive,
        stored_zip_records(
            &[
                (b"notes.txt", b"Read me.\n", 0),
                (b"debug.log", b"noise", 0),
            ],
            None,
        ),
    )
    .unwrap();
    stage.workspace.open(archive.clone(), &stage.context);
    finish_job(&mut stage.workspace);
    let before = stage.workspace.extraction_defaults.clone();
    assert!(!before.skip_empty_folders);

    stage
        .workspace
        .dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
    if stage.workspace.current.is_some() {
        finish_job(&mut stage.workspace);
    }
    assert!(stage.workspace.native_picker_request.is_none());
    assert!(stage.workspace.extraction.open, "its form is shown");
    assert_eq!(
        stage.workspace.extraction.placement,
        Placement::NewDirectory
    );
    assert!(stage.workspace.extraction_defaults.skip_empty_folders);
    assert_eq!(
        stage.workspace.extraction.destination.parent(),
        Some(stage.archives().as_path())
    );
    let note = stage.workspace.extraction_preset_note().unwrap();
    assert!(
        note.starts_with("Preset “Unpack”. Filter: ") && note.contains("Afterward: "),
        "{note}"
    );

    stage.workspace.start_extraction(&stage.context);
    finish_job(&mut stage.workspace);
    assert_eq!(stage.extraction_error(), None);
    let written = stage.archives().join("field-extracted");
    assert_eq!(fs::read(written.join("notes.txt")).unwrap(), b"Read me.\n");
    assert!(!written.join("debug.log").exists());
    assert!(!std::mem::take(&mut stage.workspace.actions_ready).is_empty());

    // The next extraction has the choices of before, also in another
    // archive.
    stage.workspace.close_extraction_sheet();
    stage
        .workspace
        .dispatch_command(C::ExtractWith(PresetChoice::Nothing), &stage.context);
    assert!(matches!(
        stage.workspace.native_picker_request.take(),
        Some(NativePickerPurpose::ExtractionParent {
            keep_name: false,
            ..
        })
    ));
    let archives = stage.archives();
    stage
        .workspace
        .review_extraction_parent(ExtractionScope::All, archives, false);
    assert!(!stage.workspace.extraction_defaults.skip_empty_folders);
    assert_eq!(stage.workspace.extraction_preset_note(), None);
    stage.workspace.close_extraction_sheet();
    stage
        .workspace
        .dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
    assert!(stage.workspace.extraction_defaults.skip_empty_folders);
    stage.workspace.close_extraction_sheet();
    stage.workspace.close(&stage.context);
    if stage.workspace.current.is_some() {
        finish_job(&mut stage.workspace);
    }
    assert!(stage.workspace.document.is_none());
    assert!(!stage.workspace.extraction_defaults.skip_empty_folders);
}

#[test]
fn a_filter_that_takes_nothing_extracts_nothing() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Unpack", Preset::Extract(unpack(folder)));
    });
    let archive = stage.folder.path().join("logs.zip");
    fs::write(&archive, stored_zip(b"debug.log", b"noise")).unwrap();
    stage.workspace.open(archive, &stage.context);
    finish_job(&mut stage.workspace);
    stage
        .workspace
        .dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
    stage.workspace.start_extraction(&stage.context);
    finish_job(&mut stage.workspace);
    assert_eq!(
        stage.extraction_error(),
        Some(ArchiveError::FilterTakesNothing)
    );
    assert_eq!(fs::read_dir(stage.archives()).unwrap().count(), 0);
    assert!(stage.workspace.actions_ready.is_empty());
}

#[test]
fn a_filter_that_takes_no_file_says_so_in_the_review() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Tidy", tidy(folder));
    });
    stage.workspace.dispatch_command(LISTED, &stage.context);
    let log = stage.source().join("debug.log");
    stage.workspace.creation_sources_picked(Some(vec![log]));
    stage.service();
    stage.answer("Review Contents…");
    assert!(
        stage.detail().contains("takes none of these files"),
        "{}",
        stage.detail()
    );
    assert!(!stage.labels().contains(&platform_case("Create Archive")));
}

/// The user cancels when the result is complete and only waits for the
/// window. What a preset does afterward does not happen then.
fn cancel_once(stage: &mut Stage, complete: impl Fn(&ArchiveWorkspace) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !complete(&stage.workspace) {
        assert!(std::time::Instant::now() < deadline, "nothing was written");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    stage
        .workspace
        .dispatch_command(C::CancelOperation, &stage.context);
    assert!(stage.workspace.status.starts_with("Cancellation requested"));
    finish_job(&mut stage.workspace);
    super::post_actions::finish(&mut stage.workspace, &stage.context);
    assert!(stage.desktop.asked.lock().unwrap().trashed.is_empty());
}

#[track_caller]
fn assert_nothing_moved(stage: &Stage, expected: &str) {
    assert_eq!(stage.workspace.status, expected);
    let entries: Vec<_> = stage.workspace.activity.entries().iter().collect();
    let (_, last) = entries
        .iter()
        .find(|(_, entry)| entry.kind == ActivityKind::PostActions)
        .expect("it is in Activity");
    assert_eq!(last.outcome, ActivityOutcome::Canceled);
    assert_eq!(last.summary, expected);
    assert!(
        last.report.contains("Not started: Move the sources to"),
        "{}",
        last.report
    );
}

#[test]
fn a_new_archive_the_user_canceled_too_late_moves_no_source() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Tidy", tidy(folder));
    });
    fs::remove_file(stage.source().join("debug.log")).unwrap();
    stage.review(LISTED);
    stage
        .answers
        .lock()
        .unwrap()
        .push_back(platform_case("Create Archive"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !stage
        .workspace
        .new_archive
        .as_ref()
        .is_some_and(crate::new_archive::NewArchive::writing)
    {
        stage.workspace.poll();
        stage
            .workspace
            .service_creation_alert(&NoNativeParent, &stage.context);
        assert!(std::time::Instant::now() < deadline, "it did not start");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let archive = stage.archives().join("Field Notes.7z");
    cancel_once(&mut stage, |_| archive.exists());
    assert!(stage.source().join("notes.txt").exists());
    assert_nothing_moved(
        &stage,
        "Created “Field Notes.7z” before you stopped it. No action after it ran, and nothing was moved.",
    );
}

#[test]
fn an_extraction_the_user_canceled_too_late_moves_no_archive() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Unpack", Preset::Extract(unpack(folder)));
    });
    let archive = stage.folder.path().join("field.zip");
    fs::write(&archive, stored_zip(b"notes.txt", b"Read me.\n")).unwrap();
    stage.workspace.open(archive.clone(), &stage.context);
    finish_job(&mut stage.workspace);
    stage
        .workspace
        .dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
    if stage.workspace.current.is_some() {
        finish_job(&mut stage.workspace);
    }
    stage.workspace.start_extraction(&stage.context);
    cancel_once(&mut stage, |workspace| {
        let request = workspace.extraction.request.as_ref().unwrap();
        let after = request.after.as_ref().unwrap();
        let actions = after.take();
        let complete = actions.is_some();
        actions.into_iter().for_each(|actions| after.leave(actions));
        complete
    });
    assert_eq!(stage.extraction_error(), None);
    assert!(stage.archives().join("field-extracted/notes.txt").exists());
    assert!(archive.exists());
    assert_nothing_moved(
        &stage,
        "Extracted “field.zip” before you stopped it. No action after it ran, and nothing was moved.",
    );
}

/// A rule about the date and an archive without dates: what stays out for
/// that reason alone is counted, and what the filter does not want is not.
#[test]
fn an_entry_left_out_for_a_value_it_does_not_have_is_counted_in_the_result() {
    let rules = r#"{ "version": 1, "include": { "any": [
        { "name": { "test": "ends_with", "value": ".txt" } },
        { "all": [
            { "name": { "test": "ends_with", "value": ".log" } },
            { "modified": { "test": "since", "value": "2020-01-01" } }
        ] } ] } }"#;
    let extract = |names: &[&[u8]], selected: &[EntryId]| {
        let mut stage = Stage::new(|settings, folder| {
            let mut preset = unpack(folder);
            preset.filter = Some(FilterRules::from_json(rules.as_bytes()).unwrap());
            preset.after = None;
            add(settings, "Unpack", Preset::Extract(preset));
        });
        let archive = stage.folder.path().join("field.zip");
        let entries: Vec<(&[u8], &[u8], u16)> =
            names.iter().map(|name| (*name, &b"data"[..], 0)).collect();
        fs::write(&archive, stored_zip_records(&entries, None)).unwrap();
        stage.workspace.open(archive, &stage.context);
        finish_job(&mut stage.workspace);
        stage
            .workspace
            .dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
        if !selected.is_empty() {
            stage.workspace.selected_entries = selected.iter().copied().collect();
            stage.workspace.extraction.scope = ExtractionScope::Selected;
        }
        stage.workspace.start_extraction(&stage.context);
        finish_job(&mut stage.workspace);
        assert_eq!(stage.extraction_error(), None);
        stage
    };
    let names: [&[u8]; 4] = [b"notes.txt", b"one.log", b"two.log", b"picture.png"];
    let stage = extract(&names, &[]);
    assert_eq!(
        stage.workspace.error.as_deref(),
        Some("2 entries were left out: the filter needs a value the archive does not have.")
    );
    assert!(
        stage.workspace.status.starts_with("Extracted 1 file"),
        "{}",
        stage.workspace.status
    );
    // Of a selection only what is in it counts.
    let stage = extract(&names, &[0, 1]);
    assert_eq!(
        stage.workspace.error.as_deref(),
        Some("1 entry was left out: the filter needs a value the archive does not have.")
    );
    // What the rules do not want is no problem.
    let stage = extract(&[b"notes.txt", b"picture.png"], &[]);
    assert_eq!(stage.workspace.error, None);
}

/// A store with a password for the archive itself and one for the preset,
/// and what is typed after both.
#[test]
fn the_password_of_a_preset_comes_after_the_one_of_the_archive_and_before_the_prompt() {
    let rars = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/rars");
    let id = CredentialId::new().unwrap();
    let kind = StoreKind::Keychain;
    let secret = |text: &str| ArchivePassword::new(text.into()).unwrap();
    let start = |fixture: &str, own: Option<&str>, preset: &str| {
        let mut stage = Stage::new(|settings, folder| {
            let values = ExtractPreset {
                password: Some(PasswordPolicy::Stored(id.clone())),
                filter: None,
                after: None,
                ..unpack(folder)
            };
            add(settings, "Unpack", Preset::Extract(values));
        });
        let archive = stage.folder.path().join("locked.rar");
        fs::copy(rars.join(fixture), &archive).unwrap();
        let memory = Arc::new(MemoryStore::new(kind));
        let store = RememberedPasswords::new(memory.clone());
        if let Some(own) = own {
            store
                .remember(&CredentialKey::for_archive(&archive).unwrap(), &secret(own))
                .unwrap();
        }
        store
            .remember(&CredentialKey::for_preset(&id), &secret(preset))
            .unwrap();
        stage.workspace.set_credential_store(store);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        stage
            .workspace
            .set_native_password_prompt(Box::new(move |request, _| {
                log.lock().unwrap().push(request.detail);
                Box::pin(std::future::ready(PasswordAnswer::Typed {
                    password: Zeroizing::new("password".into()),
                    confirmation: None,
                    remember: false,
                }))
            }));
        stage.workspace.open(archive, &stage.context);
        finish_job(&mut stage.workspace);
        stage
            .workspace
            .dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
        (stage, asked, memory)
    };
    let extract = |stage: &mut Stage| {
        stage.workspace.start_extraction(&stage.context);
        for _ in 0..32 {
            stage.workspace.wait_for_store();
            finish_job(&mut stage.workspace);
            stage
                .workspace
                .service_native_picker(&NoNativeParent, &stage.context);
            if stage.workspace.current.is_none()
                && !stage.workspace.operations.busy()
                && stage.workspace.password_prompt.is_none()
                && stage.workspace.resume_after_unlock.is_none()
            {
                break;
            }
        }
        let ExtractionState::Finished(Ok(report)) = &stage.workspace.extraction.state else {
            panic!("it did not finish: {}", stage.workspace.status);
        };
        report.error.clone()
    };
    let preset_reads = |store: &MemoryStore| {
        let account = CredentialKey::for_preset(&id).account().to_owned();
        let read = format!("read {account}");
        store.calls().iter().filter(|call| **call == read).count()
    };

    // The archive's own password opens it, and the preset's is left alone.
    let (mut stage, asked, store) = start("rar50/password_aes.rar", Some("password"), "other");
    assert_eq!(extract(&mut stage), None);
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(preset_reads(&store), 0);

    // The archive has another password now, which the preset knows.
    let (mut stage, asked, store) = start("rar50/password_aes.rar", Some("former"), "password");
    assert_eq!(extract(&mut stage), None);
    assert!(asked.lock().unwrap().is_empty(), "{:?}", asked.lock());
    assert_eq!(preset_reads(&store), 1);

    // Neither opens it: one question, which says why.
    let (mut stage, asked, store) = start("rar50/password_aes.rar", Some("former"), "other");
    assert_eq!(extract(&mut stage), None);
    assert_eq!(
        *asked.lock().unwrap(),
        [crate::password_prompt::Retry::Remembered(
            kind,
            arcforge_core::archive::PasswordEvidence::CheckValue
        )
        .text()]
    );
    assert_eq!(preset_reads(&store), 1);

    // RAR 4 shows a wrong password only when a file does not decrypt. The
    // next try asks, and the preset keeps its password for other archives.
    let (mut stage, asked, store) = start("rar15_40/encrypted/rar4_password.rar", None, "other");
    assert!(matches!(
        extract(&mut stage),
        Some(ArchiveError::WrongPassword { .. })
    ));
    assert!(asked.lock().unwrap().is_empty());
    stage.workspace.extraction.state = ExtractionState::Editing;
    stage
        .workspace
        .extraction
        .destination
        .set_file_name("again");
    assert_eq!(extract(&mut stage), None);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(preset_reads(&store), 1);
    assert!(store.holds(b"other"));
}

#[test]
fn compression_controls_in_the_7z_review_use_the_writer_estimate() {
    let mut stage = Stage::new(|settings, _| {
        add(
            settings,
            "Group",
            Preset::Create(CreatePreset {
                format: Some(PresetFormat::SevenZip),
                dictionary_size: Some(65536),
                threads: Some(2),
                solid: Some(true),
                solid_block_size: Some(1234567),
                ..Default::default()
            }),
        );
    });
    stage.review(LISTED);
    let detail = stage.detail();
    for phrase in [
        "64 KiB",
        "up to 2 threads",
        "1234567 bytes",
        "encoder workspaces",
    ] {
        assert!(detail.contains(phrase), "missing {phrase} in {detail}");
    }
}

#[test]
fn name_pattern_in_the_review_and_save_panel_matches_the_cli() {
    let mut stage = Stage::new(|settings, _| {
        add(
            settings,
            "Team",
            Preset::Create(CreatePreset {
                format: Some(PresetFormat::SevenZip),
                name_pattern: Some(
                    arcforge_core::archive::preset::NamePattern::parse("Weekly-{name}-final")
                        .unwrap(),
                ),
                destination: Some(DestinationPolicy::Ask),
                ..Default::default()
            }),
        );
    });
    stage.review(LISTED);
    let suggested = "Weekly-Field Notes-final.7z";
    assert_eq!(
        stage
            .workspace
            .new_archive
            .as_ref()
            .unwrap()
            .destination_request()
            .1,
        suggested
    );
    assert!(stage.detail().contains(suggested), "{}", stage.detail());
}

#[test]
fn a_transferred_7z_preset_keeps_its_rule_and_looks_up_only_a_local_reference() {
    use arcforge_core::archive::preset::{NamePattern, PresetFile};
    use arcforge_core::settings::NameInUse;

    let id = CredentialId::new().unwrap();
    let mut origin = Settings::default();
    add(
        &mut origin,
        "Send",
        Preset::Create(CreatePreset {
            format: Some(PresetFormat::SevenZip),
            name_pattern: Some(NamePattern::parse("Send-{name}").unwrap()),
            password: Some(PasswordPolicy::Stored(id.clone())),
            encrypt_names: Some(true),
            ..Default::default()
        }),
    );
    let store = RememberedPasswords::new(Arc::new(MemoryStore::new(StoreKind::Keychain)));
    store
        .remember(
            &CredentialKey::for_preset(&id),
            &ArchivePassword::new("local-sentinel".into()).unwrap(),
        )
        .unwrap();
    let text = PresetFile::export(&[origin.presets().named("Send").unwrap()]).unwrap();
    assert!(text.contains(id.as_str()));
    assert!(!text.contains("local-sentinel"));
    let file = PresetFile::from_json(text.as_bytes()).unwrap();
    let imported = |local| {
        let mut stage = Stage::new(|settings, _| {
            settings.import_presets(&file, NameInUse::Refuse).unwrap();
        });
        stage.workspace.set_credential_store(local);
        stage
    };

    let mut here = imported(store);
    here.workspace
        .set_native_password_prompt(Box::new(|_, _| panic!("the local store has it")));
    here.review(LISTED);
    assert!(
        here.detail().contains("file names are encrypted too"),
        "{}",
        here.detail()
    );
    assert!(!here.detail().contains("local-sentinel"));
    here.answer("Choose Destination…");
    let archive = here.archives().join("Send-Field Notes.7z");
    here.workspace
        .creation_destination_picked(Some(archive.clone()), None, &here.context);
    finish_job(&mut here.workspace);
    let doc = here.workspace.document.as_ref().unwrap();
    assert_eq!(doc.snapshot.path(), archive);
    assert_ne!(doc.snapshot.password_status(), PasswordStatus::NotNeeded);

    let mut away = imported(RememberedPasswords::new(Arc::new(MemoryStore::new(
        StoreKind::Keychain,
    ))));
    away.workspace
        .set_native_password_prompt(Box::new(|request, _| {
            assert!(
                request
                    .detail
                    .starts_with("The password of the preset is not in "),
                "{}",
                request.detail
            );
            Box::pin(std::future::ready(PasswordAnswer::Cancel))
        }));
    away.review(LISTED);
    assert_eq!(away.labels()[0], platform_case("No Password"));
    away.dismiss();
    assert!(
        away.detail().contains("asks for a password"),
        "{}",
        away.detail()
    );
    assert!(away.workspace.document.is_none());
    assert!(!away.archives().join("Send-Field Notes.7z").exists());
}

#[test]
fn a_name_pattern_covers_a_selection_and_each_output_without_replacing_files() {
    use arcforge_core::archive::preset::{CreateOutputs, NamePattern};
    let review = |outputs, taken| {
        let mut stage = Stage::new(|settings, folder| {
            add(
                settings,
                "Team",
                Preset::Create(CreatePreset {
                    format: Some(PresetFormat::Zip),
                    name_pattern: Some(NamePattern::parse("Send-{name}-v1").unwrap()),
                    destination: Some(DestinationPolicy::Folder(folder.join("Archives"))),
                    outputs: Some(outputs),
                    ..Default::default()
                }),
            );
        });
        if taken {
            fs::write(stage.archives().join("Send-notes.txt-v1.zip"), b"keep").unwrap();
        }
        let sources = vec![
            stage.source().join("notes.txt"),
            stage.source().join("debug.log"),
        ];
        stage.workspace.dispatch_command(LISTED, &stage.context);
        stage.workspace.creation_sources_picked(Some(sources));
        stage.service();
        stage.answer("Review Contents…");
        stage
    };

    let mut group = review(CreateOutputs::One, false);
    assert!(
        group.detail().contains("Send-Field Notes-v1.zip"),
        "{}",
        group.detail()
    );
    group.answer("Create Archive");
    assert!(group.archives().join("Send-Field Notes-v1.zip").is_file());

    let mut separate = review(CreateOutputs::Each, false);
    assert!(
        separate.detail().contains("Send-{name}-v1"),
        "{}",
        separate.detail()
    );
    separate.answer("Create Archives");
    for name in ["Send-notes.txt-v1.zip", "Send-debug.log-v1.zip"] {
        assert!(
            separate.archives().join(name).is_file(),
            "{:?}",
            separate.workspace.error
        );
    }

    let mut conflict = review(CreateOutputs::Each, true);
    conflict.answer("Create Archives");
    assert_eq!(
        fs::read(conflict.archives().join("Send-notes.txt-v1.zip")).unwrap(),
        b"keep"
    );
    assert!(!conflict.archives().join("Send-debug.log-v1.zip").exists());
}

fn review_pattern(format: PresetFormat, pattern: String, leaf: &str, ask: bool) -> Stage {
    use arcforge_core::archive::preset::NamePattern;

    let mut stage = Stage::new(|settings, folder| {
        add(
            settings,
            "Team",
            Preset::Create(CreatePreset {
                format: Some(format),
                name_pattern: Some(NamePattern::parse(&pattern).unwrap()),
                destination: Some(if ask {
                    DestinationPolicy::Ask
                } else {
                    DestinationPolicy::Folder(folder.join("Archives"))
                }),
                ..Default::default()
            }),
        );
    });
    let source = stage.source().join(leaf);
    fs::write(&source, b"A short report").unwrap();
    stage.workspace.dispatch_command(LISTED, &stage.context);
    assert!(
        stage.workspace.new_archive.is_some(),
        "preflight: {:?}",
        stage.workspace.error
    );
    stage.workspace.creation_sources_picked(Some(vec![source]));
    stage.service();
    stage.answer("Review Contents…");
    stage
}

#[test]
fn name_pattern_preserves_a_decorated_tar_input_in_a_stream_panel() {
    use arcforge_core::archive::stream::StreamFormat;
    let stage = review_pattern(
        PresetFormat::Stream(StreamFormat::Gzip),
        "Weekly-{name}".into(),
        "Notes.tar",
        true,
    );
    let creation = stage.workspace.new_archive.as_ref().unwrap();
    let (_, suggested, _, formats) = creation.destination_request();
    assert_eq!(suggested, "Weekly-Notes.tar.gz");
    let gzip = formats.selected;
    let compressed_tar = formats
        .formats
        .iter()
        .position(|f| f.extension == "tar.gz")
        .unwrap();
    assert_eq!(
        formats.answer(&suggested, &suggested, gzip),
        (suggested.clone(), gzip)
    );
    assert_eq!(
        formats.answer(&suggested, &suggested, compressed_tar),
        ("Weekly-Notes.tar.tar.gz".into(), compressed_tar)
    );
    assert_eq!(formats.input.as_deref(), Some("Weekly-Notes.tar"));
}

#[test]
fn name_pattern_preflight_does_not_invent_a_seven_letter_input() {
    let prefix = "A".repeat(245);
    let stage = review_pattern(PresetFormat::Zip, format!("{prefix}{{name}}"), "a", true);
    let (_, suggested, _, _) = stage
        .workspace
        .new_archive
        .as_ref()
        .unwrap()
        .destination_request();
    assert_eq!(suggested, format!("{prefix}a.zip"));
}

#[test]
fn name_pattern_respects_the_panel_choice_after_a_type_change() {
    let mut stage = review_pattern(
        PresetFormat::Zip,
        "Weekly-{name}".into(),
        "notes.txt",
        false,
    );
    option(&mut stage, "Choose Destination…");
    let explicit = stage.folder.path().join("Custom.tar");
    stage.workspace.native_picker_request = None;
    let index = stage
        .workspace
        .new_archive
        .as_ref()
        .unwrap()
        .panel_formats()
        .iter()
        .position(|f| *f == PanelFormat::Tar(None))
        .unwrap();
    stage.workspace.creation_destination_picked(
        Some(explicit.clone()),
        Some(index),
        &stage.context,
    );
    stage.service();
    stage.answer("PAX");
    assert!(stage.detail().contains("Custom.tar"), "{}", stage.detail());
    stage.answer("Create Archive");
    assert!(explicit.is_file(), "{:?}", stage.workspace.error);
    assert_eq!(fs::read_dir(stage.archives()).unwrap().count(), 0);
}
