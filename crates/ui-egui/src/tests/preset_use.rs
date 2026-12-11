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
use crate::new_archive::platform_case;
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
            if self.workspace.current.is_some() {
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
        stage.workspace.actions_ready.is_some(),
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
    stage.answer("Options…");
    assert_eq!(stage.labels()[0], platform_case("Choose Destination…"));
    stage.answer("Skip Actions Afterward");
    assert!(stage.detail().contains("Nothing is done afterward."));
    stage.answer("Create Archive");
    assert!(stage.workspace.document.is_some());
    assert!(stage.workspace.actions_ready.is_none());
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
    assert!(stage.workspace.actions_ready.is_some());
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
    assert!(stage.workspace.actions_ready.take().is_some());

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
    assert!(stage.workspace.actions_ready.is_none());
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
