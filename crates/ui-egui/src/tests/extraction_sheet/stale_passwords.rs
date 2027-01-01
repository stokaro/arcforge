//! A password that nothing has proved is checked before an extraction makes
//! its first output, even when the preview was confirmed in the Inspector.
use super::*;
use arcforge_core::archive::credentials::StoreKind;
use arcforge_core::archive::{ArchivePassword, PasswordStatus};
use arcforge_core::jobs::JobState;

/// Open the encrypted 7z with a password that the store still has from an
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
fn a_background_extraction_waits_when_its_7z_password_is_stale() {
    let (fixture, payload) = encrypted_7z();
    let out = folder(&fixture);
    let context = egui::Context::default();
    let (mut workspace, document) = with_a_stale_password(&fixture, &out);
    use crate::tests::archive_passwords::{CORPUS_PASSWORD, prompt};
    let asked = prompt(&mut workspace, &[None, Some((CORPUS_PASSWORD, ""))]);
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

    workspace.review_background_extraction(id, &context);
    workspace.service_password_prompt(&NoNativeParent, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(
        workspace.operations.state(id),
        Some(JobState::WaitingForInput)
    );
    assert!(workspace.operations.has_extraction_question(id));
    assert!(tasks.try_recv().is_err());
    assert!(fs::read_dir(&out).unwrap().next().is_none());

    workspace.review_background_extraction(id, &context);
    workspace.service_password_prompt(&NoNativeParent, &context);
    let unlock = tasks.try_recv().unwrap();
    assert_eq!(tasks.job(unlock.ticket), id);
    tasks.run(&unlock, &context);
    workspace.poll();
    assert!(fs::read_dir(&out).unwrap().next().is_none());
    let resumed = tasks.try_recv().unwrap();
    assert_eq!(tasks.job(resumed.ticket), id);
    tasks.run(&resumed, &context);
    workspace.poll();
    assert_eq!(fs::read(out.join("note.txt")).unwrap(), payload);
    assert_eq!(asked.lock().unwrap().len(), 2);
}

#[test]
fn an_extraction_asks_again_when_its_7z_password_is_stale() {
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
    // The shared helper prints the state of the workspace when it fails.
    assert!(matches!(
        &workspace.extraction.state,
        ExtractionState::Finished(Ok(report)) if report.status == ExtractionStatus::Completed
    ));
    assert_eq!(fs::read(out.join("note.txt")).unwrap(), payload);
}

/// Stop can come while the worker finds out that the password is wrong.
#[test]
fn a_stopped_extraction_does_not_ask_for_a_password() {
    use crate::tests::archive_passwords::prompt;

    let (fixture, _) = encrypted_7z();
    let out = folder(&fixture);
    let context = egui::Context::default();
    let (mut workspace, _) = with_a_stale_password(&fixture, &out);
    let asked = prompt(&mut workspace, &[]);
    let tasks = hold_jobs(&mut workspace);
    start_default_extraction(&mut workspace, &context);
    let write = tasks.try_recv().unwrap();
    tasks.run(&write, &context);
    if let ExtractionState::Running {
        cancel_requested, ..
    } = &mut workspace.extraction.state
    {
        *cancel_requested = true;
    }
    workspace.poll();
    workspace.service_password_prompt(&NoNativeParent, &context);

    assert!(asked.lock().unwrap().is_empty());
    assert!(matches!(
        workspace.extraction.state,
        ExtractionState::Finished(Err(ArchiveError::Cancelled))
    ));
    assert!(fs::read_dir(&out).unwrap().next().is_none());
}

/// Another job of the document can prove the right password while this one
/// still finds the former one wrong.
#[test]
fn a_late_refusal_keeps_the_password_that_was_proved_since() {
    use crate::tests::archive_passwords::CORPUS_PASSWORD;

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
    document
        .snapshot
        .unlock_for_extraction(
            &ArchivePassword::new(CORPUS_PASSWORD.into()).unwrap(),
            None,
            &arcforge_core::archive::StreamLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
    workspace.poll();

    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
    assert!(workspace.operations.has_extraction_question(id));
    assert!(fs::read_dir(&out).unwrap().next().is_none());
}

#[test]
fn windows_inspector_rechecks_the_plan_after_correcting_a_stale_7z_password() {
    use crate::tests::archive_passwords::{CORPUS_PASSWORD, prompt};

    let (fixture, payload) = encrypted_7z();
    let out = folder(&fixture);
    let context = egui::Context::default();
    let (mut workspace, _) = with_a_stale_password(&fixture, &out);
    workspace.windows_workspace = true;
    workspace.present_extraction(ExtractionScope::All, out.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction.placement_chosen = true;
    workspace.extraction.expanded = true;
    let asked = prompt(&mut workspace, &[Some((CORPUS_PASSWORD, ""))]);
    windows_plan(&mut workspace);
    workspace.submit_extraction_form(&context);
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(fs::read_dir(&out).unwrap().next().is_none());
    workspace.service_password_prompt(&NoNativeParent, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(asked.lock().unwrap()[0].retry);
    finish_job(&mut workspace);
    // The following frame resumes the action after the unlock reply.
    workspace.service_password_prompt(&NoNativeParent, &context);
    assert!(workspace.confirmed_selection().is_none());
    windows_plan(&mut workspace);
    assert!(workspace.extraction.expanded);
    assert_eq!(workspace.extraction.target(), out);
    assert!(fs::read_dir(&out).unwrap().next().is_none());
    workspace.submit_extraction_form(&context);
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    assert_eq!(fs::read(out.join("note.txt")).unwrap(), payload);
}
