//! An encrypted RAR asks for its password with the platform's prompt, once
//! per document, and asks again after a wrong one (#49).

use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::password_prompt::{Pending, Retry};
use crate::{PasswordAnswer, PasswordRequest, Zeroizing};
use arcforge_core::archive::{PasswordEvidence, PasswordStatus};

/// Typed into the fake prompt; no status, error or request may contain it.
const SENTINEL: &str = "sentinel-5d1c-Пароль";

/// A copy of a rars fixture under `name` in an isolated directory.
fn rar_copy(fixture: &str, name: &str) -> Fixture {
    let mut copy = Fixture::new(b"unused.txt");
    fs::remove_file(&copy.path).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/rars")
        .join(fixture);
    copy.path = copy.directory.join(name);
    fs::copy(source, &copy.path).unwrap();
    copy
}

/// A prompt that records each request and gives the queued answers.
fn prompt_answers(
    workspace: &mut ArchiveWorkspace,
    answers: &[Option<&str>],
) -> Arc<Mutex<Vec<PasswordRequest>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let recorder = asked.clone();
    let mut answers: VecDeque<_> = answers.iter().map(|text| text.map(str::to_owned)).collect();
    workspace.set_native_password_prompt(Box::new(move |request, _| {
        recorder.lock().unwrap().push(request);
        let answer = match answers.pop_front().flatten() {
            Some(text) => PasswordAnswer::Typed {
                password: Zeroizing::new(text),
                confirmation: None,
            },
            None => PasswordAnswer::Cancel,
        };
        Box::pin(std::future::ready(answer))
    }));
    asked
}

/// Run the worker and the prompt until neither has anything left to do.
fn settle(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    for _ in 0..16 {
        finish_job(workspace);
        workspace.service_native_picker(&NoNativeParent, context);
        if workspace.current.is_none()
            && workspace.password_prompt.is_none()
            && workspace.resume_after_unlock.is_none()
        {
            return;
        }
    }
    panic!("the password prompt did not settle");
}

fn assert_no_sentinel(workspace: &ArchiveWorkspace, asked: &[PasswordRequest]) {
    let shown = format!("{} {:?} {asked:?}", workspace.status, workspace.error);
    assert!(!shown.contains(SENTINEL), "{shown}");
}

#[test]
fn open_by_path_waits_while_a_password_is_pending() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_open_path_attached(true);
    let asked = prompt_answers(&mut workspace, &[None]);
    workspace.ask_password(
        crate::password_prompt::Purpose::Open {
            path: "locked.rar".into(),
            generation: 0,
            open_as: None,
        },
        None,
    );

    assert!(workspace.toolbar_state().can_open);
    assert!(!workspace.toolbar_state().can_open_by_path);
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert!(workspace.native_open_path_draft().is_none());

    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(workspace.toolbar_state().can_open_by_path);
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert!(workspace.native_open_path_draft().is_some());
}

#[test]
fn a_waiting_password_prompt_opens_after_the_path_dialog_closes() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_open_path_attached(true);
    let asked = prompt_answers(&mut workspace, &[None]);
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    workspace.ask_password(
        crate::password_prompt::Purpose::Open {
            path: "locked.rar".into(),
            generation: 0,
            open_as: None,
        },
        Some(Retry::Wrong(PasswordEvidence::CheckValue)),
    );

    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(asked.lock().unwrap().is_empty());
    assert!(workspace.native_open_path_draft().is_some());

    workspace.answer_native_open_path(OsString::new(), false, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].retry);
}

#[test]
fn encrypted_headers_ask_for_the_password_and_ask_again_after_a_wrong_one() {
    let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some(SENTINEL), Some("password")]);

    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    // The failed open asks instead of reporting a failure.
    assert!(matches!(
        workspace.password_prompt,
        Some(Pending::Ask { .. })
    ));
    assert!(workspace.open_failure.is_none());
    assert_eq!(workspace.status, "Enter the password for “locked.rar”.");
    settle(&mut workspace, &context);

    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[0].heading, "Enter the password for “locked.rar”.");
    assert!(!asked[0].retry);
    assert!(asked[0].detail.contains("list of files is encrypted"));
    assert!(asked[0].confirm.is_none());
    assert!(asked[1].retry);
    assert_eq!(
        asked[1].detail,
        Retry::Wrong(PasswordEvidence::CheckValue).text()
    );
    let document = workspace.document.as_ref().expect("the archive opened");
    assert!(!document.snapshot.entries.is_empty());
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
    assert_no_sentinel(&workspace, &asked);
}

#[test]
fn cancel_leaves_the_encrypted_file_closed_without_a_failure_alert() {
    let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[None]);
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(workspace.document.is_none());
    assert!(workspace.open_failure.is_none());
    assert_eq!(
        workspace.status,
        "“locked.rar” was not opened without its password."
    );
}

#[test]
fn without_a_native_prompt_the_failure_alert_says_the_file_is_encrypted() {
    let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.password_prompt.is_none());
    let alert = workspace.open_failure_alert();
    // With no file manager or applications in the test there is nothing to
    // offer, so the window says it instead of an alert.
    assert!(alert.is_none_or(|alert| alert.question == "“locked.rar” is encrypted."));
    assert_eq!(workspace.status, "“locked.rar” is encrypted.");
}

#[test]
fn encrypted_files_ask_once_and_the_session_reuses_the_password() {
    let fixture = rar_copy("rar50/password_aes.rar", "files.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some("wrong"), Some("password")]);
    // The test report's alert, where the platform shows one, is closed.
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    // The list is not encrypted, so the archive opens without a prompt.
    let document = workspace.document.clone().expect("the archive opened");
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Missing);
    assert!(crate::password_prompt::needed_for(&document, 0));

    // Test Archive asks first; the check value refuses the wrong password,
    // the prompt asks again, and the test runs with the right one.
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    assert!(
        workspace.current.is_none(),
        "nothing is read before the password"
    );
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert!(asked[0].detail.contains("files are encrypted"));
        assert_eq!(
            asked[1].detail,
            Retry::Wrong(PasswordEvidence::CheckValue).text()
        );
    }
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
    assert!(
        workspace
            .test_verdict(0)
            .is_some_and(arcforge_core::archive::EntryVerdict::verified),
        "{:?} {:?}",
        workspace.status,
        workspace.test_verdict(0)
    );

    // The preview of the same archive's entry needs no second prompt.
    workspace.selected = Some(0);
    workspace.load_preview(crate::jobs::PreviewLoad::Automatic, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert!(
        workspace
            .preview
            .as_ref()
            .is_some_and(|preview| preview.preview.entry_id == 0),
        "{} {:?}",
        workspace.status,
        workspace.error
    );
}

#[test]
fn a_wrong_rar4_password_is_forgotten_so_the_next_read_asks_again() {
    let fixture = rar_copy("rar15_40/encrypted/rar4_password.rar", "old.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some("wrong"), Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().expect("the archive opened");

    // RAR 4 has no check value: the wrong password is taken, the preview
    // fails its checksum, and the prompt asks again for the same entry.
    workspace.selected = Some(0);
    workspace.ask_password(
        crate::password_prompt::Purpose::Unlock {
            document: document.clone(),
            entry: Some(0),
            resume: crate::password_prompt::Resume::Preview(0),
        },
        None,
    );
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(
        asked[1].detail,
        Retry::Wrong(PasswordEvidence::Checksum).text()
    );
    assert!(
        workspace
            .preview
            .as_ref()
            .is_some_and(|preview| preview.preview.entry_id == 0),
        "{:?} {:?}",
        workspace.status,
        workspace.error
    );
    assert_eq!(
        document.snapshot.password_status(),
        PasswordStatus::Unchecked
    );
}

#[test]
fn the_prompt_waits_for_a_running_job_instead_of_canceling_it() {
    let fixture = rar_copy("rar50/password_aes.rar", "files.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let _asked = prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().unwrap();
    workspace.ask_password(
        crate::password_prompt::Purpose::Unlock {
            document: document.clone(),
            entry: None,
            resume: crate::password_prompt::Resume::Test,
        },
        None,
    );
    // Another job is current when the answer arrives.
    let busy = Ticket {
        generation: workspace.generation,
        request: workspace.request,
    };
    workspace.current = Some(busy);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(matches!(
        workspace.password_prompt,
        Some(Pending::Ready { .. })
    ));
    assert_eq!(
        workspace.current,
        Some(busy),
        "the running job keeps its ticket"
    );
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Missing);
    // Once it is done, the password goes to the worker.
    workspace.current = None;
    settle(&mut workspace, &context);
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
}

#[test]
fn revert_reopens_an_encrypted_file_without_asking() {
    let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    assert!(workspace.document.is_some());
    workspace.request_transition(crate::lifecycle::Transition::Revert, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1, "Revert does not ask again");
    let document = workspace.document.as_ref().expect("reverted");
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
}

/// A prompt that stays on screen until the workspace withdraws it, then
/// answers Cancel, as the native presenters do with `close_requested`.
struct UntilWithdrawn(Arc<std::sync::atomic::AtomicBool>);

impl std::future::Future for UntilWithdrawn {
    type Output = PasswordAnswer;

    fn poll(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<PasswordAnswer> {
        if self.0.load(std::sync::atomic::Ordering::Relaxed) {
            std::task::Poll::Ready(PasswordAnswer::Cancel)
        } else {
            std::task::Poll::Pending
        }
    }
}

#[test]
fn a_newer_request_withdraws_the_prompt_on_screen_and_follows_it() {
    let first = rar_copy("rar50/header_encrypted.rar", "first.rar");
    let second = rar_copy("rar50/header_encrypted.rar", "second.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let recorder = asked.clone();
    workspace.set_native_password_prompt(Box::new(move |request: PasswordRequest, _| {
        let close = request
            .close_requested
            .clone()
            .expect("every prompt can be withdrawn");
        recorder.lock().unwrap().push(request.heading);
        Box::pin(UntilWithdrawn(close))
    }));
    workspace.open(first.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(matches!(
        workspace.password_prompt,
        Some(Pending::Asking { .. })
    ));

    // Opening another encrypted file while the first prompt is up.
    workspace.open(second.path.clone(), &context);
    finish_job(&mut workspace);
    for _ in 0..4 {
        workspace.service_native_picker(&NoNativeParent, &context);
    }
    assert_eq!(
        *asked.lock().unwrap(),
        [
            "Enter the password for “first.rar”.",
            "Enter the password for “second.rar”."
        ]
    );
    assert_eq!(workspace.status, "Enter the password for “second.rar”.");
    assert!(matches!(
        workspace.password_prompt,
        Some(Pending::Asking { .. })
    ));
}

#[test]
fn canceling_the_worker_drops_the_unlock_and_lets_the_user_ask_again() {
    let fixture = rar_copy("rar50/password_aes.rar", "files.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let _asked = prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().unwrap();
    workspace.ask_password(
        crate::password_prompt::Purpose::Unlock {
            document,
            entry: Some(0),
            resume: crate::password_prompt::Resume::Test,
        },
        None,
    );
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.unlocking.is_some());
    assert!(workspace.blocks_selection, "a row click cannot cancel it");
    workspace.cancel_worker();
    assert!(workspace.unlocking.is_none());
    assert!(!workspace.password_pending());
    assert_eq!(
        workspace.status,
        "The password for “files.rar” was not checked."
    );
}

#[test]
fn a_typed_password_waits_while_the_workspace_is_busy() {
    let fixture = rar_copy("rar50/password_aes.rar", "files.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let _asked = prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().unwrap();
    workspace.ask_password(
        crate::password_prompt::Purpose::Unlock {
            document: document.clone(),
            entry: None,
            resume: crate::password_prompt::Resume::Test,
        },
        None,
    );
    // An edit is being staged: submitting now would be refused.
    workspace.edit_pending = true;
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(matches!(
        workspace.password_prompt,
        Some(Pending::Ready { .. })
    ));
    workspace.edit_pending = false;
    settle(&mut workspace, &context);
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
}
