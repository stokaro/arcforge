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
use arcforge_core::archive::stream::StreamFormat;
use arcforge_core::archive::{
    ArchivePassword, CreatePhase, FilterRules, PasswordStatus, Placement,
};
use arcforge_core::settings::Settings;
use zeroize::Zeroizing;

use super::*;
use crate::new_archive::platform_case;
use crate::new_archive::tests::{UsesPages, same};
use crate::new_archive::{Step, page_key as key};
use crate::{FormHost, FormWindow, PasswordAnswer, WorkspaceCommand as C};

struct Shown {
    question: String,
    detail: String,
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

    /// New Archive with the preset of `command` and the folder Field Notes.
    fn begin(&mut self, command: C) {
        self.workspace.dispatch_command(command, &self.context);
        assert!(self.workspace.new_archive.is_some(), "nothing started");
        let source = self.source();
        self.workspace.creation_sources_picked(Some(vec![source]));
        self.settle();
    }

    fn last(&self) -> std::sync::MutexGuard<'_, Vec<Shown>> {
        self.shown.lock().unwrap()
    }

    fn detail(&self) -> String {
        self.last().last().unwrap().detail.clone()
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

impl UsesPages for Stage {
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
    stage.begin(LISTED);
    assert_eq!(stage.chosen(Step::Purpose, key::PRESET), "Tidy");
    assert_eq!(stage.state(Step::Purpose), "7z");
    assert_eq!(stage.state(Step::Save), "Archives");
    stage.toggle(Step::Files, key::LEAVE_OUT, true);
    assert_eq!(
        stage.chosen(Step::Files, key::FILTER),
        "The rules of the preset"
    );
    let trash = platform_case(crate::relocation::MOVE_TO_TRASH);
    assert_eq!(stage.chosen(Step::Save, key::SOURCES), trash);
    stage.create();
    assert!(
        stage.workspace.error.is_none(),
        "{:?}",
        stage.workspace.error
    );
    assert!(stage.last().is_empty(), "nothing was asked");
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
    stage.begin(LISTED);
    stage.create();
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
        stage.settle();
        stage.create();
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

/// Run New Archive with a preset that writes parts and moves the files to the
/// Trash afterward. `opening` runs when the new parts are read back.
fn parts_that_do_not_open(
    opening: impl Fn(&CancellationToken, &Path) + Send + Sync + 'static,
) -> Stage {
    let mut stage = Stage::new(|settings, folder| {
        add(
            settings,
            "Volumes",
            Preset::Create(CreatePreset {
                format: Some(PresetFormat::Tar(Some(StreamFormat::Zstd))),
                volume_size: Some(64 * 1024),
                destination: Some(DestinationPolicy::Folder(folder.join("Archives"))),
                after: Some(PostActionPlan {
                    sources: SourceAction::Trash,
                    reveal: true,
                    ..PostActionPlan::default()
                }),
                ..CreatePreset::default()
            }),
        );
    });
    stage.begin(LISTED);
    let held = hold_jobs(&mut stage.workspace);
    stage.send(arcforge_form::FormEvent::Finish);
    let request = loop {
        stage
            .workspace
            .service_creation(&NoNativeParent, &stage.context);
        stage.workspace.poll();
        if let Ok(request) = held.try_recv() {
            break request;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    let (cancel, folder) = (request.cancel.clone(), stage.archives());
    let report: jobs::ReportProgress = Arc::new(move |sample| {
        if let jobs::JobProgress::Creation(sample) = sample
            && sample.phase == CreatePhase::Opening
        {
            opening(&cancel, &folder);
        }
    });
    let result = jobs::complete(&request, &report, &Default::default());
    assert!(result.is_ok(), "the archive is there");
    held.send(Reply {
        ticket: request.ticket,
        result,
    });
    stage.workspace.poll();
    // Every alert is closed, however many there are.
    let answers = [String::new(), String::new()];
    stage.answers.lock().unwrap().extend(answers);
    super::post_actions::finish(&mut stage.workspace, &stage.context);
    let context = stage.context.clone();
    stage.workspace.service_creation(&NoNativeParent, &context);
    assert!(stage.source().join("notes.txt").is_file());
    assert!(stage.desktop.asked.lock().unwrap().trashed.is_empty());
    stage
}

/// Cancel while the parts are read back: they are there, one sentence says
/// so, and the files that were to go to the Trash stay.
#[test]
fn a_cancel_while_the_new_parts_are_opened_keeps_them_and_the_files() {
    let stage = parts_that_do_not_open(|cancel, _| cancel.cancel());
    assert!(stage.archives().join("Field Notes.tar.zst.001").is_file());
    let shown = stage.last();
    let [only] = &shown[..] else {
        panic!(
            "{:?}",
            shown.iter().map(|it| &it.question).collect::<Vec<_>>()
        );
    };
    assert_eq!(only.question, "“Field Notes.tar.zst.001” was created.");
    assert_eq!(
        only.detail,
        "It was not opened, because you canceled that. The packed files stay where they are."
    );
    let error = &stage.workspace.error;
    assert!(error.is_none(), "{error:?}");
}

/// Parts that cannot be read back: first that they are there, then, from the
/// actions, that the files were not moved and why.
#[test]
fn parts_that_cannot_be_read_back_are_named_and_the_files_stay() {
    let stage = parts_that_do_not_open(|_, folder| {
        let _ = fs::remove_file(folder.join("Field Notes.tar.zst.001"));
    });
    let shown = stage.last();
    let [created, kept] = &shown[..] else {
        panic!(
            "{:?}",
            shown.iter().map(|it| &it.question).collect::<Vec<_>>()
        );
    };
    assert_eq!(created.question, "“Field Notes.tar.zst.001” was created.");
    assert!(
        created.detail.starts_with("It could not be opened."),
        "{}",
        created.detail
    );
    assert!(!created.detail.contains("stay"), "{}", created.detail);
    assert!(
        kept.detail.contains("Field Notes"),
        "{}: {}",
        kept.question,
        kept.detail
    );
}

/// The filter of the preset leaves the log out, and it is in no archive.
#[test]
fn a_file_the_filter_left_out_keeps_its_folder_out_of_the_trash() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Tidy", tidy(folder));
    });
    stage.begin(LISTED);
    stage.create();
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
    stage.begin(LISTED);
    stage.choose(Step::Save, key::SOURCES, "Leave them where they are");
    let elsewhere = stage.folder.path().join("Elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    stage
        .workspace
        .creation_folder_picked(Some(elsewhere.clone()));
    stage.create();
    assert!(elsewhere.join("Field Notes.7z").exists());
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
    stage.begin(LISTED);
    stage.create();
    assert!(stage.workspace.document.is_none());
    let question = stage.last().last().unwrap().question.clone();
    assert_eq!(question, "“Field Notes.7z” is there already.");
    stage
        .answers
        .lock()
        .unwrap()
        .push_back("Save as “Field Notes (1).7z”".into());
    stage.settle();
    assert!(stage.archives().join("Field Notes (1).7z").exists());
    assert_eq!(fs::read(taken).unwrap(), b"mine");
    assert!(!stage.workspace.actions_ready.is_empty());
}

#[test]
fn the_default_preset_is_used_unless_the_menu_says_otherwise() {
    let mut stage = Stage::new(|settings, folder| {
        let plain = CreatePreset {
            format: Some(PresetFormat::Rar(RarVersion::Rar5)),
            ..CreatePreset::default()
        };
        add(settings, "Plain", Preset::Create(plain));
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

    stage.begin(C::NewArchive);
    assert_eq!(stage.chosen(Step::Purpose, key::PRESET), "Tidy");
    stage.workspace.cancel_new_archive();
    stage.begin(C::NewArchiveWith(PresetChoice::Nothing));
    assert_eq!(stage.chosen(Step::Purpose, key::PRESET), "None");
    assert_eq!(stage.state(Step::Purpose), "ZIP");

    // Another one can be chosen on the page, and none again.
    stage.choose(Step::Purpose, key::PRESET, "Plain");
    assert_eq!(stage.state(Step::Purpose), "RAR 5");
    stage.choose(Step::Purpose, key::PRESET, "Tidy");
    assert_eq!(stage.state(Step::Save), "Archives");
    stage.choose(Step::Purpose, key::PRESET, "None");
    assert_eq!(stage.state(Step::Purpose), "ZIP");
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
    stage.workspace.edition = arcforge_core::BuildVariant::Free.into();
    let file = stage.folder.path().join("settings.json");
    let before = fs::read(&file).unwrap();
    for kind in [PresetKind::Create, PresetKind::Extract] {
        assert_eq!(stage.workspace.preset_menu(kind), PresetMenu::default());
    }
    stage.begin(C::NewArchive);
    assert!(stage.find(Step::Purpose, key::PRESET).is_none());
    assert_eq!(stage.state(Step::Purpose), "ZIP");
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
    stage.workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    stage.workspace.reset_settings_dialog = Some(preferences::ResetSettingsDialog::default());
    stage
        .workspace
        .service_reset_settings(&NoNativeParent, &stage.context);
    #[cfg(target_os = "macos")]
    settle_settings_reset(&mut stage.workspace, &stage.context);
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

    // As the default it is left out, and the first page says so.
    let mut stage = Stage::new(|settings, _| {
        let id = add(settings, "Upload", untrusted());
        settings.set_default_preset(&id).unwrap();
    });
    stage
        .workspace
        .dispatch_command(C::NewArchive, &stage.context);
    let problem = stage.row(Step::Files, key::PROBLEM).label;
    assert!(
        problem.contains("The preset “Upload” cannot be used."),
        "{problem}"
    );
    assert!(!stage.workspace.form_window_open(FormWindow::Preset));
    // It cannot be chosen on the page either, which says why.
    stage.choose(Step::Purpose, key::PRESET, "Upload");
    let problem = stage.row(Step::Purpose, key::PROBLEM).label;
    assert!(problem.contains("Allow them"), "{problem}");
    assert_eq!(stage.chosen(Step::Purpose, key::PRESET), "None");
}

/// A store with `password` under a new name of a preset, or an empty one.
fn store_with(password: Option<&str>) -> (RememberedPasswords, CredentialId) {
    let id = CredentialId::new().unwrap();
    let store = RememberedPasswords::new(Arc::new(MemoryStore::new(StoreKind::Keychain)));
    if let Some(password) = password {
        store
            .remember(
                &CredentialKey::for_preset(&id),
                &ArchivePassword::new(password.into()).unwrap(),
            )
            .unwrap();
    }
    (store, id)
}

fn with_store(
    (store, id): (RememberedPasswords, CredentialId),
    change: impl Fn(&mut CreatePreset, &std::path::Path),
) -> Stage {
    let mut stage = Stage::new(|settings, root| {
        let Preset::Create(mut preset) = rar(PasswordPolicy::Stored(id)) else {
            unreachable!();
        };
        change(&mut preset, root);
        add(settings, "Secret", Preset::Create(preset));
    });
    stage.workspace.set_credential_store(store);
    stage.begin(LISTED);
    stage
}

fn is_protected(stage: &Stage) -> bool {
    let document = stage.workspace.document.as_ref().expect("it opened");
    document.snapshot.password_status() != PasswordStatus::NotNeeded
}

#[test]
fn the_password_of_a_preset_comes_from_the_store_or_is_asked_for() {
    // Nothing in the store: the page says so and has the fields. Without a
    // password nothing is written.
    let mut stage = with_store(store_with(None), |_, _| {});
    let problem = stage.row(Step::Protection, key::PROBLEM).label;
    assert!(
        problem.starts_with("The password of the preset is not in "),
        "{problem}"
    );
    assert!(!stage.can_create());
    assert_eq!(stage.status(), "The archive has no password yet.");
    stage.password(same("typed"));
    assert_eq!(stage.state(Step::Protection), "Password, names hidden");
    stage.create();
    assert!(is_protected(&stage));

    // With the password in the store nothing is asked.
    let mut stage = with_store(store_with(Some("sentinel")), |_, _| {});
    let note = stage.row(Step::Protection, key::STORED).label;
    assert_eq!(
        note,
        "The archive gets the password of the preset “Secret”."
    );
    assert!(stage.find(Step::Protection, key::PASSWORD).is_none());
    assert_eq!(stage.state(Step::Protection), "Password, names hidden");
    assert!(!format!("{:?}", stage.form()).contains("sentinel"));
    // Another one can be typed instead.
    stage.press(Step::Protection, key::STORED);
    assert!(!stage.can_create());
    stage.password(same("typed"));
    stage.create();
    assert!(is_protected(&stage));
}

/// The preset is for a RAR archive with a password, and the user chooses a
/// format without passwords: the archive is not written without the password
/// until No password is chosen, and RAR brings the password back.
#[test]
fn a_format_without_passwords_never_drops_the_password_of_a_preset() {
    let start = || {
        with_store(store_with(Some("sentinel")), |preset, root| {
            preset.destination = Some(DestinationPolicy::Folder(root.join("Archives")));
        })
    };
    let written = |stage: &Stage| fs::read_dir(stage.archives()).unwrap().count();
    let mut stage = start();
    stage.kind("TAR");
    assert!(!stage.can_create());
    stage.send(arcforge_form::FormEvent::Finish);
    stage.settle();
    assert!(stage.workspace.document.is_none());
    assert_eq!(written(&stage), 0);
    assert_eq!(stage.form().page, Step::Protection as usize);
    // Back to RAR: the password is still there.
    stage.kind("RAR");
    stage.create();
    assert!(is_protected(&stage));

    let mut stage = start();
    stage.kind("TAR");
    stage.choose(Step::Protection, key::PROTECT, "No password");
    stage.create();
    assert!(!is_protected(&stage));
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
    stage.begin(LISTED);
    stage.password(same("sentinel"));
    stage.kind("ZIP");
    assert!(!stage.can_create());
    assert_eq!(stage.status(), "ZIP cannot hide names. 7z and RAR can.");
    stage.choose(Step::Protection, key::PROTECT, "A password for the files");
    stage.create();
    let document = stage.workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
}

/// Where the window has no password fields, as on Linux, its button opens
/// the prompt of the system.
#[test]
fn without_fields_the_prompt_of_the_system_asks_for_the_password() {
    let mut stage = Stage::new(|_, _| {});
    stage.begin(C::NewArchive);
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = asked.clone();
    let typed = |password: &'static str, repeated: &'static str| PasswordAnswer::Typed {
        password: Zeroizing::new(password.into()),
        confirmation: Some(Zeroizing::new(repeated.into())),
        remember: false,
    };
    let mut answers = vec![
        typed("one", "other"),
        typed("sentinel", "sentinel"),
        PasswordAnswer::Cancel,
    ]
    .into_iter();
    stage
        .workspace
        .set_native_password_prompt(Box::new(move |request, _| {
            log.lock().unwrap().push(request.detail);
            Box::pin(std::future::ready(answers.next().expect("one prompt more")))
        }));
    stage.choose(Step::Protection, key::PROTECT, "A password for the files");
    let button = |stage: &mut Stage| match stage.row(Step::Protection, key::PASSWORD).control {
        arcforge_form::Control::NewPassword(fields) => fields.button,
        other => panic!("{other:?}"),
    };
    assert_eq!(button(&mut stage), platform_case("Set Password…"));
    stage.press(Step::Protection, key::PASSWORD);
    assert_eq!(asked.lock().unwrap().len(), 2, "a mismatch asks again");
    assert_eq!(button(&mut stage), platform_case("Change Password…"));
    // Cancel keeps the password from before.
    stage.press(Step::Protection, key::PASSWORD);
    assert_eq!(stage.state(Step::Protection), "Password");
    stage.create();
    assert!(is_protected(&stage));
}

/// Save as Preset keeps the choices of the pages, and the password only as a
/// question.
#[test]
fn the_choices_can_be_saved_as_a_preset() {
    let confirm = |stage: &mut Stage| {
        #[cfg(target_os = "macos")]
        {
            let (field, row) = stage.form().assistant.unwrap().enter.unwrap();
            assert_eq!(field, key::PRESET_NAME);
            stage.send(arcforge_form::FormEvent::Press { row });
            stage.settle();
        }
        #[cfg(not(target_os = "macos"))]
        stage.press(Step::Save, key::SAVE_PRESET);
    };
    let mut stage = Stage::new(|_, _| {});
    stage.begin(C::NewArchive);
    stage.choose(Step::Purpose, key::PURPOSE, "A backup that can be repaired");
    stage.choose(Step::Parts, key::PARTS, "Several parts");
    stage.choose(Step::Protection, key::PROTECT, "A password for the files");
    stage.password(same("sentinel"));
    stage.press(Step::Save, key::SAVE_PRESET);
    stage.text(Step::Save, key::PRESET_NAME, "Weekly Backup");
    confirm(&mut stage);
    let row = stage.row(Step::Save, key::SAVE_PRESET);
    assert_eq!(row.label, "Saved as “Weekly Backup”.");
    let saved = stage.workspace.presets.named("Weekly Backup").unwrap();
    let Ok(Preset::Create(values)) = &saved.value else {
        panic!("a preset for new archives");
    };
    assert_eq!(values.format, Some(PresetFormat::Rar(RarVersion::Rar5)));
    assert_eq!(values.volume_size, Some(100_000_000));
    assert_eq!(values.password, Some(PasswordPolicy::Ask));
    // The same name again is refused, and the name can be changed.
    stage.press(Step::Save, key::SAVE_PRESET);
    stage.text(Step::Save, key::PRESET_NAME, "Weekly Backup");
    confirm(&mut stage);
    assert!(stage.find(Step::Save, key::PRESET_NAME).is_some());
    assert_eq!(stage.workspace.presets.items().len(), 1);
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

#[cfg(target_os = "macos")]
#[cfg_attr(
    arcforge_variant = "app-store",
    ignore = "the sandbox omits program actions"
)]
#[test]
fn macos_extraction_discloses_the_approved_command_until_the_user_opts_out() {
    use ExtractionFormAction as A;
    use arcforge_core::archive::post_action::ProgramArgument;
    let mut stage = Stage::new(|settings, folder| {
        let mut preset = unpack(folder);
        preset.filter = None;
        preset.after = Some(PostActionPlan {
            programs: vec![ProgramAction {
                program: folder.join("Archive Review"),
                arguments: vec![ProgramArgument::Text("sample-argument".to_owned())],
                time_limit_seconds: 45,
            }],
            ..Default::default()
        });
        let id = add(settings, "Check", Preset::Extract(preset));
        settings.approve_preset_programs(&id);
    });
    let archive = stage.folder.path().join("field.zip");
    fs::write(&archive, stored_zip(b"notes.txt", b"Keep the original")).unwrap();
    let workspace = &mut stage.workspace;
    workspace.set_native_extraction_form_attached(true);
    workspace.open(archive, &stage.context);
    finish_job(workspace);
    workspace.dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
    let form = workspace.native_extraction_form().unwrap();
    let check = |note: &str| {
        for detail in ["Archive Review", "sample-argument", "45 seconds"] {
            assert!(note.contains(detail), "{detail} missing from {note}");
        }
    };
    check(&form.note);
    let send = |w: &mut ArchiveWorkspace, action| {
        w.answer_native_extraction_form(form.serial, action, &stage.context)
    };
    send(workspace, A::Options(true));
    send(workspace, A::EditAfter);
    check(&workspace.native_extraction_form().unwrap().note);
    send(workspace, A::ProgramsAfter(false));
    send(workspace, A::ApplyAfter);
    assert!(workspace.extraction_plan().programs.is_empty());
    assert!(
        !workspace
            .native_extraction_form()
            .unwrap()
            .note
            .contains("sample-argument")
    );
    send(workspace, A::EditAfter);
    check(&workspace.native_extraction_form().unwrap().note);
    send(workspace, A::Cancel);
    send(workspace, A::Cancel);
    assert!(workspace.actions_ready.is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_a_preset_starts_with_every_entry_and_the_short_sheet_can_narrow_it_once() {
    use ExtractionFormAction as A;
    use arcforge_core::archive::ConflictChoice;
    let mut stage = Stage::new(|settings, folder| {
        let preset = ExtractPreset {
            destination: Some(DestinationPolicy::Folder(folder.join("Archives"))),
            existing_files: Some(ConflictChoice::KeepBoth),
            after: Some(PostActionPlan {
                reveal: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let id = add(settings, "Review Copies", Preset::Extract(preset));
        settings.set_default_preset(&id).unwrap();
    });
    let parent = stage.archives();
    let archive = stage.folder.path().join("field.zip");
    let bytes = stored_zip_entries(&[
        (b"Illustrations/A.png", b"A"),
        (b"Illustrations/B.png", b"B"),
        (b"Illustrations/C.png", b"C"),
        (b"Notes.txt", b"Keep the original"),
    ]);
    fs::write(&archive, &bytes).unwrap();
    let context = &stage.context;
    let workspace = &mut stage.workspace;
    workspace.set_native_extraction_form_attached(true);
    workspace.open(archive.clone(), context);
    finish_job(workspace);
    workspace.selected_entries = [0, 1, 2].into_iter().collect();
    for _ in 0..2 {
        workspace.dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), context);
        let form = workspace.native_extraction_form().unwrap();
        assert!(form.all && !form.expanded && form.new_folder);
        assert_eq!(form.selected, 3);
        assert_eq!(workspace.extraction.parent(), parent);
        let send = |w: &mut ArchiveWorkspace, action| {
            w.answer_native_extraction_form(form.serial, action, context)
        };
        send(workspace, A::ScopeAll(false));
        let short = workspace.native_extraction_form().unwrap();
        assert!(!short.all && !short.expanded && !short.new_folder);
        for word in ["Review Copies", "Keep both", "Show results in Finder"] {
            assert!(short.note.contains(word), "{}", short.note);
        }
        assert!(!short.note.contains("Ask reviews"), "{}", short.note);
        send(workspace, A::ScopeAll(true));
        assert!(workspace.native_extraction_form().unwrap().new_folder);
        // The user types in the suggested folder without touching Placement.
        // An invalid edit must not fall through to direct placement either.
        send(workspace, A::FolderName("Pictures/Bad".into()));
        send(workspace, A::ScopeAll(false));
        let invalid = workspace.native_extraction_form().unwrap();
        assert!(invalid.new_folder && !invalid.can_continue);
        send(workspace, A::ScopeAll(true));
        send(workspace, A::FolderName("Pictures".into()));
        send(workspace, A::ScopeAll(false));
        let changed = workspace.native_extraction_form().unwrap();
        assert!(changed.new_folder && !changed.all);
        assert_eq!(changed.folder_name, "Pictures");
        assert_eq!(workspace.extraction.target(), parent.join("Pictures"));
        send(workspace, A::NewFolder(false));
        assert_eq!(workspace.extraction.target(), parent);
        send(workspace, A::Cancel);
        assert_eq!(workspace.selected_entries, [0, 1, 2].into_iter().collect());
        workspace.dispatch_command(C::ExtractWith(PresetChoice::Nothing), context);
        assert!(matches!(
            workspace.native_picker_request.take(),
            Some(NativePickerPurpose::ExtractionParent {
                scope: ExtractionScope::All,
                keep_name: false,
            })
        ));
        workspace.review_extraction_parent(ExtractionScope::All, parent.clone(), false);
        let fresh = workspace.native_extraction_form().unwrap();
        assert!(fresh.all && fresh.new_folder);
        assert_ne!(fresh.folder_name, "Pictures");
        assert!(!fresh.note.contains("Review Copies") && !fresh.note.contains("Show results"));
        assert_eq!(workspace.extraction_defaults.files, ConflictChoice::Stop);
        workspace.answer_native_extraction_form(fresh.serial, A::Cancel, context);
        assert!(fs::read_dir(&parent).unwrap().next().is_none());
        assert_eq!(fs::read(&archive).unwrap(), bytes);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_filter_and_afterward_survive_the_picker_for_one_extraction() {
    use ExtractionFormAction as A;
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Unpack", Preset::Extract(unpack(folder)));
    });
    let archive = stage.folder.path().join("field.zip");
    let bytes = stored_zip_entries(&[
        (b"notes.txt", b"Keep the original"),
        (b"debug.log", b"excluded"),
    ]);
    fs::write(&archive, &bytes).unwrap();
    let parent = stage.archives();
    let context = &stage.context;
    let workspace = &mut stage.workspace;
    workspace.set_native_extraction_form_attached(true);
    workspace.open(archive.clone(), context);
    finish_job(workspace);
    workspace.dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), context);
    let form = workspace.native_extraction_form().unwrap();
    assert!(form.can_choose_after);
    assert!(!form.note.contains("Trash"));
    let send = |w: &mut ArchiveWorkspace, action| {
        w.answer_native_extraction_form(form.serial, action, context)
    };
    send(workspace, A::Options(true));
    send(workspace, A::EditAfter);
    send(workspace, A::NotifyAfter(true));
    send(workspace, A::Continue);
    assert!(workspace.extraction.request.is_none());
    send(workspace, A::Cancel);
    send(workspace, A::EditAfter);
    let choices = workspace.native_extraction_form().unwrap().after.unwrap();
    assert!(!choices.notify && !choices.reveal && choices.programs.is_none());
    send(workspace, A::ProgramsAfter(true));
    send(workspace, A::RevealAfter(true));
    send(workspace, A::ApplyAfter);
    send(workspace, A::Options(false));
    let other = parent.join("Elsewhere");
    fs::create_dir(&other).unwrap();
    workspace.review_extraction_parent(ExtractionScope::All, other.clone(), true);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let form = loop {
        workspace.poll_background(context);
        let view = workspace.native_extraction_form().unwrap();
        if view.can_continue {
            break view;
        }
        assert!(std::time::Instant::now() < until, "{}", view.note);
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(!form.expanded && form.filter_active);
    for text in [
        "1 to extract",
        "Show results in Finder",
        "original archive stays in place",
    ] {
        assert!(form.note.contains(text), "{}", form.note);
    }
    workspace.answer_native_extraction_form(form.serial, A::Continue, context);
    finish_job(workspace);
    super::post_actions::finish(workspace, context);
    let target = other.join("field-extracted");
    assert_eq!(
        fs::read(target.join("notes.txt")).unwrap(),
        b"Keep the original"
    );
    assert!(!target.join("debug.log").exists());
    assert_eq!(fs::read(&archive).unwrap(), bytes);
    let asked = stage.desktop.asked.lock().unwrap();
    assert_eq!(asked.revealed, [target.join("notes.txt")]);
    assert!(asked.notices.is_empty() && asked.trashed.is_empty());
    drop(asked);
    workspace.close_extraction_sheet();
    workspace.dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), context);
    assert!(!workspace.extraction_plan().reveal);
    assert_eq!(
        workspace.extraction.preset.as_ref().unwrap().plan().sources,
        SourceAction::Trash
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_filter_in_the_fallback_sheet_cannot_move_a_whole_archive() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Unpack", Preset::Extract(unpack(folder)));
    });
    let archive = stage.folder.path().join("field.zip");
    let bytes = stored_zip(b"notes.txt", b"Keep the original");
    fs::write(&archive, &bytes).unwrap();
    let workspace = &mut stage.workspace;
    workspace.set_native_extraction_form_attached(false);
    workspace.open(archive.clone(), &stage.context);
    finish_job(workspace);
    workspace.dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
    let note = workspace.extraction_preset_note().unwrap();
    assert!(
        note.contains("Filter: ") && note.contains("original archive stays in place"),
        "{note}"
    );
    assert!(!note.contains("Trash"));
    workspace.start_extraction(&stage.context);
    finish_job(workspace);
    super::post_actions::finish(workspace, &stage.context);
    assert!(stage.desktop.asked.lock().unwrap().trashed.is_empty());
    assert_eq!(fs::read(&archive).unwrap(), bytes);
    assert_eq!(
        fs::read(stage.archives().join("field-extracted/notes.txt")).unwrap(),
        b"Keep the original"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_selected_extraction_keeps_the_source_even_when_every_member_was_selected() {
    let mut stage = Stage::new(|settings, folder| {
        let mut preset = unpack(folder);
        preset.filter = None;
        add(settings, "Unpack", Preset::Extract(preset));
    });
    let archive = stage.folder.path().join("field.zip");
    let bytes = stored_zip(b"notes.txt", b"Keep the original");
    fs::write(&archive, &bytes).unwrap();
    let workspace = &mut stage.workspace;
    workspace.set_native_extraction_form_attached(true);
    workspace.open(archive.clone(), &stage.context);
    finish_job(workspace);
    workspace.mark_row(&RowKey::Entry(0), true);
    workspace.dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
    let form = workspace.native_extraction_form().unwrap();
    workspace.answer_native_extraction_form(
        form.serial,
        ExtractionFormAction::ScopeAll(false),
        &stage.context,
    );
    assert_eq!(workspace.extraction.scope, ExtractionScope::Selected);
    workspace.answer_native_extraction_form(
        form.serial,
        ExtractionFormAction::Continue,
        &stage.context,
    );
    finish_job(workspace);
    super::post_actions::finish(workspace, &stage.context);
    assert!(stage.desktop.asked.lock().unwrap().trashed.is_empty());
    assert_eq!(fs::read(&archive).unwrap(), bytes);
    assert_eq!(
        fs::read(stage.archives().join("field-extracted/notes.txt")).unwrap(),
        b"Keep the original"
    );
}

#[test]
fn a_preset_fills_in_the_extraction_form_and_narrows_what_is_extracted() {
    let mut stage = Stage::new(|settings, folder| {
        let mut preset = unpack(folder);
        preset.after.as_mut().unwrap().notify = true;
        add(settings, "Unpack", Preset::Extract(preset));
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

#[cfg(target_os = "macos")]
#[test]
fn macos_empty_preset_filter_blocks_both_output_routes_before_writing() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Unpack", Preset::Extract(unpack(folder)));
    });
    let archive = stage.folder.path().join("logs.zip");
    fs::write(&archive, stored_zip(b"debug.log", b"noise")).unwrap();
    let workspace = &mut stage.workspace;
    workspace.set_native_extraction_form_attached(true);
    workspace.open(archive, &stage.context);
    finish_job(workspace);
    workspace.dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
    let form = workspace.native_extraction_form().unwrap();
    assert!(
        !form.can_continue,
        "the preset must be checked before approval"
    );
    for action in [
        ExtractionFormAction::ShowAll,
        ExtractionFormAction::Continue,
    ] {
        workspace.answer_native_extraction_form(form.serial, action, &stage.context);
        assert!(workspace.extraction.request.is_none());
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        workspace.poll_background(&stage.context);
        let form = workspace.native_extraction_form().unwrap();
        assert!(!form.can_continue);
        if form.note.contains("0 to extract") {
            break;
        }
        assert!(std::time::Instant::now() < until, "{}", form.note);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(workspace.actions_ready.is_empty());
    assert_eq!(fs::read_dir(stage.archives()).unwrap().count(), 0);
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
fn a_filter_that_takes_no_file_says_so() {
    let mut stage = Stage::new(|settings, folder| {
        add(settings, "Tidy", tidy(folder));
    });
    stage.workspace.dispatch_command(LISTED, &stage.context);
    let log = stage.source().join("debug.log");
    stage.workspace.creation_sources_picked(Some(vec![log]));
    stage.settle();
    assert_eq!(stage.status(), "The filter takes none of these files.");
    assert!(!stage.can_create());
    // Without the filter the file goes in.
    stage.toggle(Step::Files, key::LEAVE_OUT, true);
    stage.choose(Step::Files, key::FILTER, "None");
    assert!(stage.can_create());
}

/// A saved filter can be chosen on the page, without a preset.
#[test]
fn a_saved_filter_leaves_files_out() {
    let mut stage = Stage::new(|settings, _| {
        let mut filters = settings.saved::<FilterRules>();
        filters.add("Without logs", no_logs()).unwrap();
        settings.set_saved(&filters);
    });
    stage.begin(C::NewArchive);
    stage.toggle(Step::Files, key::LEAVE_OUT, true);
    stage.choose(Step::Files, key::FILTER, "Without logs");
    stage.create();
    let names = stage.written_names();
    assert!(
        !names.iter().any(|name| name.ends_with(".log")),
        "{names:?}"
    );
    assert!(names.iter().any(|name| name.ends_with("notes.txt")));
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
    stage.begin(LISTED);
    stage.send(arcforge_form::FormEvent::Finish);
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
            .service_creation(&NoNativeParent, &stage.context);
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
        // A whole extraction eligible to move the source, until Stop.
        let preset = ExtractPreset {
            filter: None,
            ..unpack(folder)
        };
        add(settings, "Unpack", Preset::Extract(preset));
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
    let extract = |names: &[&[u8]], selected: &[EntryId], native: bool| {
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
        stage.workspace.set_native_extraction_form_attached(native);
        stage
            .workspace
            .dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
        if !selected.is_empty() {
            stage.workspace.selected_entries = selected.iter().copied().collect();
            stage.workspace.extraction.scope = ExtractionScope::Selected;
        }
        #[cfg(target_os = "macos")]
        if native {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !stage
                .workspace
                .native_extraction_form()
                .unwrap()
                .can_continue
            {
                stage.workspace.poll_background(&stage.context);
                assert!(
                    std::time::Instant::now() < until,
                    "the native filter never finished"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        stage.workspace.start_extraction(&stage.context);
        finish_job(&mut stage.workspace);
        assert_eq!(stage.extraction_error(), None);
        stage
    };
    let names: [&[u8]; 4] = [b"notes.txt", b"one.log", b"two.log", b"picture.png"];
    let stage = extract(&names, &[], false);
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
    let stage = extract(&names, &[0, 1], false);
    assert_eq!(
        stage.workspace.error.as_deref(),
        Some("1 entry was left out: the filter needs a value the archive does not have.")
    );
    // What the rules do not want is no problem.
    let stage = extract(&[b"notes.txt", b"picture.png"], &[], false);
    assert_eq!(stage.workspace.error, None);
    #[cfg(target_os = "macos")]
    {
        let stage = extract(&names, &[0, 1], true);
        assert_eq!(
            stage.workspace.error.as_deref(),
            Some("1 entry was left out: the filter needs a value the archive does not have.")
        );
    }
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
fn compression_controls_of_a_7z_use_the_writer_estimate() {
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
    stage.begin(LISTED);
    stage.toggle(Step::Compression, key::ADVANCED, true);
    let plan = stage.row(Step::Compression, key::PLAN).label;
    for phrase in [
        "64 KiB",
        "up to 2 threads",
        "1234567 bytes",
        "encoder workspaces",
    ] {
        assert!(plan.contains(phrase), "missing {phrase} in {plan}");
    }
    // A size that the page does not offer stays chosen.
    assert_eq!(stage.chosen(Step::Compression, key::BLOCK), "1234567 B");
}

fn proposed_name(stage: &mut Stage) -> String {
    match stage.row(Step::Save, key::NAME).control {
        arcforge_form::Control::Text { value, .. } => value,
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_name_pattern_of_a_preset_matches_the_cli() {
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
    stage.begin(LISTED);
    assert_eq!(proposed_name(&mut stage), "Weekly-Field Notes-final.7z");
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
    here.begin(LISTED);
    assert!(here.form().brief().is_some());
    here.send(arcforge_form::FormEvent::Detail(true));
    assert_eq!(here.state(Step::Protection), "Password, names hidden");
    assert!(!format!("{:?}", here.form()).contains("local-sentinel"));
    let archive = here.archives().join("Send-Field Notes.7z");
    here.workspace.creation_folder_picked(Some(here.archives()));
    here.create();
    let doc = here.workspace.document.as_ref().unwrap();
    assert_eq!(doc.snapshot.path(), archive);
    assert_ne!(doc.snapshot.password_status(), PasswordStatus::NotNeeded);

    let mut away = imported(RememberedPasswords::new(Arc::new(MemoryStore::new(
        StoreKind::Keychain,
    ))));
    away.begin(LISTED);
    let problem = away.row(Step::Protection, key::PROBLEM).label;
    assert!(
        problem.starts_with("The password of the preset is not in "),
        "{problem}"
    );
    assert!(!away.can_create());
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
        stage.settle();
        stage
    };

    let mut group = review(CreateOutputs::One, false);
    assert_eq!(proposed_name(&mut group), "Send-Field Notes-v1.zip");
    group.create();
    assert!(group.archives().join("Send-Field Notes-v1.zip").is_file());

    let mut separate = review(CreateOutputs::Each, false);
    let names = separate.row(Step::Save, key::NAME).label;
    assert!(names.contains("Send-{name}-v1"), "{names}");
    separate.create();
    for name in ["Send-notes.txt-v1.zip", "Send-debug.log-v1.zip"] {
        assert!(
            separate.archives().join(name).is_file(),
            "{:?}",
            separate.workspace.error
        );
    }

    let mut conflict = review(CreateOutputs::Each, true);
    conflict.create();
    assert_eq!(
        fs::read(conflict.archives().join("Send-notes.txt-v1.zip")).unwrap(),
        b"keep"
    );
    assert!(!conflict.archives().join("Send-debug.log-v1.zip").exists());
}

fn with_pattern(format: PresetFormat, pattern: String, leaf: &str) -> Stage {
    use arcforge_core::archive::preset::NamePattern;

    let mut stage = Stage::new(|settings, folder| {
        add(
            settings,
            "Team",
            Preset::Create(CreatePreset {
                format: Some(format),
                name_pattern: Some(NamePattern::parse(&pattern).unwrap()),
                destination: Some(DestinationPolicy::Folder(folder.join("Archives"))),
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
    stage.settle();
    stage
}

#[test]
fn a_name_pattern_keeps_the_suffix_of_a_tar_in_a_gzip_file() {
    use arcforge_core::archive::stream::StreamFormat;
    let mut stage = with_pattern(
        PresetFormat::Stream(StreamFormat::Gzip),
        "Weekly-{name}".into(),
        "Notes.tar",
    );
    assert_eq!(proposed_name(&mut stage), "Weekly-Notes.tar.gz");
    // Leaving the field without a change keeps the format.
    stage.text(Step::Save, key::NAME, "Weekly-Notes.tar.gz");
    assert_eq!(stage.state(Step::Purpose), "gzip");
}

#[test]
fn a_name_pattern_does_not_invent_a_seven_letter_input() {
    let prefix = "A".repeat(245);
    let mut stage = with_pattern(PresetFormat::Zip, format!("{prefix}{{name}}"), "a");
    assert_eq!(proposed_name(&mut stage), format!("{prefix}a.zip"));
}

#[test]
fn a_typed_name_wins_over_the_pattern_also_after_a_change_of_format() {
    let mut stage = with_pattern(PresetFormat::Zip, "Weekly-{name}".into(), "notes.txt");
    stage.text(Step::Save, key::NAME, "Custom.tar");
    assert_eq!(stage.state(Step::Purpose), "TAR");
    stage.create();
    assert!(stage.archives().join("Custom.tar").is_file());
    assert_eq!(fs::read_dir(stage.archives()).unwrap().count(), 1);
}

#[test]
fn windows_output_filters_can_only_narrow_an_extraction_preset() {
    let mut stage = Stage::new(|settings, folder| {
        let mut preset = unpack(folder);
        preset.after = None;
        add(settings, "No logs", Preset::Extract(preset));
    });
    let archive = stage.folder.path().join("field.zip");
    fs::write(
        &archive,
        stored_zip_records(
            &[
                (b"notes.txt", b"keep", 0),
                (b"debug.log", b"left out by preset", 0),
                (b"draft.txt", b"left out in Inspector", 0),
            ],
            None,
        ),
    )
    .unwrap();
    let workspace = &mut stage.workspace;
    workspace.windows_workspace = true;
    workspace.open(archive, &stage.context);
    finish_job(workspace);
    workspace.dispatch_command(C::ExtractWith(PresetChoice::Listed(0)), &stage.context);
    if workspace.current.is_some() {
        finish_job(workspace);
    }
    workspace.extraction.expanded = true;
    let edit = workspace.extraction.pane.as_mut().unwrap().edit_filter();
    edit.include = "*".into();
    edit.exclude = "draft.txt".into();
    super::extraction_sheet::windows_filter_preview(workspace, "1 file to extract");
    workspace.extraction.pane.as_mut().unwrap().apply_filter();
    let target = workspace.extraction.target();
    assert_eq!(workspace.extraction.placement, Placement::NewDirectory);
    assert!(!target.exists());
    workspace.start_extraction(&stage.context);
    finish_job(workspace);
    assert_eq!(stage.extraction_error(), None);
    assert_eq!(fs::read(target.join("notes.txt")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(target).unwrap().count(), 1);
}

#[test]
fn windows_review_changes_the_preset_without_broadening_the_scope_or_writing_files() {
    let mut stage = Stage::new(|settings, _| {
        add(
            settings,
            "Flat",
            Preset::Extract(ExtractPreset {
                flat: Some(true),
                ..Default::default()
            }),
        );
    });
    let archive = stage.folder.path().join("notes.zip");
    fs::write(
        &archive,
        stored_zip_records(
            &[(b"Part/one.txt", b"one", 0), (b"other.txt", b"two", 0)],
            None,
        ),
    )
    .unwrap();
    let w = &mut stage.workspace;
    w.windows_workspace = true;
    w.open(archive, &stage.context);
    finish_job(w);
    w.selected_entries.insert(0);
    w.present_extraction(
        ExtractionScope::Selected,
        stage.folder.path().to_owned(),
        false,
    );
    let initial = w.extraction_defaults.flatten;
    let original = w.extraction.parent();
    let selection = w.selected_entries.clone();
    w.run_menu_command(
        MenuCommand::ReviewPreset(PresetChoice::Listed(0)),
        &stage.context,
    );
    assert!(w.extraction_defaults.flatten);
    assert!(w.confirmed_selection().is_none());
    assert_eq!(w.extraction.parent(), original);
    assert_eq!(w.extraction.scope, ExtractionScope::Selected);
    assert_eq!(w.selected_entries, selection);
    assert!(w.extraction.preset.is_some());
    w.run_menu_command(
        MenuCommand::ReviewPreset(PresetChoice::Nothing),
        &stage.context,
    );
    assert!(w.extraction.preset.is_none());
    assert_eq!(w.extraction_defaults.flatten, initial);
    w.selected_entries.clear();
    w.run_menu_command(
        MenuCommand::ReviewPreset(PresetChoice::Listed(0)),
        &stage.context,
    );
    assert!(w.extraction.preset.is_none());
    assert!(!stage.folder.path().join("one.txt").exists());
    assert!(!stage.folder.path().join("other.txt").exists());
}
