//! The actions after an archive operation as the window runs them (#64).
//! Nothing here reaches the Trash, the file manager or the notifications of
//! this computer.

use std::sync::Mutex;
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};

use arcforge_core::activity::{ActivityEntry, ActivityKind, ActivityOutcome};
use arcforge_core::archive::post_action::{
    ArchivedInputs, HostFeature, Notice, PostActionHost, PostActionOperation, PostActionPlan,
    PostActions, PreparedPostActions, ProgramAction, ProgramArgument, SourceAction, TRASH, Trashed,
    WrittenArchive,
};
use arcforge_core::archive::rar::RarWriteOptions;
use arcforge_core::archive::{
    ArchivePassword, CreateFormat, CreateOptions, ExtractionLimits, ExtractionSelection,
    InputLimits, NewArchiveEncryption, StreamLimits, create_archive_encrypted,
    extract_archive_with, plan_new_archive_inputs,
};

use super::*;
use crate::{Desktop, SharedPostActionHost, TrashFile};

#[derive(Default)]
pub(super) struct Asked {
    pub(super) trashed: Vec<PathBuf>,
    pub(super) revealed: Vec<PathBuf>,
    pub(super) notices: Vec<Notice>,
}

/// A desktop whose Trash is a folder of the test.
pub(super) struct FakeDesktop {
    trash: PathBuf,
    pub(super) asked: Mutex<Asked>,
    /// How many times the file manager does not answer.
    refusals: AtomicU32,
    /// The next item waits here before the Trash refuses it.
    refuses: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl FakeDesktop {
    fn new(folder: &Path) -> Arc<Self> {
        let trash = folder.join("fake trash");
        fs::create_dir(&trash).unwrap();
        Arc::new(Self {
            trash,
            asked: Mutex::default(),
            refusals: AtomicU32::new(0),
            refuses: Mutex::default(),
        })
    }
}

struct Host(Arc<FakeDesktop>);

impl PostActionHost for Host {
    fn unavailable(&self, _: HostFeature) -> Option<String> {
        None
    }

    fn reveal(&self, paths: &[PathBuf]) -> Result<(), String> {
        let refusals = &self.0.refusals;
        if refusals.load(Ordering::Relaxed) != 0 {
            refusals.fetch_sub(1, Ordering::Relaxed);
            return Err("the file manager did not answer.".into());
        }
        let mut asked = self.0.asked.lock().unwrap();
        asked.revealed.extend_from_slice(paths);
        Ok(())
    }

    fn notify(&self, notice: &Notice, _: &CancellationToken) -> Result<(), String> {
        self.0.asked.lock().unwrap().notices.push(notice.clone());
        Ok(())
    }

    fn trash(&self, path: &Path) -> Result<Trashed, String> {
        self.0.asked.lock().unwrap().trashed.push(path.to_owned());
        if let Some(answer) = self.0.refuses.lock().unwrap().take() {
            let _ = answer.recv();
            return Err("the Trash cannot be opened".into());
        }
        fs::rename(path, self.0.trash.join(path.file_name().unwrap()))
            .map_err(|error| error.to_string())?;
        Ok(Trashed::default())
    }
}

/// What the window gets from the application.
struct Shell(Arc<FakeDesktop>);

impl Desktop for Shell {
    fn reveal(&self, _: &Path) -> Result<(), String> {
        unreachable!("the actions have their own way to the file manager")
    }

    fn system(&self) -> String {
        "TestOS".into()
    }

    fn trash(&self, _: Option<raw_window_handle::RawWindowHandle>) -> TrashFile {
        unreachable!("the Trash of the Move menu can ask the user")
    }

    fn post_actions(&self) -> Option<SharedPostActionHost> {
        Some(Arc::new(Host(self.0.clone())))
    }
}

/// Give `workspace` a desktop whose Trash is in `folder`.
pub(super) fn desktop(workspace: &mut ArchiveWorkspace, folder: &Path) -> Arc<FakeDesktop> {
    let desktop = FakeDesktop::new(folder);
    workspace.set_desktop(Arc::new(Shell(desktop.clone())));
    desktop
}

/// Answer each alert with the next of `answers`, and Cancel after them.
fn answering(
    workspace: &mut ArchiveWorkspace,
    answers: Vec<NativeAlertAnswer>,
) -> Arc<Mutex<Vec<NativeAlert>>> {
    let alerts = Arc::new(Mutex::new(Vec::new()));
    let record = alerts.clone();
    let mut answers = answers.into_iter();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        record.lock().unwrap().push(alert);
        Box::pin(std::future::ready(
            answers.next().unwrap_or(NativeAlertAnswer::Cancel),
        ))
    }));
    alerts
}

fn limits() -> StreamLimits {
    StreamLimits::user_started()
}

/// The actions after the window's archive was extracted to `out`.
fn extracted(
    workspace: &ArchiveWorkspace,
    fixture: &Fixture,
    plan: &PostActionPlan,
    selection: &ExtractionSelection,
) -> PostActions {
    let snapshot = &workspace.document.as_ref().unwrap().source;
    let destination = fixture.directory.join("out");
    let host = workspace.post_action_host().unwrap();
    let prepared =
        PreparedPostActions::for_extraction(plan, snapshot, &destination, &*host).unwrap();
    let report = extract_archive_with(
        snapshot,
        selection,
        &destination,
        &Default::default(),
        &ExtractionLimits {
            stream: limits(),
            ..Default::default()
        },
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    prepared.after_extraction(snapshot, &report)
}

/// The actions after `letter.txt` and `notes.txt` went into a new archive.
fn created(
    workspace: &ArchiveWorkspace,
    fixture: &Fixture,
    plan: &PostActionPlan,
    password: Option<&str>,
) -> PostActions {
    let sources = ["letter.txt", "notes.txt"].map(|name| {
        let path = fixture.directory.join(name);
        fs::write(&path, format!("the text of {name}")).unwrap();
        path
    });
    let archive = fixture.directory.join("new.rar");
    let host = workspace.post_action_host().unwrap();
    let prepared = PreparedPostActions::for_inputs(
        plan,
        PostActionOperation::Create,
        &sources,
        std::slice::from_ref(&archive),
        &archive,
        &*host,
    )
    .unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(&sources, &InputLimits::from(&limits()), &cancel).unwrap();
    let options = CreateOptions {
        format: CreateFormat::Rar(RarWriteOptions::default()),
        ..CreateOptions::default()
    };
    let encryption = password.map(|password| NewArchiveEncryption {
        password: ArchivePassword::new(password.to_owned()).unwrap(),
        encrypt_names: true,
    });
    let created = create_archive_encrypted(
        &inputs,
        &archive,
        &options,
        encryption.as_ref(),
        &limits(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    prepared.after_writing(vec![WrittenArchive::new(
        created.snapshot,
        ArchivedInputs::new(inputs.preview()).unwrap(),
    )])
}

fn trash() -> PostActionPlan {
    PostActionPlan {
        sources: SourceAction::Trash,
        ..PostActionPlan::default()
    }
}

/// A program that runs for an hour.
fn long_program() -> ProgramAction {
    let (program, arguments) = if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap();
        (
            PathBuf::from(root).join("System32").join("ping.exe"),
            ["-n", "3600", "127.0.0.1"].as_slice(),
        )
    } else {
        ("/bin/sleep".into(), ["3600"].as_slice())
    };
    ProgramAction {
        program,
        arguments: arguments
            .iter()
            .map(|text| ProgramArgument::parse(text).unwrap())
            .collect(),
        time_limit_seconds: 7200,
    }
}

/// Give the window frames until no action runs and no alert waits.
pub(super) fn finish(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        workspace.poll_post_actions(context);
        workspace.service_native_picker(&NoNativeParent, context);
        if !workspace.post_actions.can_stop()
            && !workspace.hold_for_post_actions()
            && !workspace.post_actions.alert_on_screen()
        {
            break;
        }
        assert!(Instant::now() < deadline, "the actions did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
    finish_job(workspace);
}

/// Wait for the first program of the plan to run.
fn wait_for_program(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !workspace.post_actions.progress_text().contains("running") {
        workspace.poll_post_actions(context);
        assert!(Instant::now() < deadline, "the program did not start");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn logged(workspace: &ArchiveWorkspace) -> Vec<Arc<ActivityEntry>> {
    let entries = workspace.activity.entries().iter();
    entries.map(|(_, entry)| entry.clone()).collect()
}

/// eframe runs only the logic pass for a minimized window. A notification
/// after an archive made in the background must not wait until the window
/// is shown again (#785).
#[test]
fn the_actions_start_and_finish_while_the_window_is_minimized() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let desktop = desktop(&mut workspace, &fixture.directory);
    let plan = PostActionPlan {
        notify: true,
        ..PostActionPlan::default()
    };
    let actions = created(&workspace, &fixture, &plan, None);
    workspace.hold_background_actions(Some(actions), false);

    workspace.poll_background(&context);
    assert!(workspace.actions_ready.is_empty(), "the actions wait");
    let deadline = Instant::now() + Duration::from_secs(60);
    while workspace.post_actions.can_stop() {
        workspace.poll_background(&context);
        assert!(Instant::now() < deadline, "no completion while minimized");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(desktop.asked.lock().unwrap().notices.len(), 1);
    let entries = logged(&workspace);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, ActivityKind::PostActions);
    assert_eq!(entries[0].outcome, ActivityOutcome::Completed);
    workspace.poll_background(&context);
    assert_eq!(logged(&workspace).len(), 1);
}

#[test]
fn a_minimized_window_forgets_the_archive_moved_to_the_trash() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let desktop = desktop(&mut workspace, &fixture.directory);
    let actions = extracted(&workspace, &fixture, &trash(), &ExtractionSelection::All);
    workspace.hold_background_actions(Some(actions), false);
    let deadline = Instant::now() + Duration::from_secs(60);
    while workspace.document.is_some() {
        workspace.poll_background(&context);
        assert!(Instant::now() < deadline, "still showing the old archive");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        desktop.asked.lock().unwrap().trashed,
        std::slice::from_ref(&fixture.path)
    );
    assert!(!workspace.recent_archives.contains(&fixture.path));
    assert_eq!(logged(&workspace).len(), 1);
}

#[test]
fn without_a_desktop_there_is_no_host_and_no_plan_passes() {
    assert!(ArchiveWorkspace::default().post_action_host().is_none());
}

#[test]
#[cfg(target_os = "macos")]
fn macos_automatic_finder_reveal_checks_the_output_again_before_retrying() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let desktop = desktop(&mut workspace, &fixture.directory);
    let target = fixture.directory.join("out");
    workspace.set_native_extraction_form_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    let serial = workspace.native_extraction_form().unwrap().serial;
    use ExtractionFormAction as A;
    for action in [
        A::Options(true),
        A::NewFolder(true),
        A::FolderName("out".into()),
        A::EditAfter,
        A::RevealAfter(true),
        A::ApplyAfter,
        A::Options(false),
        A::Continue,
    ] {
        workspace.answer_native_extraction_form(serial, action, &context);
    }
    finish_job(&mut workspace);
    let mut actions = workspace.actions_ready.pop().unwrap();
    let host = workspace.post_action_host().unwrap();
    desktop.refusals.store(1, Ordering::Relaxed);
    actions.run(&*host, &CancellationToken::new(), &mut |_| {});
    assert!(!actions.retryable().is_empty());
    let file = target.join("entry.txt");
    fs::rename(&file, target.join("moved.txt")).unwrap();
    fs::write(&file, b"Another file").unwrap();
    let step = actions.retryable()[0];
    actions.retry(step, &*host, &CancellationToken::new(), &mut |_| {});
    assert!(actions.retryable().is_empty());
    let asked = desktop.asked.lock().unwrap();
    assert_eq!(asked.revealed, [target]);
    assert_eq!(fs::read(file).unwrap(), b"Another file");
}

#[test]
fn an_extracted_archive_goes_to_the_trash_and_leaves_the_window() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let desktop = desktop(&mut workspace, &fixture.directory);
    let alerts = answering(&mut workspace, Vec::new());
    let plan = PostActionPlan {
        reveal: true,
        notify: true,
        ..trash()
    };
    let actions = extracted(&workspace, &fixture, &plan, &ExtractionSelection::All);
    workspace.run_post_actions(actions, &context);
    assert!(workspace.toolbar_state().can_cancel);
    finish(&mut workspace, &context);

    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(alerts.lock().unwrap().is_empty());
    let asked = desktop.asked.lock().unwrap();
    assert_eq!(asked.trashed, std::slice::from_ref(&fixture.path));
    assert_eq!(asked.revealed, [fixture.directory.join("out")]);
    assert_eq!(asked.notices.len(), 1);
    assert!(workspace.document.is_none());
    assert!(!workspace.recent_archives.contains(&fixture.path));
    let expected = format!(
        "Extracted “fixture.zip”, then moved it to {TRASH}, showed the result in {} and showed a notification.",
        arcforge_core::archive::post_action::FILE_MANAGER
    );
    assert_eq!(workspace.status, expected);
    let log = logged(&workspace);
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].kind, ActivityKind::PostActions);
    assert_eq!(log[0].outcome, ActivityOutcome::Completed);
    assert_eq!(log[0].summary, expected);
    assert!(log[0].report.contains("is in"), "{}", log[0].report);
    assert!(!workspace.toolbar_state().can_cancel);
}

#[test]
fn the_window_follows_an_archive_that_moved_to_a_folder() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    desktop(&mut workspace, &fixture.directory);
    let folder = fixture.directory.join("Done");
    fs::create_dir(&folder).unwrap();
    let plan = PostActionPlan {
        sources: SourceAction::Move {
            folder: folder.clone(),
        },
        ..PostActionPlan::default()
    };
    let actions = extracted(&workspace, &fixture, &plan, &ExtractionSelection::All);
    workspace.run_post_actions(actions, &context);
    finish(&mut workspace, &context);

    let moved = folder.join("fixture.zip");
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let shown = workspace.document.as_ref().unwrap().snapshot.path();
    assert_eq!(shown, moved);
    assert_eq!(workspace.recent_archives, [moved]);
    assert_eq!(
        workspace.status,
        "Extracted “fixture.zip”, then moved it to “Done”."
    );
}

/// A disconnected volume can leave another folder under its mount point.
/// Only putting the original folder back authorizes the move on retry.
#[cfg(target_os = "macos")]
#[test]
fn macos_a_disconnected_archive_folder_keeps_the_extracted_files_and_only_retries_the_move() {
    use std::os::unix::fs::MetadataExt;
    for (retry, edit) in [(false, false), (true, false), (true, true)] {
        let fixture = Fixture::new(b"entry.txt");
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        let desktop = desktop(&mut workspace, &fixture.directory);
        let folder = fixture.directory.join("Archive");
        let offline = fixture.directory.join("Offline");
        fs::create_dir(&folder).unwrap();
        let plan = PostActionPlan {
            sources: SourceAction::Move {
                folder: folder.clone(),
            },
            notify: true,
            ..PostActionPlan::default()
        };
        let original = fs::read(&fixture.path).unwrap();
        let actions = extracted(&workspace, &fixture, &plan, &ExtractionSelection::All);
        let output = fixture.directory.join("out/entry.txt");
        assert_eq!(fs::read(&output).unwrap(), b"Fixture preview\n");
        let before = fs::metadata(&output).unwrap();
        fs::rename(&folder, &offline).unwrap();
        fs::create_dir(&folder).unwrap();
        let alerts = Arc::new(Mutex::new(Vec::new()));
        let seen = alerts.clone();
        let mounted = folder.clone();
        let edited = output.clone();
        workspace.set_native_alerts(Box::new(move |alert, _| {
            let mut seen = seen.lock().unwrap();
            seen.push(alert);
            if seen.len() > 1 {
                // A changed output must block the source move, even after
                // the original archive folder has returned.
                assert!(retry && edit && seen.len() == 2, "{seen:?}");
                return Box::pin(std::future::ready(NativeAlertAnswer::Cancel));
            }
            assert!(fs::read_dir(&mounted).unwrap().next().is_none());
            if edit {
                fs::write(&edited, b"edited").unwrap();
            }
            let answer = if retry {
                fs::remove_dir(&mounted).unwrap();
                fs::rename(&offline, &mounted).unwrap();
                NativeAlertAnswer::Action(0)
            } else {
                NativeAlertAnswer::Cancel
            };
            Box::pin(std::future::ready(answer))
        }));
        workspace.run_post_actions(actions, &context);
        finish(&mut workspace, &context);
        let alerts = alerts.lock().unwrap();
        assert_eq!(alerts.len(), 1 + usize::from(edit));
        if edit {
            assert!(
                alerts[1].detail.contains("entry.txt"),
                "{}",
                alerts[1].detail
            );
            assert!(alerts[1].detail.contains("changed"), "{}", alerts[1].detail);
        }
        let alert = &alerts[0];
        assert!(
            alert.question.starts_with("Extracted “fixture.zip”"),
            "{alert:?}"
        );
        assert!(alert.detail.contains("Archive"), "{}", alert.detail);
        assert_eq!(alert.actions.len(), 1);
        assert_eq!(alert.actions[0].label, "Try Again");
        let history = logged(&workspace);
        assert_eq!(history.len(), 1 + usize::from(retry));
        assert_eq!(history[0].kind, ActivityKind::PostActions);
        assert_eq!(history[0].outcome, ActivityOutcome::Failed);
        assert_eq!(history[0].source.as_ref(), Some(&fixture.path));
        assert!(history[0].report.contains("Archive"));
        let moved = folder.join("fixture.zip");
        let should_move = retry && !edit;
        assert_eq!(moved.exists(), should_move);
        assert_ne!(fixture.path.exists(), should_move);
        if should_move {
            assert_eq!(history[1].outcome, ActivityOutcome::Completed);
            assert_eq!(fs::read(moved).unwrap(), original);
        } else {
            assert_eq!(fs::read(&fixture.path).unwrap(), original);
        }
        if edit {
            assert_eq!(history[1].outcome, ActivityOutcome::Failed);
            assert_eq!(fs::read(&output).unwrap(), b"edited");
        } else {
            assert_eq!(fs::read(&output).unwrap(), b"Fixture preview\n");
            assert_eq!(
                fs::metadata(&output).unwrap().modified().unwrap(),
                before.modified().unwrap()
            );
        }
        assert_eq!(fs::metadata(output).unwrap().ino(), before.ino());
        let asked = desktop.asked.lock().unwrap();
        assert!(asked.trashed.is_empty());
        assert_eq!(asked.notices.len(), 1);
    }
}

/// Closing the archive in the window would lose what the user did meanwhile.
#[test]
fn changes_made_while_the_archive_moved_stay_in_the_window() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    desktop(&mut workspace, &fixture.directory);
    let actions = extracted(&workspace, &fixture, &trash(), &ExtractionSelection::All);
    workspace.run_post_actions(actions, &context);
    finish(&mut workspace, &context);

    assert!(!fixture.path.exists());
    assert!(workspace.toolbar_state().dirty);
    assert!(workspace.document.is_some());
    let error = workspace.error.as_deref().unwrap();
    assert!(error.contains("put it back"), "{error}");
    // Reopen without the file asks before it drops them. With the file they
    // can be saved.
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    finish_job(&mut workspace);
    assert!(asked(&workspace).is_some());
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.toolbar_state().dirty);
    fs::rename(
        fixture.directory.join("fake trash").join("fixture.zip"),
        &fixture.path,
    )
    .unwrap();
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().can_save, "{:?}", workspace.error);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.entries.len(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn finder_after_a_batch_requires_the_verified_folder_and_selects_every_part() {
    use crate::preset_use::FollowUp;
    use arcforge_core::archive::{
        BatchOutput, CreateCompression, VolumeKind, VolumeOptions, create_archive_batch,
        plan_create_batch,
    };
    for verified in [false, true] {
        let folder = tempfile::tempdir().unwrap();
        let input = folder.path().join("photo.raw");
        fs::write(&input, [19; 100_000]).unwrap();
        let output = folder.path().join("out");
        fs::create_dir(&output).unwrap();
        let desktop = FakeDesktop::new(folder.path());
        let host = Arc::new(Host(desktop.clone()));
        let order = FollowUp::new(
            PostActionPlan {
                reveal: true,
                ..PostActionPlan::default()
            },
            host.clone(),
            vec![input.clone()],
        );
        let token = CancellationToken::new();
        let plan = plan_create_batch(
            std::slice::from_ref(&input),
            BatchOutput::Zip,
            None,
            &InputLimits::default(),
            &token,
        )
        .unwrap();
        let options = CreateOptions {
            compression: CreateCompression::Stored,
            volumes: Some(VolumeOptions {
                size: 65_536,
                kind: VolumeKind::Native,
            }),
            ..CreateOptions::default()
        };
        let prepared = order.before_each(&plan, &output).unwrap();
        let mut batch =
            create_archive_batch(&plan, &output, &options, &limits(), &token, &mut |_| {}).unwrap();
        assert_eq!(batch.archives[0].volumes.len(), 2);
        if !verified {
            fs::rename(&output, folder.path().join("moved")).unwrap();
            fs::create_dir(&output).unwrap();
            for path in &batch.archives[0].volumes {
                fs::write(path, b"unrelated file").unwrap();
            }
        }
        batch.destination_verified = verified;
        prepared.wrote_each(&batch, &options, None, &token);
        let mut actions = order.take().unwrap();
        actions.run(&*host, &token, &mut |_| {});
        let asked = desktop.asked.lock().unwrap();
        if verified {
            assert_eq!(asked.revealed, batch.archives[0].volumes);
        } else {
            assert!(asked.revealed.is_empty(), "{:?}", asked.revealed);
            assert!(actions.retryable().is_empty());
        }
        assert_eq!(fs::read(input).unwrap(), vec![19; 100_000]);
    }
}

#[test]
fn try_again_repeats_only_what_failed() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let desktop = desktop(&mut workspace, &fixture.directory);
    let alerts = answering(
        &mut workspace,
        vec![NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(0)],
    );
    desktop.refusals.store(2, Ordering::Relaxed);
    let plan = PostActionPlan {
        reveal: true,
        notify: true,
        ..trash()
    };
    let actions = created(&workspace, &fixture, &plan, None);
    workspace.run_post_actions(actions, &context);
    finish(&mut workspace, &context);

    let alerts = alerts.lock().unwrap();
    assert_eq!(alerts.len(), 2);
    assert_eq!(
        alerts[0].question,
        "Created “new.rar”, but one action after it was not done."
    );
    // The reason has its own period already.
    let detail = &alerts[0].detail;
    assert!(detail.contains("did not answer.\n\n"), "{detail}");
    assert_eq!(alerts[0].actions.len(), 1);
    let asked = desktop.asked.lock().unwrap();
    assert_eq!(asked.trashed.len(), 2, "nothing moved twice");
    assert_eq!(asked.notices.len(), 1, "one notification");
    assert_eq!(asked.revealed, [fixture.directory.join("new.rar")]);
    // The window shows another archive, which is no source.
    assert!(workspace.document.is_some());
    assert!(
        workspace
            .status
            .starts_with("Created “new.rar”, then moved 2 items to")
    );
    assert_eq!(
        logged(&workspace)
            .iter()
            .map(|entry| entry.outcome)
            .collect::<Vec<_>>(),
        [
            ActivityOutcome::Failed,
            ActivityOutcome::Failed,
            ActivityOutcome::Completed
        ]
    );
}

#[test]
fn the_alert_names_the_source_that_changed_and_the_log_has_its_path() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let desktop = desktop(&mut workspace, &fixture.directory);
    let alerts = answering(&mut workspace, Vec::new());
    let actions = created(&workspace, &fixture, &trash(), None);
    let letter = fixture.directory.join("letter.txt");
    fs::write(&letter, b"a later version of the letter").unwrap();
    workspace.run_post_actions(actions, &context);
    finish(&mut workspace, &context);

    assert_eq!(fs::read(&letter).unwrap(), b"a later version of the letter");
    assert_eq!(desktop.asked.lock().unwrap().trashed.len(), 1);
    let alerts = alerts.lock().unwrap();
    assert_eq!(alerts.len(), 1);
    let detail = &alerts[0].detail;
    assert!(detail.contains("“letter.txt” was kept: "), "{detail}");
    assert!(detail.contains("1 other item was moved to"), "{detail}");
    let log = logged(&workspace);
    let path = letter.display().to_string();
    assert!(log[0].report.contains(&path), "{}", log[0].report);
    assert_eq!(
        workspace.status,
        "Created “new.rar”, but one action after it was not done."
    );
}

/// Another try cannot extract what was left out.
#[test]
fn a_partial_extraction_offers_no_second_try() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"a.txt", b"a"), (b"b.txt", b"b")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let desktop = desktop(&mut workspace, &fixture.directory);
    let alerts = answering(&mut workspace, Vec::new());
    let id = workspace.document.as_ref().unwrap().source.entries[0].id;
    let selection = ExtractionSelection::ExactEntries(vec![id]);
    let actions = extracted(&workspace, &fixture, &trash(), &selection);
    workspace.run_post_actions(actions, &context);
    finish(&mut workspace, &context);

    assert!(fixture.path.exists());
    assert!(desktop.asked.lock().unwrap().trashed.is_empty());
    let alerts = alerts.lock().unwrap();
    assert!(alerts[0].actions.is_empty(), "{:?}", alerts[0].actions);
    assert!(
        alerts[0]
            .detail
            .contains("“fixture.zip” was kept: “b.txt” was not selected"),
        "{}",
        alerts[0].detail
    );
    assert!(workspace.document.is_some());
}

#[cfg_attr(arcforge_variant = "app-store", ignore = "it runs no programs")]
#[test]
fn the_window_works_while_a_program_runs_and_stop_keeps_the_sources() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let desktop = desktop(&mut workspace, &fixture.directory);
    let alerts = answering(&mut workspace, Vec::new());
    let plan = PostActionPlan {
        programs: vec![long_program()],
        ..trash()
    };
    let actions = created(&workspace, &fixture, &plan, None);
    workspace.run_post_actions(actions, &context);
    wait_for_program(&mut workspace, &context);

    // Opening the new archive does not touch the program.
    assert!(workspace.toolbar_state().can_open);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some());
    assert!(workspace.toolbar_state().can_extract_all);
    assert!(workspace.toolbar_state().can_cancel);
    let running = workspace.post_actions.progress_text();
    assert!(running.starts_with("After “new.rar”: running"), "{running}");

    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(!workspace.toolbar_state().can_cancel);
    let stopping = workspace.post_actions.progress_text();
    assert_eq!(stopping, "Stopping the actions after “new.rar”…");
    let deadline = Instant::now() + Duration::from_secs(60);
    while logged(&workspace).is_empty() {
        workspace.poll_post_actions(&context);
        assert!(Instant::now() < deadline, "the program did not stop");
        std::thread::sleep(Duration::from_millis(2));
    }
    finish(&mut workspace, &context);

    assert!(desktop.asked.lock().unwrap().trashed.is_empty());
    assert!(fixture.directory.join("letter.txt").exists());
    assert!(fixture.directory.join("new.rar").exists());
    assert!(
        alerts.lock().unwrap().is_empty(),
        "the user knows about Stop"
    );
    assert_eq!(
        workspace.status,
        "Created “new.rar”. You stopped the actions after it. What was not moved is where it was."
    );
    assert_eq!(logged(&workspace)[0].outcome, ActivityOutcome::Canceled);
}

/// The Trash refuses one source, and the user stops before the next one. Two
/// reasons, and only one of them is news to the user.
#[test]
fn a_source_that_was_refused_before_a_stop_is_shown() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let desktop = desktop(&mut workspace, &fixture.directory);
    let alerts = answering(&mut workspace, Vec::new());
    let (answer, refuses) = std::sync::mpsc::channel();
    *desktop.refuses.lock().unwrap() = Some(refuses);
    let actions = created(&workspace, &fixture, &trash(), None);
    workspace.run_post_actions(actions, &context);
    let deadline = Instant::now() + Duration::from_secs(60);
    while desktop.asked.lock().unwrap().trashed.is_empty() {
        assert!(Instant::now() < deadline, "nothing reached the Trash");
        std::thread::sleep(Duration::from_millis(2));
    }
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    answer.send(()).unwrap();
    finish(&mut workspace, &context);

    assert_eq!(desktop.asked.lock().unwrap().trashed.len(), 1);
    for name in ["letter.txt", "notes.txt"] {
        assert!(fixture.directory.join(name).exists());
    }
    let expected =
        "Created “new.rar”. You stopped the actions after it. 1 item needs your attention.";
    assert_eq!(workspace.status, expected);
    let alerts = alerts.lock().unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].question, expected);
    let detail = &alerts[0].detail;
    assert!(
        detail.starts_with("“letter.txt” was kept: the Trash cannot be opened."),
        "{detail}"
    );
    assert_eq!(alerts[0].actions.len(), 1, "it can be tried again");
    let log = logged(&workspace);
    assert_eq!(log[0].outcome, ActivityOutcome::Canceled);
    assert_eq!(log[0].summary, expected);
    assert!(
        log[0].report.contains("the Trash cannot be opened"),
        "{}",
        log[0].report
    );
}

#[cfg_attr(arcforge_variant = "app-store", ignore = "it runs no programs")]
#[test]
fn a_window_that_closes_stops_the_actions_and_waits_for_them() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    desktop(&mut workspace, &fixture.directory);
    let plan = PostActionPlan {
        programs: vec![long_program()],
        ..trash()
    };
    let actions = created(&workspace, &fixture, &plan, None);
    workspace.run_post_actions(actions, &context);
    wait_for_program(&mut workspace, &context);

    assert!(workspace.hold_window_close());
    let deadline = Instant::now() + Duration::from_secs(60);
    while workspace.hold_for_post_actions() {
        workspace.poll_post_actions(&context);
        assert!(Instant::now() < deadline, "the program did not stop");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(fixture.directory.join("letter.txt").exists());
    assert_eq!(logged(&workspace)[0].outcome, ActivityOutcome::Canceled);
}

/// At the end of the session nobody asks the window.
#[cfg_attr(arcforge_variant = "app-store", ignore = "it runs no programs")]
#[test]
fn a_window_that_is_gone_leaves_no_program_behind() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    desktop(&mut workspace, &fixture.directory);
    let plan = PostActionPlan {
        programs: vec![long_program()],
        ..trash()
    };
    let actions = created(&workspace, &fixture, &plan, None);
    workspace.run_post_actions(actions, &context);
    wait_for_program(&mut workspace, &context);
    let began = Instant::now();
    drop(workspace);
    // It did not wait in vain: the thread ended, and with it the program.
    assert!(began.elapsed() < Duration::from_secs(3));
    assert!(fixture.directory.join("letter.txt").exists());
}

/// The alert waits for another dialog, and the window for the alert.
#[test]
fn a_failure_waits_for_the_dialog_on_screen_and_holds_the_window() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let desktop = desktop(&mut workspace, &fixture.directory);
    desktop.refusals.store(1, Ordering::Relaxed);
    let plan = PostActionPlan {
        reveal: true,
        ..PostActionPlan::default()
    };
    let actions = created(&workspace, &fixture, &plan, None);
    workspace.native_picker_request = Some(NativePickerPurpose::MoveFolder);
    workspace.run_post_actions(actions, &context);
    let deadline = Instant::now() + Duration::from_secs(60);
    while logged(&workspace).is_empty() {
        workspace.poll_post_actions(&context);
        assert!(Instant::now() < deadline, "the actions did not end");
        std::thread::sleep(Duration::from_millis(2));
    }
    workspace.service_post_action_alert(&NoNativeParent, &context);
    assert!(!workspace.post_actions.alert_on_screen());
    assert!(
        workspace.hold_window_close(),
        "the user has not seen it yet"
    );
    workspace.native_picker_request = None;
    // An alert that nobody answers.
    workspace.set_native_alerts(Box::new(|_, _| Box::pin(std::future::pending())));
    workspace.service_post_action_alert(&NoNativeParent, &context);
    assert!(workspace.post_actions.alert_on_screen());
    assert!(workspace.native_alert_pending());
}

/// Arguments and output can hold a password. The names in an archive that
/// encrypts its list stay out of the log too.
#[cfg_attr(arcforge_variant = "app-store", ignore = "it runs no programs")]
#[test]
fn the_log_has_no_secret() {
    const SECRET: &str = "sentinel-64-Пароль";
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    desktop(&mut workspace, &fixture.directory);
    let alerts = answering(&mut workspace, Vec::new());
    let (program, arguments) = if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap();
        (
            PathBuf::from(root).join("System32").join("cmd.exe"),
            vec!["/d", "/c", "echo sentinel-64-output 1>&2 & exit 3"],
        )
    } else {
        (
            "/bin/sh".into(),
            vec!["-c", "echo sentinel-64-output >&2; exit 3", SECRET],
        )
    };
    let plan = PostActionPlan {
        programs: vec![ProgramAction {
            program,
            arguments: arguments
                .into_iter()
                .map(|text| ProgramArgument::parse(text).unwrap())
                .collect(),
            time_limit_seconds: 60,
        }],
        ..trash()
    };
    let actions = created(&workspace, &fixture, &plan, None);
    workspace.run_post_actions(actions, &context);
    finish(&mut workspace, &context);
    {
        let alerts = alerts.lock().unwrap();
        let detail = &alerts[0].detail;
        assert!(detail.contains("sentinel-64-output"), "{detail}");
        assert!(detail.contains("exit code 3"), "{detail}");
        assert!(!format!("{:?}", alerts[0]).contains(SECRET));
    }
    let entry = format!("{:?}", logged(&workspace)[0]);
    assert!(entry.contains("exit code 3"), "{entry}");
    assert!(!entry.contains("sentinel"), "{entry}");

    fs::remove_file(fixture.directory.join("new.rar")).unwrap();
    let actions = created(&workspace, &fixture, &trash(), Some(SECRET));
    fs::write(fixture.directory.join("letter.txt"), b"changed").unwrap();
    workspace.run_post_actions(actions, &context);
    finish(&mut workspace, &context);
    let entry = format!("{:?}", logged(&workspace)[1]);
    assert!(entry.contains("1 moved, 1 kept."), "{entry}");
    assert!(
        !entry.contains("letter") && !entry.contains("sentinel"),
        "{entry}"
    );
}
