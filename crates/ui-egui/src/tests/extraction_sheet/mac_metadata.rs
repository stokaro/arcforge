//! The question about macOS metadata when the settings are Ask (#1108).

use std::sync::Mutex;

use super::*;
use crate::new_archive::platform_case;
use crate::preferences::mac_metadata_name;

/// A ZIP from Finder's Compress, whose members are read when needed. See
/// docs/apple-double.md#fixtures.
const SEQUESTERED: &str =
    include_str!("../../../../../tests/fixtures/ditto-macos-appledouble-sequestered.zip.hex");

fn finder_zip() -> Fixture {
    let fixture = Fixture::new(b"placeholder.txt");
    let digits: Vec<u8> = SEQUESTERED.bytes().filter(u8::is_ascii_hexdigit).collect();
    let bytes: Vec<u8> = digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    fs::write(&fixture.path, bytes).unwrap();
    fixture
}

/// The bytes of a member that macOS wrote.
pub(in crate::tests) fn finder_member() -> Vec<u8> {
    let fixture = finder_zip();
    let document = fixture.document();
    let mut entries = document.snapshot.entries.iter();
    let member = entries
        .find(|entry| entry.name.display == "__MACOSX/Notes/._a.txt")
        .unwrap();
    arcforge_core::archive::read_apple_double(
        &document.snapshot,
        member.id,
        &arcforge_core::archive::StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

/// The choices as the question offers them: the system's default first.
fn choices() -> Vec<AppleDoubleChoice> {
    use AppleDoubleChoice::{Apply, Keep, Skip};
    if cfg!(target_os = "macos") {
        vec![Apply, Keep, Skip]
    } else {
        vec![Skip, Keep]
    }
}

type Alerts = Arc<Mutex<Vec<NativeAlert>>>;

/// A window with `fixture` open and Ask in its settings, whose alerts are
/// recorded and get `answers`.
fn asking(fixture: &Fixture, answers: &[NativeAlertAnswer]) -> (ArchiveWorkspace, Alerts) {
    let mut workspace = open(fixture);
    workspace.apple_double_policy = AppleDoublePolicy::Ask;
    let alerts = Alerts::default();
    let record = alerts.clone();
    let mut answers = std::collections::VecDeque::from(answers.to_vec());
    workspace.set_native_alerts(Box::new(move |alert, _| {
        let answer = answers
            .pop_front()
            .unwrap_or_else(|| panic!("an alert nobody expected: {alert:?}"));
        record.lock().unwrap().push(alert);
        Box::pin(std::future::ready(answer))
    }));
    (workspace, alerts)
}

/// Start the extraction into `out` itself, with the alerts answered, up to
/// its question or its end.
fn start(workspace: &mut ArchiveWorkspace, out: &Path, scope: ExtractionScope) {
    let context = egui::Context::default();
    workspace.review_extraction_parent(scope, out.to_path_buf(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.placement_chosen = true;
    workspace.start_extraction(&context);
    workspace.service_native_picker(&NoNativeParent, &context);
    until_held(workspace);
}

fn questions(alerts: &Alerts) -> Vec<String> {
    let alerts = alerts.lock().unwrap();
    alerts.iter().map(|alert| alert.question.clone()).collect()
}

const EXTRACT: &str = "Extract archive entries";

fn walk_names(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for name in names(folder) {
        let path = folder.join(&name);
        if path.is_dir() {
            found.extend(
                walk_names(&path)
                    .iter()
                    .map(|below| format!("{name}/{below}")),
            );
        } else {
            found.push(name);
        }
    }
    found
}

/// The question comes once, says how many files it is about, and has the
/// choices of the system. Its answer is that of this extraction only.
#[test]
fn an_extraction_asks_once_before_it_writes_and_follows_the_answer() {
    // The TAR's members are known since it was opened.
    for archive in [macos_tar_fixture, finder_zip] {
        for (index, choice) in choices().into_iter().enumerate() {
            let fixture = archive();
            let out = folder(&fixture);
            let context = egui::Context::default();
            let (mut workspace, alerts) = asking(
                &fixture,
                &[
                    NativeAlertAnswer::Action(0),
                    NativeAlertAnswer::Action(index),
                    NativeAlertAnswer::Cancel,
                ],
            );
            start(&mut workspace, &out, ExtractionScope::All);
            assert!(workspace.extraction.held.is_some(), "{choice:?}");
            assert_eq!(names(&out), Vec::<String>::new(), "{choice:?}");
            assert_eq!(questions(&alerts), [EXTRACT]);

            workspace.service_native_picker(&NoNativeParent, &context);
            finish_job(&mut workspace);
            assert_eq!(
                questions(&alerts),
                [EXTRACT, "This archive has 5 files with macOS metadata."],
                "{choice:?}"
            );
            let alert = alerts.lock().unwrap()[1].clone();
            let labels: Vec<_> = alert
                .actions
                .iter()
                .map(|it| it.label.to_string())
                .collect();
            let offered: Vec<_> = choices().into_iter().map(mac_metadata_name).collect();
            assert_eq!(labels, offered);
            assert_eq!(alert.default_label(), offered[0]);
            assert_eq!(alert.dismiss, Dismiss::Cancel);
            assert!(alert.detail.contains("Finder tags"), "{}", alert.detail);

            let finished = report(&workspace);
            assert_eq!(finished.status, ExtractionStatus::Completed, "{choice:?}");
            assert!(finished.warnings.is_empty(), "{:?}", finished.warnings);
            let kept = walk_names(&out)
                .iter()
                .filter(|name| name.rsplit('/').next().unwrap().starts_with("._"))
                .count();
            assert_eq!(kept > 0, choice == AppleDoubleChoice::Keep, "{choice:?}");
            // The answer is not saved.
            assert_eq!(workspace.apple_double_policy, AppleDoublePolicy::Ask);
        }
    }
}

/// The job goes on after the question from what it decoded, and does not
/// read the archive again.
#[test]
fn a_solid_archive_goes_on_from_the_question_in_the_same_job() {
    let context = egui::Context::default();
    let mut fixture = Fixture::new(b"unused.txt");
    let member = finder_member();
    let (big, out) = solid_rar_with(&mut fixture, &member);
    let keep = choices()
        .iter()
        .position(|it| *it == AppleDoubleChoice::Keep);
    let (mut workspace, alerts) = asking(
        &fixture,
        &[
            NativeAlertAnswer::Action(0),
            NativeAlertAnswer::Action(keep.unwrap()),
        ],
    );
    start(&mut workspace, &out, ExtractionScope::All);
    let job = workspace
        .extraction
        .job
        .expect("the job waits for the answer");
    assert_eq!(names(&out.join("Notes")), ["a.txt"]);
    workspace.service_native_picker(&NoNativeParent, &context);
    until_held(&mut workspace);
    assert_eq!(
        questions(&alerts),
        [EXTRACT, "This archive has 1 file with macOS metadata."]
    );

    // The older file is in the way: the same job asks about it next.
    assert_eq!(conflicts(&mut workspace).rows.len(), 1);
    conflicts(&mut workspace).apply_to_all(ConflictChoice::Replace);
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    assert_eq!(workspace.extraction.job, Some(job));
    finish_job(&mut workspace);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    assert_eq!(fs::read(out.join("Notes/a.txt")).unwrap(), big);
    assert_eq!(
        fs::read(out.join("__MACOSX/Notes/._a.txt")).unwrap(),
        member
    );
}

/// Without a decoder to hold, the list of items that exist comes from a job
/// of its own, and so does the extraction after it. Neither asks again.
#[test]
fn the_jobs_after_the_question_keep_its_answer() {
    let fixture = finder_zip();
    let out = folder(&fixture);
    fs::create_dir(out.join("Notes")).unwrap();
    fs::write(out.join("Notes/a.txt"), b"old").unwrap();
    let context = egui::Context::default();
    let keep = choices()
        .iter()
        .position(|it| *it == AppleDoubleChoice::Keep);
    let (mut workspace, alerts) = asking(
        &fixture,
        &[
            NativeAlertAnswer::Action(0),
            NativeAlertAnswer::Action(keep.unwrap()),
        ],
    );
    start(&mut workspace, &out, ExtractionScope::All);
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert!(workspace.extraction.recheck, "{}", workspace.status);
    frame(&mut workspace);
    finish_job(&mut workspace);
    conflicts(&mut workspace).apply_to_all(ConflictChoice::Replace);
    workspace.apply_conflict_step(ConflictStep::Extract, &context);
    finish_job(&mut workspace);
    assert_eq!(report(&workspace).replaced.len(), 1);
    assert!(out.join("__MACOSX/Notes/._a.txt").is_file());
    assert_eq!(questions(&alerts).len(), 2);
}

#[test]
fn cancel_at_the_question_writes_nothing_and_the_next_extraction_asks_again() {
    let fixture = finder_zip();
    let out = folder(&fixture);
    let context = egui::Context::default();
    let (mut workspace, alerts) = asking(
        &fixture,
        &[
            NativeAlertAnswer::Action(0),
            NativeAlertAnswer::Cancel,
            NativeAlertAnswer::Action(0),
            NativeAlertAnswer::Cancel,
        ],
    );
    for asked in [2, 4] {
        start(&mut workspace, &out, ExtractionScope::All);
        workspace.service_native_picker(&NoNativeParent, &context);
        finish_job(&mut workspace);
        assert_eq!(questions(&alerts).len(), asked);
        assert_eq!(names(&out), Vec::<String>::new());
        assert!(workspace.extraction.held.is_none());
        assert!(workspace.workspace_idle());
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        // The options are there again, as after Cancel in any review.
        assert!(workspace.extraction.open);
        assert!(matches!(
            workspace.extraction.state,
            ExtractionState::Editing
        ));
    }
}

/// Closing the window while the question waits ends the job.
#[test]
fn the_window_closes_once_the_job_that_asked_has_ended() {
    let fixture = finder_zip();
    let out = folder(&fixture);
    let (mut workspace, _) = asking(&fixture, &[NativeAlertAnswer::Action(0)]);
    start(&mut workspace, &out, ExtractionScope::All);
    let job = workspace.extraction.job.unwrap().0;
    workspace.stop_operation(job);
    finish_job(&mut workspace);
    assert!(workspace.operations.is_idle());
    assert!(!workspace.hold_window_close());
    assert_eq!(names(&out), Vec::<String>::new());
}

/// Nothing is asked about a selection without such files, and an archive
/// without any is not read for them.
#[test]
fn a_selection_without_macos_metadata_starts_at_once() {
    let plain = archive(&[
        (b"Notes/a.txt", b"alpha"),
        (b"Notes/._b.txt", b"no metadata"),
    ]);
    let out = folder(&plain);
    let (mut workspace, alerts) = asking(&plain, &[NativeAlertAnswer::Action(0)]);
    start(&mut workspace, &out, ExtractionScope::All);
    finish_job(&mut workspace);
    assert_eq!(report(&workspace).files_written, 2);
    assert_eq!(questions(&alerts), [EXTRACT]);

    let fixture = finder_zip();
    let out = folder(&fixture);
    let (mut workspace, alerts) = asking(&fixture, &[NativeAlertAnswer::Action(0)]);
    let id = |workspace: &ArchiveWorkspace, name: &str| {
        let document = workspace.document.as_ref().unwrap();
        let mut entries = document.snapshot.entries.iter();
        entries.find(|it| it.name.display == name).unwrap().id
    };
    let selected = id(&workspace, "Notes/a.txt");
    workspace.selected_entries.insert(selected);
    start(&mut workspace, &out, ExtractionScope::Selected);
    finish_job(&mut workspace);
    assert_eq!(report(&workspace).files_written, 1);
    assert_eq!(questions(&alerts), [EXTRACT]);

    // With a `._` file in the selection the question counts that one.
    let (mut workspace, alerts) = asking(
        &fixture,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Cancel],
    );
    for name in ["Notes/b.txt", "__MACOSX/Notes/._b.txt"] {
        let selected = id(&workspace, name);
        workspace.selected_entries.insert(selected);
    }
    start(&mut workspace, &out, ExtractionScope::Selected);
    workspace.service_native_picker(&NoNativeParent, &egui::Context::default());
    finish_job(&mut workspace);
    assert_eq!(
        questions(&alerts),
        [EXTRACT, "The selection has 1 file with macOS metadata."]
    );
}

/// Review Metadata… shows what the answer does, and its Extract does not
/// ask again.
#[test]
fn the_metadata_review_comes_after_the_question() {
    let fixture = finder_zip();
    let out = folder(&fixture);
    let context = egui::Context::default();
    let keep = choices()
        .iter()
        .position(|it| *it == AppleDoubleChoice::Keep);
    let (mut workspace, alerts) = asking(
        &fixture,
        &[
            NativeAlertAnswer::Action(1),
            NativeAlertAnswer::Action(keep.unwrap()),
            NativeAlertAnswer::Action(0),
            NativeAlertAnswer::Cancel,
        ],
    );
    start(&mut workspace, &out, ExtractionScope::All);
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    let asked = questions(&alerts);
    assert_eq!(asked[1], "This archive has 5 files with macOS metadata.");
    assert_eq!(asked[2], "Review Extraction Metadata");
    assert_eq!(asked.len(), 3);
    let review = alerts.lock().unwrap()[2].detail.clone();
    assert!(review.contains("kept as ._ files"), "{review}");
    let line = format!(
        "macOS metadata in ._ files: {}, as you chose for this extraction.",
        mac_metadata_name(AppleDoubleChoice::Keep)
    );
    assert!(review.contains(&line), "{review}");
    assert!(out.join("__MACOSX/Notes/._a.txt").is_file());
    assert!(report(&workspace).metadata.is_some());
}

/// The first review says that ArcForge asks, and where that is chosen.
#[test]
fn the_review_before_the_extraction_names_the_setting() {
    let fixture = finder_zip();
    let out = folder(&fixture);
    let (mut workspace, alerts) = asking(&fixture, &[NativeAlertAnswer::Cancel]);
    start(&mut workspace, &out, ExtractionScope::All);
    let detail = alerts.lock().unwrap()[0].detail.clone();
    let line = format!(
        "macOS metadata in ._ files: Ask. Change it with {}",
        crate::preferences::mac_metadata_command()
    );
    assert!(detail.contains(&line), "{detail}");
}

/// Where the question cannot be shown, the extraction takes the default of
/// the system and its report says so.
#[test]
fn without_a_dialog_the_default_is_used_and_reported() {
    let fixture = finder_zip();
    let out = folder(&fixture);
    let context = egui::Context::default();
    let (mut workspace, _) = asking(
        &fixture,
        &[
            NativeAlertAnswer::Action(0),
            NativeAlertAnswer::Unavailable("no display".into()),
            NativeAlertAnswer::Cancel,
        ],
    );
    start(&mut workspace, &out, ExtractionScope::All);
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert_eq!(report(&workspace).warnings, [could_not_ask()]);
    assert_eq!(workspace.error, Some(could_not_ask()));
    assert!(!out.join("__MACOSX").exists());
}

/// A choice in the settings or in a preset is not asked about, and a preset
/// can ask where the settings do not.
#[test]
fn a_preset_decides_whether_an_extraction_asks() {
    use arcforge_core::archive::preset::{DestinationPolicy, ExtractPreset, Preset};

    let skip = AppleDoublePolicy::Always(AppleDoubleChoice::Skip);
    for (settings_have, preset_has, asks) in [
        (AppleDoublePolicy::Ask, Some(skip), false),
        (skip, Some(AppleDoublePolicy::Ask), true),
        (skip, None, false),
        (AppleDoublePolicy::Ask, None, true),
    ] {
        let fixture = finder_zip();
        let out = folder(&fixture);
        let mut settings = Settings::default();
        settings.set_apple_double(settings_have);
        let preset = Preset::Extract(ExtractPreset {
            destination: Some(DestinationPolicy::Folder(out.clone())),
            placement: Some(Placement::ExistingDirectory),
            preserve_metadata: Some(false),
            apple_double: preset_has,
            ..ExtractPreset::default()
        });
        let mut presets = settings.presets();
        presets.add("Unpack", preset).unwrap();
        settings.set_presets(&presets);
        let file = fixture.directory.join("settings.json");
        settings.save(&file).unwrap();
        let context = egui::Context::default();
        let (mut workspace, alerts) = asking(&fixture, &[NativeAlertAnswer::Action(0)]);
        workspace.load_settings(file, &context);
        assert_eq!(workspace.apple_double_policy, settings_have);
        workspace.dispatch_command(
            WorkspaceCommand::ExtractWith(PresetChoice::Listed(0)),
            &context,
        );
        workspace.start_extraction(&context);
        until_held(&mut workspace);
        let case = format!("{settings_have:?} {preset_has:?}");
        assert_eq!(workspace.extraction.held.is_some(), asks, "{case}");
        if asks {
            workspace.service_native_picker(&NoNativeParent, &context);
            finish_job(&mut workspace);
        }
        assert_eq!(questions(&alerts).len(), usize::from(asks), "{case}");
        assert_eq!(report(&workspace).files_written, 3, "{case}");
    }
}

/// An extraction in the background keeps its question for Activity. The
/// window may show another archive by then, so the question names its own.
#[test]
fn a_background_extraction_asks_from_activity_and_names_its_archive() {
    use arcforge_core::jobs::JobState;

    let fixture = finder_zip();
    let out = folder(&fixture);
    let context = egui::Context::default();
    let (mut workspace, alerts) = asking(
        &fixture,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(0)],
    );
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    workspace.start_extraction(&context);
    workspace.service_native_picker(&NoNativeParent, &context);
    let id = workspace.extraction.job.expect("the job runs").0;
    assert!(workspace.detach_extraction(), "{:?}", workspace.error);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !workspace.operations.has_extraction_question(id) {
        workspace.poll();
        assert!(std::time::Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(questions(&alerts), [EXTRACT]);
    assert_eq!(names(&out), Vec::<String>::new());
    assert_eq!(
        workspace.operations.state(id),
        Some(JobState::WaitingForInput)
    );

    workspace.review_background_extraction(id, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(
        questions(&alerts)[1],
        "“fixture.zip” has 5 files with macOS metadata."
    );
    assert!(!workspace.extraction.open, "it goes on in the background");
    finish_job(&mut workspace);
    assert!(workspace.operations.is_idle());
    assert!(!walk_names(&out).is_empty());
}

/// Settings and a preset offer Ask beside the choices of the system.
#[test]
fn settings_and_presets_offer_to_ask() {
    let names: Vec<_> = AppleDoublePolicy::AVAILABLE
        .iter()
        .map(|policy| crate::preferences::mac_metadata_policy_name(*policy))
        .collect();
    let expected: &[&str] = if cfg!(target_os = "macos") {
        &["Ask", "Apply to Files", "Keep as ._ Files", "Leave Out"]
    } else {
        &["Ask", "Keep as ._ Files", "Leave Out"]
    };
    let expected: Vec<_> = expected.iter().map(|name| platform_case(name)).collect();
    assert_eq!(names, expected);
}

/// A folder with an item and its member, in a ZIP.
fn folder_with_metadata() -> Fixture {
    archive(&[
        (b"Notes/", b""),
        (b"Notes/a.txt", b"alpha"),
        (b"Notes/._a.txt", &finder_member()),
    ])
}

/// What an extraction that could not ask says.
pub(in crate::tests) fn could_not_ask() -> String {
    let done = if cfg!(target_os = "macos") {
        "applied to the files"
    } else {
        "left out"
    };
    format!(
        "ArcForge could not ask what to do with the macOS metadata. It was {done}, the default on this system."
    )
}

/// A drag that has begun cannot wait for an answer. It says so when the
/// settings are Ask, and says nothing under a choice of the user.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[test]
fn a_drag_takes_the_default_and_says_that_it_could_not_ask() {
    use crate::tests::temporary_copies::{script_alerts, workspace_for};

    for policy in [AppleDoublePolicy::Ask, AppleDoublePolicy::default()] {
        let fixture = folder_with_metadata();
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        workspace.apple_double_policy = policy;
        let asked = script_alerts(&mut workspace, &[]);
        workspace.set_native_archive_drag_attached(true);
        let row = row_key(workspace.document.as_ref().unwrap(), workspace.rows[0]);
        let payload = workspace.drag_payload(&row, 0).unwrap();
        egui::DragAndDrop::set_payload(&context, payload);
        #[cfg(target_os = "macos")]
        let output = {
            let (requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
            workspace.native_archive_drag_started(work, &context);
            (requests[0].claimed)();
            ended(true);
            let output = fixture.directory.join("Notes");
            (requests[0].write)(&output, false).unwrap();
            output
        };
        #[cfg(windows)]
        let output = {
            let (request, work) = workspace.prepare_windows_archive_drag(&context).unwrap();
            workspace.native_archive_drag_started(work, &context);
            let copies = (request.open)(false).unwrap();
            let output = copies.paths()[0].clone();
            copies.hand_off().unwrap();
            (request.complete)(Ok(crate::DropOutcome::Copied));
            output
        };
        #[cfg(target_os = "linux")]
        let output = {
            let (request, work) = workspace.prepare_linux_archive_drag(&context).unwrap();
            workspace.native_archive_drag_started(work, &context);
            let copies = ((request.plan)().unwrap().write)().unwrap().unwrap();
            let output = copies.paths()[0].clone();
            copies.hand_off().unwrap();
            (request.complete)(Ok(true));
            output
        };
        workspace.update_archive_drag();
        assert_eq!(names(&output), ["a.txt"], "{policy:?}");
        assert!(asked.lock().unwrap().is_empty());
        let said = (policy == AppleDoublePolicy::Ask).then(could_not_ask);
        assert_eq!(workspace.error, said, "{policy:?}");
    }
}

/// Scenes 170 and 171 of the native captures: Settings with Ask, and the
/// question of an extraction. The setting and the window are as before then.
#[cfg(feature = "native-capture")]
#[test]
fn the_scenes_show_the_setting_and_the_question() {
    use crate::native_capture::{ReadyScene, Scene};
    use std::sync::atomic::AtomicBool;
    use std::task::Poll;
    use std::time::{Duration, Instant};

    let context = egui::Context::default();
    let fixture = finder_zip();
    let storage = fixture.directory.join("Storage scene fixtures");
    let output = storage.join("Extracted Notes");
    fs::create_dir_all(&output).unwrap();
    fs::copy(&fixture.path, storage.join("Notes from Finder.zip")).unwrap();
    let saved = fixture.directory.join("saved.zip");
    let mut workspace = opened_workspace(&fixture, &context);
    let canceled = Arc::new(AtomicBool::new(false));
    let answer = canceled.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        let answer = answer.clone();
        Box::pin(std::future::poll_fn(move |_| {
            if answer.load(Ordering::Relaxed) {
                Poll::Ready(NativeAlertAnswer::Cancel)
            } else {
                Poll::Pending
            }
        }))
    }));
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut pass = 0;
    let mut frame = |workspace: &mut ArchiveWorkspace| {
        pass += 1;
        let size = egui::vec2(1280.0, 800.0);
        native_workspace_frame(&context, workspace, size, pass, vec![]);
        until_held(workspace);
        workspace.service_native_picker(&NoNativeParent, &context);
        assert!(Instant::now() < deadline, "{}", workspace.status);
    };
    let setting = loop {
        frame(&mut workspace);
        if let Some(ready) = workspace
            .prepare_metadata_setting_capture(&context)
            .unwrap()
        {
            break ready;
        }
    };
    let ReadyScene::MetadataSetting(setting) = setting else {
        panic!("scene 170 shows the setting: {setting:?}");
    };
    assert!(setting.title.contains("Settings"), "{}", setting.title);
    assert_eq!(setting.label, "macOS metadata in archives");
    assert_eq!(setting.selected, "Ask");
    assert_eq!(setting.options.len(), AppleDoublePolicy::AVAILABLE.len());

    let question = loop {
        frame(&mut workspace);
        let ready = workspace.prepare_metadata_question_capture(&context, &saved);
        if let Some(ready) = ready.unwrap() {
            break ready;
        }
    };
    let ReadyScene::MetadataQuestion { alert, .. } = question else {
        panic!("scene 171 shows the question: {question:?}");
    };
    assert_eq!(
        alert.question,
        "This archive has 5 files with macOS metadata."
    );
    assert_eq!(alert.default_button, mac_metadata_name(choices()[0]));

    canceled.store(true, Ordering::Relaxed);
    loop {
        frame(&mut workspace);
        finish_job(&mut workspace);
        if workspace.capture_metadata_question_closed(Scene::ConversionReview, &context) {
            break;
        }
    }
    assert_eq!(workspace.apple_double_policy, AppleDoublePolicy::default());
    assert!(!workspace.extraction.open);
    assert!(workspace.workspace_idle());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(names(&output), Vec::<String>::new());
}
