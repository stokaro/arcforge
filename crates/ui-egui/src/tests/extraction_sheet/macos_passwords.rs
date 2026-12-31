//! E04. The document waiting in Activity can outlive the one on screen.
//! Use an in-memory Keychain and the normal 7z reader, never a login store.
use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::{PasswordAnswer, PasswordRequest, Zeroizing};
use arcforge_core::archive::credentials::{
    CredentialKey, MemoryState, MemoryStore, RememberedPasswords, StoreKind,
};
use arcforge_core::archive::{ArchivePassword, PasswordStatus};
use arcforge_core::jobs::JobState;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Finish {
    Replace,
    Once,
    Stop,
    Redirect,
    SameDocument,
}

#[test]
fn macos_activity_replaces_a_rejected_7z_password_only_on_verified_consent() {
    replay(MemoryState::Unlocked, Finish::Replace);
}

#[test]
fn macos_activity_accepts_a_one_time_7z_password_without_replacing_the_original() {
    replay(MemoryState::Unlocked, Finish::Once);
}

#[test]
fn macos_activity_keeps_a_locked_keychain_separate_from_a_bad_password() {
    replay(MemoryState::Locked, Finish::Once);
    replay(MemoryState::Unavailable, Finish::Once);
}

#[test]
fn macos_activity_ignores_a_checked_password_after_stop() {
    replay(MemoryState::Unlocked, Finish::Stop);
}

#[test]
fn macos_activity_rejects_a_different_file_between_verification_and_storage() {
    replay(MemoryState::Unlocked, Finish::Redirect);
}

#[test]
fn macos_activity_cannot_inherit_deferred_consent_on_the_same_document() {
    replay(MemoryState::Locked, Finish::SameDocument);
}

/// Open the encrypted 7z with a password that the Keychain still has from an
/// earlier archive at this path. 7z has no value to check it with, so the
/// document takes it until something is read.
fn with_a_stale_password(
    fixture: &Fixture,
    out: &Path,
) -> (ArchiveWorkspace, Arc<PreparedDocument>) {
    let mut workspace = open(fixture);
    let document = workspace.document.clone().unwrap();
    document
        .snapshot
        .unlock(
            &ArchivePassword::new("earlier-value".into()).unwrap(),
            None,
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(
        document.snapshot.password_status(),
        PasswordStatus::Unchecked
    );
    workspace.password_source = Some((
        workspace.document_token,
        crate::password_prompt::Source::Remembered(StoreKind::Keychain),
    ));
    workspace.set_native_extraction_progress_attached(true);
    workspace.review_extraction_parent(ExtractionScope::All, out.to_owned(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.placement_chosen = true;
    (workspace, document)
}

#[test]
fn macos_activity_waits_when_the_remembered_7z_password_is_stale() {
    let (fixture, _) = encrypted_7z();
    let out = folder(&fixture);
    let context = egui::Context::default();
    let (mut workspace, document) = with_a_stale_password(&fixture, &out);
    let tasks = hold_jobs(&mut workspace);
    start_default_extraction(&mut workspace, &context);
    let write = tasks.try_recv().unwrap();
    let id = tasks.job(write.ticket);
    let serial = workspace.native_extraction_progress().unwrap().serial;
    workspace.background_native_extraction_progress(serial, &context);
    tasks.run(&write, &context);
    workspace.poll();

    assert!(fs::read_dir(&out).unwrap().next().is_none());
    assert_eq!(
        workspace.operations.state(id),
        Some(JobState::WaitingForInput)
    );
    assert!(workspace.operations.has_extraction_question(id));
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Missing);
    assert!(workspace.activity.entries().is_empty());
}

#[test]
fn macos_extraction_asks_again_when_the_remembered_7z_password_is_stale() {
    use crate::tests::archive_passwords::{CORPUS_PASSWORD, prompt};

    let (fixture, payload) = encrypted_7z();
    let out = folder(&fixture);
    let context = egui::Context::default();
    let (mut workspace, _) = with_a_stale_password(&fixture, &out);
    let asked = prompt(&mut workspace, &[Some((CORPUS_PASSWORD, ""))]);
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);

    assert!(fs::read_dir(&out).unwrap().next().is_none());
    assert!(!matches!(
        workspace.extraction.state,
        ExtractionState::Finished(_)
    ));
    workspace.service_password_prompt(&NoNativeParent, &context);
    let shown = asked.lock().unwrap().len();
    assert_eq!(shown, 1);
    assert!(asked.lock().unwrap()[0].retry);
    // The answer goes to the document, and the options are as before.
    for _ in 0..8 {
        finish_job(&mut workspace);
        workspace.service_password_prompt(&NoNativeParent, &context);
        if workspace.extraction.metadata_review.is_some() {
            break;
        }
    }
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    assert_eq!(fs::read(out.join("note.txt")).unwrap(), payload);
}

fn replay(state: MemoryState, finish: Finish) {
    use crate::tests::archive_passwords::CORPUS_PASSWORD;

    let (fixture, payload) = encrypted_7z();
    let out = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    let document = workspace.document.clone().unwrap();
    let entry = document
        .snapshot
        .entries
        .iter()
        .find(|e| e.encrypted)
        .unwrap()
        .id;
    let password = ArchivePassword::new(CORPUS_PASSWORD.into()).unwrap();
    document
        .snapshot
        .unlock(&password, Some(entry), &CancellationToken::new())
        .unwrap();
    workspace.selected_entries.insert(entry);
    workspace.set_native_extraction_progress_attached(true);
    workspace.review_extraction_parent(ExtractionScope::Selected, out.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.placement_chosen = true;
    let tasks = hold_jobs(&mut workspace);
    start_default_extraction(&mut workspace, &context);
    let write = tasks.try_recv().unwrap();
    let id = tasks.job(write.ticket);
    let serial = workspace.native_extraction_progress().unwrap().serial;
    workspace.background_native_extraction_progress(serial, &context);
    document.snapshot.forget_password();
    tasks.run(&write, &context);
    workspace.poll();
    assert_eq!(
        workspace.operations.state(id),
        Some(JobState::WaitingForInput)
    );

    let other = archive(&[(b"another.txt", b"unrelated")]);
    if finish == Finish::SameDocument {
        workspace.remember_when_checked = Some(workspace.document_token);
    } else {
        workspace.open(other.path.clone(), &context);
        finish_job(&mut workspace);
    }
    let key = CredentialKey::for_archive(&fixture.path).unwrap();
    let memory = Arc::new(MemoryStore::new(StoreKind::Keychain));
    let store = RememberedPasswords::new(memory.clone());
    store
        .remember(&key, &ArchivePassword::new("earlier-value".into()).unwrap())
        .unwrap();
    memory.set_state(state);
    workspace.set_credential_store(store);
    // Neither the foreground prompt nor its preset owns this answer.
    workspace.remember_checked = true;
    let asked = Arc::new(Mutex::new(Vec::<PasswordRequest>::new()));
    let record = asked.clone();
    let mut answers = VecDeque::new();
    if state == MemoryState::Unlocked {
        answers.push_back(None);
        answers.push_back(Some(("mistyped-value", true)));
    } else if state == MemoryState::Unavailable {
        answers.push_back(Some(("", true)));
        answers.push_back(Some(("mistyped-value", true)));
    }
    let remember = matches!(finish, Finish::Replace | Finish::Stop | Finish::Redirect);
    answers.push_back(Some((CORPUS_PASSWORD, remember)));
    workspace.set_native_password_prompt(Box::new(move |request, _| {
        record.lock().unwrap().push(request);
        let answer = match answers.pop_front().expect("unexpected password sheet") {
            Some((text, remember)) => PasswordAnswer::Typed {
                password: Zeroizing::new(text.to_owned()),
                confirmation: None,
                remember,
            },
            None => PasswordAnswer::Cancel,
        };
        Box::pin(std::future::ready(answer))
    }));
    let review = |workspace: &mut ArchiveWorkspace| {
        workspace.review_background_extraction(id, &context);
        workspace.wait_for_store();
        workspace.service_password_prompt(&NoNativeParent, &context);
    };
    let check = || {
        let request = tasks.try_recv().expect("original job checks the candidate");
        assert_eq!(tasks.job(request.ticket), id);
        let Task::Unlock {
            document: pinned,
            before_extraction: true,
            ..
        } = &request.task
        else {
            panic!("must verify before resuming the write");
        };
        assert!(Arc::ptr_eq(pinned, &document));
        tasks.run(&request, &context);
    };

    review(&mut workspace);
    assert_eq!(
        memory.calls(),
        [
            format!("write {}", key.account()),
            format!("read {}", key.account())
        ]
    );
    if state == MemoryState::Unlocked {
        assert!(asked.lock().unwrap().is_empty());
        check();
        workspace.poll();
        // The rejected Keychain item must open the retry sheet as part
        // of the same Review. Cancel returns the job to Activity.
        workspace.service_password_prompt(&NoNativeParent, &context);
        assert_eq!(asked.lock().unwrap().len(), 1);
        assert!(tasks.try_recv().is_err());
        assert_eq!(
            workspace.operations.state(id),
            Some(JobState::WaitingForInput)
        );
        review(&mut workspace); // Wrong typed password, Remember checked
        check();
        workspace.poll();
        workspace.wait_for_store();
        assert_eq!(document.snapshot.password_status(), PasswordStatus::Missing);
        assert!(memory.holds(b"earlier-value"));
        assert!(!memory.holds(b"mistyped-value"));
        review(&mut workspace);
    } else if state == MemoryState::Unavailable {
        workspace.service_password_prompt(&NoNativeParent, &context);
        check();
        workspace.poll();
        review(&mut workspace);
    }
    {
        let prompts = asked.lock().unwrap();
        let first = &prompts[0];
        assert!(first.heading.contains("fixture.7z"));
        assert!(first.detail.contains("Activity"));
        assert_eq!(
            first.remember.map(|choice| choice.checked),
            (state != MemoryState::Unavailable).then_some(false)
        );
        match state {
            MemoryState::Unlocked => {
                assert!(first.detail.contains("remembered in the keychain"));
                assert_eq!(prompts.len(), 3);
            }
            MemoryState::Locked => assert!(first.detail.contains("keychain is locked")),
            MemoryState::Unavailable => {
                assert_eq!(prompts.len(), 3);
                assert!(
                    prompts
                        .iter()
                        .all(|p| p.remember.is_none() && p.detail.contains("cannot be used"))
                );
            }
        }
    }
    assert!(fs::read_dir(&out).unwrap().next().is_none());
    assert_eq!(memory.calls().len(), 2);
    check();
    if finish == Finish::Stop {
        workspace.stop_operation(id);
    } else if finish == Finish::Redirect {
        fs::rename(&fixture.path, fixture.directory.join("original.7z")).unwrap();
        std::os::unix::fs::symlink(&other.path, &fixture.path).unwrap();
    }
    workspace.poll();
    workspace.wait_for_store();
    if finish == Finish::SameDocument {
        assert!(workspace.remember_when_checked.is_none());
    }
    assert_eq!(memory.accounts(), [key.account()]);
    let replaced = finish == Finish::Replace;
    assert_eq!(memory.calls().len(), if replaced { 3 } else { 2 });
    assert_eq!(memory.holds(CORPUS_PASSWORD.as_bytes()), replaced);
    assert_eq!(memory.holds(b"earlier-value"), !replaced);
    if finish == Finish::Stop {
        assert!(tasks.try_recv().is_err());
        assert!(fs::read_dir(&out).unwrap().next().is_none());
    } else {
        let resumed = tasks
            .try_recv()
            .expect("verified candidate resumes extraction");
        assert_eq!(tasks.job(resumed.ticket), id);
        assert!(matches!(resumed.task, Task::Extract { .. }));
        tasks.run(&resumed, &context);
        workspace.poll();
        if finish == Finish::Redirect {
            assert!(fs::read_dir(&out).unwrap().next().is_none());
        } else {
            assert_eq!(fs::read(out.join("note.txt")).unwrap(), payload);
        }
    }
    assert!(workspace.operations.is_idle());
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        if finish == Finish::SameDocument {
            &fixture.path
        } else {
            &other.path
        }
    );
    assert!(workspace.remember_checked);
}
