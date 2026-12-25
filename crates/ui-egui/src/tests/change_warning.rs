//! The alert before the first save over the archive of an app (#1039), and
//! the note in the review of the first Save As.

use std::sync::Mutex;

use super::super::change_warning;
use super::super::lifecycle::NativeAlert;
use super::*;

/// Windows writes commands in sentence case.
const SAVE_AS: &str = if cfg!(windows) {
    "Save as…"
} else {
    "Save As…"
};

const NOTE: &str = "“app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, and ArcForge cannot update those. Keep a copy of the original file, so that you can put it back.";

const COPY_NOTE: &str = "“app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, so the changed copy may not work in place of the original.";

/// An archive that `@electron/asar` wrote, opened from a folder of its own.
fn opened(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/asar/app.asar");
    fs::copy(source, path(fixture)).unwrap();
    open_again(fixture, context)
}

fn open_again(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path(fixture), context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    workspace
}

fn path(fixture: &Fixture) -> PathBuf {
    fixture.directory.join("app.asar")
}

fn on_disk(fixture: &Fixture) -> Vec<u8> {
    fs::read(path(fixture)).unwrap()
}

fn entry_of(workspace: &ArchiveWorkspace, name: &str) -> Option<usize> {
    let document = workspace.document.as_ref().unwrap();
    let entries = &document.snapshot.entries;
    entries.iter().position(|entry| entry.name.display == name)
}

fn delete(workspace: &mut ArchiveWorkspace, name: &str, context: &egui::Context) {
    let id = entry_of(workspace, name).unwrap_or_else(|| panic!("{name} is listed"));
    workspace.edit(
        EditAction::Delete {
            ids: [workspace.document.as_ref().unwrap().snapshot.entries[id].id].into(),
            folders: Default::default(),
            staged: Default::default(),
        },
        context,
    );
    finish_job(workspace);
    assert!(workspace.has_staged_edits(), "{:?}", workspace.error);
}

/// Answer the next alert with `answer` and give what it showed.
fn answer(
    workspace: &mut ArchiveWorkspace,
    answer: NativeAlertAnswer,
    context: &egui::Context,
) -> NativeAlert {
    assert!(workspace.pending_change.is_some(), "{}", workspace.status);
    let shown = Arc::new(Mutex::new(None));
    workspace.set_native_alerts(Box::new({
        let shown = Arc::clone(&shown);
        move |alert, _| {
            *shown.lock().unwrap() = Some(alert);
            Box::pin(std::future::ready(answer.clone()))
        }
    }));
    workspace.service_change_alert(&NoNativeParent, context);
    assert!(workspace.pending_change.is_none());
    let alert = shown.lock().unwrap().take();
    alert.expect("an alert was shown")
}

fn turn_on_direct_mode(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, context);
    workspace.answer_transition(Decision::Proceed, context);
    assert!(
        workspace.toolbar_state().direct_mode,
        "{}",
        workspace.status
    );
}

#[test]
fn the_first_save_over_the_archive_of_an_app_asks_and_later_ones_do_not() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let original = on_disk(&fixture);
    delete(&mut workspace, "main.js", &context);

    // Cancel writes nothing, keeps the change, and the next Save asks again.
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    assert!(workspace.saving.is_none());
    // While the alert waits, nothing else can change the document.
    assert!(!workspace.toolbar_state().can_undo);
    let alert = answer(&mut workspace, NativeAlertAnswer::Cancel, &context);
    assert_eq!(alert.question, "The app might not open after this change");
    assert_eq!(alert.detail, NOTE);
    let labels: Vec<_> = alert.actions.iter().map(|action| &*action.label).collect();
    assert_eq!(labels, ["Save", SAVE_AS]);
    assert_eq!(alert.default_label(), "Cancel");
    assert_eq!(alert.kind, crate::AlertKind::Warning);
    assert!(workspace.saving.is_none() && workspace.current.is_none());
    assert_eq!(
        workspace.status,
        "Save canceled. Your changes are still staged."
    );
    assert_eq!(on_disk(&fixture), original);
    assert!(workspace.toolbar_state().can_undo);

    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    answer(&mut workspace, NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(workspace.status, "Saved app.asar · 1 removed");
    assert_eq!(entry_of(&workspace, "main.js"), None);
    assert_ne!(on_disk(&fixture), original);

    // The next save of this archive starts at once, also after Revert.
    delete(&mut workspace, "package.json", &context);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    assert!(workspace.pending_change.is_none() && workspace.saving.is_some());
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits(), "{:?}", workspace.error);

    // It asks again when the archive is opened again.
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    workspace.open(path(&fixture), &context);
    finish_job(&mut workspace);
    delete(&mut workspace, "bin/run.sh", &context);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    assert!(workspace.pending_change.is_some());
}

/// Only an archive that an app relies on has the alert.
#[test]
fn a_zip_is_saved_without_the_alert() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    assert!(workspace.pending_change.is_none() && workspace.saving.is_some());
    finish_job(&mut workspace);
}

#[test]
fn save_as_from_the_alert_leaves_the_original_and_the_copy_is_saved_without_asking() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let original = on_disk(&fixture);
    delete(&mut workspace, "main.js", &context);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    answer(&mut workspace, NativeAlertAnswer::Action(1), &context);
    assert_eq!(
        workspace.native_picker_request.take(),
        Some(NativePickerPurpose::SaveAs)
    );
    // The user has read the alert, so the review of the copy is not needed.
    let copy = fixture.directory.join("copy.asar");
    workspace.start_save_as(copy.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.save_review.is_none());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        copy.as_path()
    );
    assert_eq!(on_disk(&fixture), original);

    delete(&mut workspace, "package.json", &context);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    assert!(workspace.pending_change.is_none() && workspace.saving.is_some());
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits(), "{:?}", workspace.error);
}

/// The first Save As asks for nothing else, but its review has the note.
#[test]
fn the_review_of_the_first_save_as_has_the_note() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let original = on_disk(&fixture);
    delete(&mut workspace, "main.js", &context);
    let copy = fixture.directory.join("copy.asar");

    // Cancel in the review does not count: the next one has the note again.
    for (approve, answer) in [
        (false, NativeAlertAnswer::Cancel),
        (true, NativeAlertAnswer::Action(0)),
    ] {
        workspace.start_save_as(copy.clone(), &context);
        assert!(workspace.pending_change.is_none());
        wait_for_save_review(&mut workspace);
        workspace.set_native_alerts(Box::new(move |alert, _| {
            assert_eq!(alert.question, "Save this ASAR copy?");
            // The original stays, so there is nothing to keep a copy of. macOS
            // can mark the file, and then a row about that follows.
            assert!(alert.detail.contains(COPY_NOTE), "{}", alert.detail);
            assert_eq!(alert.default_label(), "Cancel");
            Box::pin(std::future::ready(answer.clone()))
        }));
        workspace.service_save_review(&NoNativeParent, &context);
        finish_job(&mut workspace);
        assert_eq!(copy.exists(), approve, "{:?}", workspace.error);
        assert_eq!(workspace.has_staged_edits(), !approve);
    }
    assert_eq!(on_disk(&fixture), original);

    // The review counts as the warning of this window.
    delete(&mut workspace, "package.json", &context);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    assert!(workspace.pending_change.is_none() && workspace.saving.is_some());
    finish_job(&mut workspace);
    delete(&mut workspace, "bin/run.sh", &context);
    workspace.start_save_as(fixture.directory.join("third.asar"), &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits(), "{:?}", workspace.error);
    // A review that something else needs still has it.
    delete(&mut workspace, "lib/greet.js", &context);
    workspace.start_save_as(copy, &context);
    wait_for_save_review(&mut workspace);
    workspace.set_native_alerts(Box::new(move |alert, _| {
        assert_eq!(alert.question, "Replace this file?");
        assert!(
            alert.detail.contains("belongs to an app"),
            "{}",
            alert.detail
        );
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.service_save_review(&NoNativeParent, &context);
    finish_job(&mut workspace);
}

/// Save As that picks the opened file is a save over it.
#[test]
fn save_as_over_the_opened_file_asks_like_save() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let original = on_disk(&fixture);
    delete(&mut workspace, "main.js", &context);
    workspace.start_save_as(path(&fixture), &context);
    answer(&mut workspace, NativeAlertAnswer::Cancel, &context);
    assert_eq!(on_disk(&fixture), original);

    // Another path to the same file is found by the worker, whose review
    // has the note then.
    #[cfg(unix)]
    {
        let link = fixture.directory.join("folder");
        std::os::unix::fs::symlink(&fixture.directory, &link).unwrap();
        workspace.start_save_as(link.join("app.asar"), &context);
        assert!(workspace.pending_change.is_none());
        wait_for_save_review(&mut workspace);
        workspace.set_native_alerts(Box::new(move |alert, _| {
            assert_eq!(alert.question, "Save these archive changes?");
            assert!(alert.detail.contains(NOTE), "{}", alert.detail);
            Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
        }));
        workspace.service_save_review(&NoNativeParent, &context);
        finish_job(&mut workspace);
        assert_eq!(on_disk(&fixture), original);
    }

    workspace.start_save_as(path(&fixture), &context);
    answer(&mut workspace, NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(workspace.save_review.is_none());
    assert!(!workspace.has_staged_edits(), "{:?}", workspace.error);
    assert_ne!(on_disk(&fixture), original);
}

#[test]
fn direct_mode_asks_before_its_first_save_and_ends_with_cancel() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let original = on_disk(&fixture);
    turn_on_direct_mode(&mut workspace, &context);
    delete(&mut workspace, "main.js", &context);
    workspace.service_direct_save(&context);
    assert!(workspace.saving.is_none());
    // The mode does not start another save under the alert.
    workspace.service_direct_save(&context);
    let alert = answer(&mut workspace, NativeAlertAnswer::Cancel, &context);
    assert_eq!(alert.detail, NOTE);
    assert_eq!(workspace.status, change_warning::DIRECT_MODE_OFF);
    let state = workspace.toolbar_state();
    assert!(!state.direct_mode && state.dirty && state.can_undo);
    assert_eq!(on_disk(&fixture), original);
    workspace.service_direct_save(&context);
    assert!(workspace.saving.is_none() && workspace.pending_change.is_none());

    // The change can be taken back.
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    assert!(entry_of(&workspace, "main.js").is_some());

    // After Save in the alert each change is saved at once.
    turn_on_direct_mode(&mut workspace, &context);
    for (index, name) in ["main.js", "package.json"].into_iter().enumerate() {
        delete(&mut workspace, name, &context);
        workspace.service_direct_save(&context);
        if index == 0 {
            answer(&mut workspace, NativeAlertAnswer::Action(0), &context);
        }
        assert!(workspace.saving.is_some(), "{}", workspace.status);
        finish_job(&mut workspace);
        assert!(!workspace.has_staged_edits(), "{:?}", workspace.error);
        assert!(workspace.toolbar_state().direct_mode);
    }
    let saved = open_again(&fixture, &context);
    assert_eq!(entry_of(&saved, "main.js"), None);
    assert_eq!(entry_of(&saved, "package.json"), None);
}

/// Save As in the alert means that the original stays, so Direct Mode must
/// not save the next change over it when the Save panel is canceled.
#[test]
fn save_as_from_the_alert_of_direct_mode_ends_the_mode() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    turn_on_direct_mode(&mut workspace, &context);
    delete(&mut workspace, "main.js", &context);
    workspace.service_direct_save(&context);
    answer(&mut workspace, NativeAlertAnswer::Action(1), &context);
    assert_eq!(
        workspace.native_picker_request.take(),
        Some(NativePickerPurpose::SaveAs)
    );
    let state = workspace.toolbar_state();
    assert!(!state.direct_mode && state.dirty);
}

/// Closing a changed archive offers Save, which asks here as well. Cancel
/// keeps the archive open with its change.
#[test]
fn save_in_the_alert_of_a_closing_archive_waits_for_the_answer() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let original = on_disk(&fixture);
    delete(&mut workspace, "main.js", &context);
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    workspace.answer_transition(Decision::Save, &context);
    // The close waits on the next frames.
    workspace.resume_transition(&context);
    assert!(workspace.transition.is_some());
    answer(&mut workspace, NativeAlertAnswer::Cancel, &context);
    workspace.resume_transition(&context);
    assert!(workspace.transition.is_none());
    assert!(workspace.has_staged_edits());
    assert_eq!(on_disk(&fixture), original);

    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    workspace.answer_transition(Decision::Save, &context);
    answer(&mut workspace, NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    workspace.resume_transition(&context);
    assert!(workspace.document.is_none(), "{:?}", workspace.error);
    assert_ne!(on_disk(&fixture), original);
}

/// Without a way to show the alert the message has its text, and Save again
/// is the answer.
#[test]
fn an_alert_that_cannot_be_shown_is_a_message_and_save_again_goes_on() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let original = on_disk(&fixture);
    delete(&mut workspace, "main.js", &context);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    answer(
        &mut workspace,
        NativeAlertAnswer::Unavailable("no zenity".into()),
        &context,
    );
    let error = workspace.error.clone().unwrap();
    assert!(error.starts_with(NOTE), "{error}");
    assert!(error.contains("so it did not save"), "{error}");
    assert_eq!(on_disk(&fixture), original);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits(), "{:?}", workspace.error);
    assert_ne!(on_disk(&fixture), original);
}

/// The scene of the native captures, and the one after it, which takes the
/// change back.
#[cfg(feature = "native-capture")]
#[test]
fn the_capture_scene_asks_and_cancel_leaves_the_archive() {
    use crate::native_capture::ReadyScene;
    use std::time::{Duration, Instant};
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let folder = fixture
        .directory
        .join("Storage scene fixtures/Archive of an app");
    fs::create_dir_all(&folder).unwrap();
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/asar/app.asar");
    let original = fs::read(source).unwrap();
    fs::write(folder.join("app.asar"), &original).unwrap();
    let saved = fixture.directory.join("saved.zip");
    let mut workspace = opened_workspace(&fixture, &context);
    let answers = std::rc::Rc::new(std::cell::RefCell::new(None));
    let presenter = answers.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        crate::answer_from_callback(|callback| {
            assert!(presenter.borrow_mut().replace(callback).is_none());
            Ok(())
        })
    }));
    // The scene before leaves its message in the window.
    workspace.error = Some("2 files could not be read".into());
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut pass = 0;
    let ready = loop {
        pass += 1;
        finish_job(&mut workspace);
        workspace.service_native_picker(&NoNativeParent, &context);
        let size = egui::vec2(1280.0, 800.0);
        native_workspace_frame(&context, &mut workspace, size, pass, vec![]);
        match workspace.prepare_change_alert_capture(&context, &saved) {
            Ok(Some(ReadyScene::ChangeAlert(ready))) => break ready,
            Ok(Some(other)) => panic!("unexpected scene {other:?}"),
            Ok(None) => assert!(Instant::now() < deadline, "{}", workspace.status),
            Err(error) => panic!("{error}"),
        }
    };
    assert_eq!(ready.archive_name, "app.asar");
    assert_eq!(ready.alert.detail, NOTE);
    assert_eq!(ready.alert.actions, ["Save", SAVE_AS]);
    assert_eq!(ready.alert.default_button, "Cancel");
    assert!(workspace.capture_pending_alert().is_some());

    answers.borrow_mut().take().unwrap()(NativeAlertAnswer::Cancel);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.capture_pending_alert().is_none());
    assert!(workspace.has_staged_edits());
    // What the next scene does before it opens its own archive.
    while workspace
        .leave_change_alert_capture(&context, &saved)
        .unwrap()
    {
        assert!(Instant::now() < deadline, "{}", workspace.status);
        finish_job(&mut workspace);
    }
    assert!(!workspace.has_staged_edits());
    assert!(entry_of(&workspace, "main.js").is_some());
    assert_eq!(fs::read(folder.join("app.asar")).unwrap(), original);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
}
