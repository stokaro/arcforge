//! Archive > Set Password… of a ZIP (#77): a new password for every file, or
//! none, staged with Undo and Redo and written by the verified save.

use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::lifecycle::NativeAlertAnswer;
use crate::password_prompt::Retry;
use crate::{PasswordAnswer, PasswordRequest, Zeroizing};
use arcforge_core::archive::{ArchivePassword, PasswordChange, PasswordStatus};

#[path = "../../../../tests/support/zip_method_corpus.rs"]
pub(super) mod corpus;

/// Typed into the fake prompt; no status, error, request or alert may
/// contain it.
const SENTINEL: &str = "zip-sentinel-77-Пароль";
/// The password of the corpus's encrypted archives.
pub(super) const CORPUS_PASSWORD: &str = "arcforge-77";

type Typed = (&'static str, &'static str);

/// A prompt that records each request and answers with the queued
/// password and confirmation, or Cancel.
pub(super) fn prompt(
    workspace: &mut ArchiveWorkspace,
    answers: &[Option<Typed>],
) -> Arc<Mutex<Vec<PasswordRequest>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let recorder = asked.clone();
    let mut answers: VecDeque<_> = answers.iter().copied().collect();
    workspace.set_native_password_prompt(Box::new(move |request, _| {
        let confirms = request.confirm.is_some();
        recorder.lock().unwrap().push(request);
        let answer = match answers.pop_front().flatten() {
            Some((password, confirmation)) => PasswordAnswer::Typed {
                password: Zeroizing::new(password.to_owned()),
                confirmation: confirms.then(|| Zeroizing::new(confirmation.to_owned())),
                remember: false,
            },
            None => PasswordAnswer::Cancel,
        };
        Box::pin(std::future::ready(answer))
    }));
    asked
}

/// Alerts that answer with the queued choices and record what they asked.
fn alerts(
    workspace: &mut ArchiveWorkspace,
    answers: &[NativeAlertAnswer],
) -> Arc<Mutex<Vec<String>>> {
    let shown = Arc::new(Mutex::new(Vec::new()));
    let recorder = shown.clone();
    let mut answers: VecDeque<_> = answers.iter().cloned().collect();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorder
            .lock()
            .unwrap()
            .push(format!("{}\n{}", alert.question, alert.detail));
        let answer = answers.pop_front().unwrap_or(NativeAlertAnswer::Cancel);
        Box::pin(std::future::ready(answer))
    }));
    shown
}

fn settle(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    for _ in 0..16 {
        finish_job(workspace);
        workspace.service_native_picker(&NoNativeParent, context);
        if workspace.current.is_none()
            && !workspace.operations.busy()
            && workspace.password_prompt.is_none()
            && workspace.resume_after_unlock.is_none()
            && workspace.archive_password.is_none()
        {
            return;
        }
    }
    panic!("the prompts did not settle");
}

fn staged_password(workspace: &ArchiveWorkspace) -> Option<PasswordChange> {
    workspace
        .document
        .as_ref()
        .and_then(|document| document.edits.files().password.clone())
}

fn reopen(path: &Path, password: Option<&str>) -> arcforge_core::archive::ArchiveSnapshot {
    let password = password.map(|text| ArchivePassword::new(text.into()).unwrap());
    arcforge_core::archive::open_archive_with_password(
        path,
        &arcforge_core::archive::FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        password.as_ref(),
    )
    .unwrap()
}

fn assert_no_sentinel(workspace: &ArchiveWorkspace, extra: &str) {
    let shown = format!(
        "{} {:?} {:?} {extra}",
        workspace.status,
        workspace.error,
        staged_password(workspace)
    );
    assert!(!shown.contains(SENTINEL), "{shown}");
}

fn plain_zip() -> Fixture {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"first.txt", b"first\n"), (b"second.txt", b"second\n")]),
    )
    .unwrap();
    fixture
}

/// The plain archive has no password, so Set Password… asks for a new one
/// at once. Undo takes it back, Redo stages it again, and Save As writes
/// every file with AES-256 under it and leaves the original as it was.
#[test]
fn a_plain_zip_takes_a_new_password_with_undo_and_a_verified_save() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt(
        &mut workspace,
        &[Some((SENTINEL, "another")), Some((SENTINEL, SENTINEL))],
    );
    let shown = alerts(&mut workspace, &[]);
    let fixture = plain_zip();
    let original = fs::read(&fixture.path).unwrap();
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    assert!(workspace.toolbar_state().can_change_password);

    workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2, "a mismatch asks again: {asked:?}");
        assert!(asked[0].confirm.is_some());
        assert!(asked[0].aids.is_some());
        assert!(asked[0].remember.is_none());
        assert!(asked[0].heading.contains("fixture.zip"), "{asked:?}");
        #[cfg(target_os = "macos")]
        {
            assert_eq!(asked[0].accept, "Stage Change");
            assert_eq!(asked[1].accept, "Stage Change");
        }
        assert_eq!(asked[1].detail, Retry::Mismatch.text());
        assert!(!format!("{asked:?}").contains(SENTINEL));
    }
    assert!(shown.lock().unwrap().is_empty());
    assert!(matches!(
        staged_password(&workspace),
        Some(PasswordChange::Set(_))
    ));
    assert!(workspace.has_staged_edits());

    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    settle(&mut workspace, &context);
    assert_eq!(staged_password(&workspace), None);
    assert!(!workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    settle(&mut workspace, &context);
    assert!(matches!(
        staged_password(&workspace),
        Some(PasswordChange::Set(_))
    ));

    let output = fixture.directory.join("locked.zip");
    workspace.start_save(SaveDestination::NewFile(output.clone()), &context);
    settle(&mut workspace, &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(
        workspace
            .status
            .contains("A password; 2 files encrypted with AES-256"),
        "{}",
        workspace.status
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    let saved = reopen(&output, Some(SENTINEL));
    assert_eq!(saved.password_status(), PasswordStatus::Checked);
    assert!(saved.entries.iter().all(|entry| entry.encrypted));
    let names: Vec<_> = saved
        .entries
        .iter()
        .map(|e| e.name.display.as_str())
        .collect();
    assert_eq!(names, ["first.txt", "second.txt"]);
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert_no_sentinel(&workspace, &shown.lock().unwrap().join("\n"));
}

/// A canceled prompt stages nothing; an empty password asks again.
#[test]
fn a_canceled_or_empty_new_password_stages_nothing() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt(&mut workspace, &[Some(("", "")), None]);
    let fixture = plain_zip();
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].detail, Retry::Empty.text());
    assert_eq!(staged_password(&workspace), None);
    assert!(!workspace.has_staged_edits());
    assert_eq!(workspace.status, "The password was not changed.");
}

#[cfg(target_os = "macos")]
#[test]
fn mac_direct_mode_warns_before_the_first_zip_password_and_on_retry() {
    let fixture = plain_zip();
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt(&mut workspace, &[Some((SENTINEL, "different")), None]);
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    workspace.direct_mode = true;
    workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    for request in asked.iter() {
        assert_eq!(request.accept, "Save Change");
        assert!(
            request
                .detail
                .contains("Direct Mode saves this change immediately")
        );
        assert!(request.detail.contains("cannot undo"));
    }
    assert!(asked[1].detail.contains(Retry::Mismatch.text()));
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_removal_requires_confirmation_even_in_direct_mode() {
    let fixture = Fixture::new(b"unused.txt");
    let original = corpus::corpus("7zip-aes256.zip");
    fs::write(&fixture.path, &original).unwrap();
    for direct in [false, true] {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let shown = super::temporary_copies::script_alerts(
            &mut workspace,
            &[NativeAlertAnswer::Action(1), NativeAlertAnswer::Cancel],
        );
        let asked = prompt(&mut workspace, &[]);
        workspace.open(fixture.path.clone(), &context);
        settle(&mut workspace, &context);
        workspace.direct_mode = direct;
        workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
        settle(&mut workspace, &context);
        let alerts = shown.lock().unwrap();
        assert_eq!(alerts.len(), 2, "{alerts:?}");
        assert_eq!(alerts[0].actions[1].label, "Remove Password…");
        assert_eq!(alerts[0].detail.contains("Direct Mode"), direct);
        let review = &alerts[1];
        assert_eq!(review.question, "Remove the password from “fixture.zip”?");
        assert!(review.detail.contains("anyone with this archive"));
        assert_eq!(review.detail.contains("Direct Mode"), direct);
        assert_eq!(review.detail.contains("cannot undo"), direct);
        assert_eq!(review.default_action(), None);
        assert_eq!(review.macos_destructive(), Some(0));
        assert_eq!(review.actions.len(), 1);
        assert_eq!(
            review.actions[0].label,
            if direct {
                "Remove Password"
            } else {
                "Stage Removal"
            }
        );
        assert_eq!(staged_password(&workspace), None);
        assert!(!workspace.has_staged_edits());
        assert!(asked.lock().unwrap().is_empty());
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
    }
}

/// 7-Zip's AES-256 archive: the alert offers to change or remove its
/// password. Remove asks for the current one when the save starts, then
/// writes every file decrypted.
#[test]
fn an_encrypted_zip_loses_its_password_after_the_current_one_is_given() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt(
        &mut workspace,
        &[Some((SENTINEL, "")), Some((CORPUS_PASSWORD, ""))],
    );
    let shown = alerts(
        &mut workspace,
        &[
            NativeAlertAnswer::Action(1),
            #[cfg(target_os = "macos")]
            NativeAlertAnswer::Action(0),
        ],
    );
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, corpus::corpus("7zip-aes256.zip")).unwrap();
    let original = fs::read(&fixture.path).unwrap();
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    assert!(workspace.toolbar_state().can_change_password);

    workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
    settle(&mut workspace, &context);
    {
        let shown = shown.lock().unwrap();
        assert_eq!(
            shown.len(),
            if cfg!(target_os = "macos") { 2 } else { 1 },
            "{shown:?}"
        );
        assert!(shown[0].starts_with("Change the password of “fixture.zip”"));
    }
    assert_eq!(staged_password(&workspace), Some(PasswordChange::Remove));
    assert!(asked.lock().unwrap().is_empty(), "no new password");
    #[cfg(target_os = "macos")]
    {
        workspace.dispatch_command(WorkspaceCommand::Undo, &context);
        settle(&mut workspace, &context);
        assert_eq!(staged_password(&workspace), None);
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
        workspace.dispatch_command(WorkspaceCommand::Redo, &context);
        settle(&mut workspace, &context);
        assert_eq!(staged_password(&workspace), Some(PasswordChange::Remove));
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
    }

    let output = fixture.directory.join("open.zip");
    workspace.start_save(SaveDestination::NewFile(output.clone()), &context);
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2, "the wrong password asks again: {asked:?}");
        assert!(asked.iter().all(|request| request.confirm.is_none()));
    }
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(
        workspace.status.contains("No password;"),
        "{}",
        workspace.status
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    let saved = reopen(&output, None);
    assert_eq!(saved.password_status(), PasswordStatus::NotNeeded);
    assert!(saved.entries.iter().all(|entry| !entry.encrypted));
    assert_no_sentinel(&workspace, &shown.lock().unwrap().join("\n"));
}

#[test]
fn conversion_asks_for_the_password_only_after_consent_to_plaintext() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt(
        &mut workspace,
        &[Some((SENTINEL, "")), Some((CORPUS_PASSWORD, ""))],
    );
    let shown = alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    #[cfg(target_os = "macos")]
    workspace.set_native_conversion_review(Box::new(|alert, _, approvals| {
        assert!(approvals.contains(&"Write readable names and unencrypted files"));
        assert_eq!(alert.default_action(), None);
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    let fixture = Fixture::new(b"unused.txt");
    let original = corpus::corpus("7zip-aes256.zip");
    fs::write(&fixture.path, &original).unwrap();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);

    let output = fixture.directory.join("converted.tar");
    workspace.conversion_destination_picked(Some(output.clone()), None, &context);
    finish_job(&mut workspace);
    assert!(workspace.conversion.reviewing());
    assert!(asked.lock().unwrap().is_empty());
    assert!(!output.exists());

    workspace.service_conversion_review(&NoNativeParent, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(output.exists());
    assert_eq!(
        reopen(&output, None).password_status(),
        PasswordStatus::NotNeeded
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_no_sentinel(&workspace, &shown.lock().unwrap().join("\n"));
}

/// Change Password… in the alert asks for the new one; the save asks for
/// the current one, writes every file under the new one, and Undo before
/// it would have taken the change back.
#[test]
fn an_encrypted_zip_changes_its_password() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt(
        &mut workspace,
        &[Some((SENTINEL, SENTINEL)), Some((CORPUS_PASSWORD, ""))],
    );
    let shown = alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, corpus::corpus("pyzipper-ae1.zip")).unwrap();
    let original = fs::read(&fixture.path).unwrap();
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
    settle(&mut workspace, &context);
    assert_eq!(shown.lock().unwrap().len(), 1);
    assert!(matches!(
        staged_password(&workspace),
        Some(PasswordChange::Set(_))
    ));

    let output = fixture.directory.join("changed.zip");
    workspace.start_save(SaveDestination::NewFile(output.clone()), &context);
    settle(&mut workspace, &context);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(
        workspace.status.contains("New password;"),
        "{}",
        workspace.status
    );
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    let saved = reopen(&output, Some(SENTINEL));
    assert_eq!(saved.password_status(), PasswordStatus::Checked);
    assert!(
        saved
            .entries
            .iter()
            .filter(|entry| !entry.is_directory)
            .all(|entry| entry.encrypted)
    );
    assert_no_sentinel(&workspace, &shown.lock().unwrap().join("\n"));
}

/// Remove on an archive whose only password is a staged one takes the
/// staged one back, which Undo restores.
#[test]
fn removing_a_staged_password_from_a_plain_zip_unstages_it() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    prompt(&mut workspace, &[Some((SENTINEL, SENTINEL))]);
    let shown = alerts(&mut workspace, &[NativeAlertAnswer::Action(1)]);
    let fixture = plain_zip();
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
    settle(&mut workspace, &context);
    assert!(matches!(
        staged_password(&workspace),
        Some(PasswordChange::Set(_))
    ));
    workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
    settle(&mut workspace, &context);
    assert_eq!(shown.lock().unwrap().len(), 1);
    assert_eq!(staged_password(&workspace), None);
    assert!(!workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    settle(&mut workspace, &context);
    assert!(matches!(
        staged_password(&workspace),
        Some(PasswordChange::Set(_))
    ));
}

#[test]
fn a_plain_7z_stages_encrypted_names_through_the_native_password_dialog() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    const NEXT_PASSWORD: &str = "replacement";
    prompt(
        &mut workspace,
        &[
            Some((SENTINEL, SENTINEL)),
            Some((NEXT_PASSWORD, NEXT_PASSWORD)),
        ],
    );
    let shown = alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(1), NativeAlertAnswer::Action(0)],
    );
    let fixture = Fixture::new(b"unused.txt");
    let sevenz = fixture.directory.join("notes.7z");
    let hex: String = include_str!("../../../../tests/fixtures/7zip-26.06-stored.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    fs::write(&sevenz, &bytes).unwrap();
    workspace.open(sevenz.clone(), &context);
    settle(&mut workspace, &context);

    workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
    settle(&mut workspace, &context);

    assert_eq!(
        staged_password(&workspace),
        Some(PasswordChange::SetWithNames {
            password: ArchivePassword::new(SENTINEL.into()).unwrap(),
            encrypt_names: true,
        })
    );
    workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
    settle(&mut workspace, &context);
    assert_eq!(
        staged_password(&workspace),
        Some(PasswordChange::SetWithNames {
            password: ArchivePassword::new(NEXT_PASSWORD.into()).unwrap(),
            encrypt_names: true,
        })
    );

    assert_eq!(fs::read(sevenz).unwrap(), bytes);
    assert_no_sentinel(&workspace, &shown.lock().unwrap().join("\n"));
}

/// Formats whose provider cannot change a password keep the item off.
#[test]
fn set_password_is_off_for_a_format_that_cannot_change_one() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    assert!(!workspace.toolbar_state().can_change_password);
    let fixture = Fixture::new(b"unused.txt");
    let tar = fixture.directory.join("plain.tar");
    let mut header = [0_u8; 512];
    header[..8].copy_from_slice(b"file.txt");
    header[100..107].copy_from_slice(b"0000644");
    header[124..135].copy_from_slice(b"00000000000");
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    let mut bytes = header.to_vec();
    bytes.extend([0_u8; 1024]);
    fs::write(&tar, bytes).unwrap();
    workspace.open(tar, &context);
    settle(&mut workspace, &context);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    assert!(!workspace.toolbar_state().can_change_password);
    workspace.dispatch_command(WorkspaceCommand::ArchivePassword, &context);
    assert!(workspace.archive_password.is_none());
}
