//! A presented extraction owns its memory question until the request is answered.

use super::*;

/// The real decoder must stop before creating output. Declining one
/// request and then approving a retry must not consume the next file’s
/// decision or silently apply the first archive’s exception.
#[cfg(feature = "native-capture")]
#[test]
fn extracting_after_memory_consent_respects_the_document_and_the_answer() {
    use arcforge_core::archive::memory::capture_memory;

    let _memory = hold_capture_memory();
    let fixture = Fixture::new(b"unused.txt");
    let path = long_window(&fixture);
    let initial = fs::read(&path).unwrap();
    let next = fixture.directory.join("Another Window.zst");
    fs::copy(&path, &next).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    capture_memory::set(Some(64 << 30));
    workspace.open(path.clone(), &context);
    finish_job(&mut workspace);
    let out = folder(&fixture);

    capture_memory::set(Some(64 << 20));
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    assert!(workspace.selected.is_some());
    assert!(workspace.preview.is_none());
    assert!(!workspace.memory_prompt_on_screen());
    assert_eq!(workspace.document.as_ref().unwrap().agreed_memory(), None);
    for answer in [NativeAlertAnswer::Cancel, NativeAlertAnswer::Action(0)] {
        workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
        start_default_extraction(&mut workspace, &context);
        let job = workspace.extraction.job.expect("extraction started");
        finish_job(&mut workspace);
        assert!(workspace.memory_prompt_on_screen(), "{}", workspace.status);
        assert_eq!(workspace.extraction.job, Some(job));
        assert_eq!(
            workspace.operations.state(job.0),
            Some(arcforge_core::jobs::JobState::WaitingForInput)
        );
        assert!(!workspace.extraction_native_report_pending());
        assert!(!workspace.can_detach_extraction());
        assert!(!workspace.detach_extraction());
        assert_eq!(workspace.extraction.job, Some(job));
        assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
        let approve = matches!(answer, NativeAlertAnswer::Action(0));
        workspace.set_native_alerts(Box::new(move |alert, _| {
            assert_eq!(alert.question, "Allow ArcForge to use 514 MiB of memory?");
            Box::pin(std::future::ready(answer.clone()))
        }));
        workspace.service_memory_prompt(&NoNativeParent, &context);
        assert_eq!(workspace.extraction.job, approve.then_some(job));
        finish_job(&mut workspace);
        assert!(!workspace.memory_prompt_on_screen());
        let document = workspace.document.as_ref().unwrap();
        assert_eq!(document.agreed_memory().is_some(), approve);
        if approve {
            assert!(
                workspace.extraction.metadata_review.is_none(),
                "Continue repeated the metadata question"
            );
        } else {
            assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
        }
    }
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    assert_eq!(fs::read(out.join("Long Window")).unwrap(), LONG_WINDOW_TEXT);
    assert_eq!(fs::read(path).unwrap(), initial);
    workspace.close_extraction_sheet();

    // A repeat in this archive reuses its allowance.
    workspace.set_native_alerts(Box::new(|_, _| panic!("unexpected approval")));
    let other = fixture.directory.join("repeat");
    fs::create_dir(&other).unwrap();
    workspace.review_extraction_parent(ExtractionScope::All, other.clone(), false);
    extract(&mut workspace, &context);
    assert_eq!(report(&workspace).status, ExtractionStatus::Completed);
    assert_eq!(
        fs::read(other.join("Long Window")).unwrap(),
        LONG_WINDOW_TEXT
    );
    workspace.close_extraction_sheet();

    workspace.open(next, &context);
    finish_job(&mut workspace);
    assert!(
        matches!(
            &workspace.open_failure,
            Some(crate::open_failure::Pending::Ask(failed))
                if matches!(failed.diagnosis.failure,
                    arcforge_core::archive::OpenFailure::MemoryNeeded { .. })
        ),
        "{}",
        workspace.status
    );
}

/// After the user asked to review metadata, granting memory must resume
/// that check. The worker may write only after a separate confirmation.
#[test]
fn memory_consent_keeps_the_metadata_check_and_its_destination() {
    let fixture = Fixture::new(b"guide.txt");
    let out = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    let tasks = hold_jobs(&mut workspace);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    workspace.start_extraction(&context);
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(1), &context);
    let first = tasks.try_recv().expect("check requested");
    assert!(matches!(first.task, Task::PreviewExtraction { .. }));
    let id = tasks.job(first.ticket);
    tasks.send(Reply {
        ticket: first.ticket,
        result: Err(ArchiveError::MemoryNeeded {
            needed: 2 << 30,
            limit: arcforge_core::archive::MemoryLimit::Available { bytes: 1 << 30 },
        }),
    });
    workspace.poll();
    assert!(workspace.memory_prompt_on_screen());
    assert!(!workspace.extraction_native_report_pending());
    workspace.service_memory_prompt(&NoNativeParent, &context);
    let retry = tasks.try_recv().expect("resume the same check");
    assert_eq!(tasks.job(retry.ticket), id);
    assert_eq!(retry.ticket, first.ticket);
    assert!(matches!(
        &retry.task,
        Task::PreviewExtraction { destination, options, .. }
            if *destination == out && options.preserve_metadata
    ));
    tasks.run(&retry, &context);
    finish_job(&mut workspace);
    assert!(workspace.extraction.metadata_review.is_some());
    assert!(tasks.try_recv().is_err());
    assert_eq!(fs::read_dir(out).unwrap().count(), 0);
}

#[test]
fn unavailable_memory_alert_fails_without_recording_a_user_cancellation() {
    use arcforge_core::activity::ActivityOutcome;
    let fixture = Fixture::new(b"guide.txt");
    let out = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    let tasks = hold_jobs(&mut workspace);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Unavailable(
            "dialog failed".into(),
        )))
    }));
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    start_default_extraction(&mut workspace, &context);
    let request = tasks.try_recv().unwrap();
    tasks.send(Reply {
        ticket: request.ticket,
        result: Err(ArchiveError::MemoryNeeded {
            needed: 2 << 30,
            limit: arcforge_core::archive::MemoryLimit::Available { bytes: 1 << 30 },
        }),
    });
    workspace.poll();
    workspace.service_memory_prompt(&NoNativeParent, &context);
    assert!(workspace.operations.is_idle());
    assert!(!workspace.extraction.open);
    assert!(workspace.extraction.job.is_none());
    assert!(!workspace.memory_prompt_on_screen());
    assert!(
        workspace
            .error
            .as_deref()
            .unwrap()
            .contains("dialog failed")
    );
    assert_eq!(
        workspace.activity.entries()[0].1.outcome,
        ActivityOutcome::Failed
    );
    assert!(tasks.try_recv().is_err());
    assert_eq!(fs::read_dir(out).unwrap().count(), 0);
}

/// Supply the held review a solid decoder would send, then inject the
/// memory refusal after its answer and after the sheet was detached.
#[test]
fn memory_retry_of_a_detached_write_keeps_the_held_review_answer() {
    retry_detached(false);
}

#[test]
fn a_write_can_detach_while_waiting_for_a_slot_after_approval() {
    retry_detached(true);
}

fn retry_detached(occupy_slot: bool) {
    use crate::operations::Operation;
    use arcforge_core::archive::ReviewAnswer;
    use arcforge_core::jobs::{Claims, JobConcurrency, JobState};
    let fixture = Fixture::new(b"guide.txt");
    let out = folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = open(&fixture);
    let tasks = hold_jobs(&mut workspace);
    workspace.review_extraction_parent(ExtractionScope::All, out.clone(), false);
    workspace.start_extraction(&context);
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(1), &context);
    let first = tasks.try_recv().unwrap();
    let report: jobs::ReportProgress = Arc::new(|_| {});
    let Completed::ExtractionPreview(preview) = jobs::execute(&first, &report).unwrap() else {
        panic!("expected a metadata preview")
    };
    let (send, receive) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        held_extraction::review(*preview, &CancellationToken::new(), &|progress| {
            send.send(progress).unwrap()
        })
    });
    // Deliver the decoder's question through the real scheduler. It must
    // release its slot before the window can submit an answer.
    let job = workspace.extraction.job.unwrap().0;
    let review = receive.recv().unwrap();
    assert!(matches!(review, jobs::JobProgress::ExtractionReview(_)));
    workspace
        .operations
        .queue
        .as_ref()
        .unwrap()
        .report(job, review);
    workspace.poll();
    assert_eq!(
        workspace.operations.state(job),
        Some(arcforge_core::jobs::JobState::WaitingForInput)
    );
    let other = occupy_slot.then(|| {
        workspace
            .operations
            .queue
            .as_mut()
            .unwrap()
            .set_concurrency(JobConcurrency::One);
        let document = workspace.document.clone().unwrap();
        let claims = Claims::default().read(document.snapshot.path());
        workspace
            .submit_operation(
                Operation::Test {
                    document,
                    label: "Test".into(),
                },
                "Test",
                claims,
                &context,
            )
            .unwrap();
        tasks
            .try_recv()
            .expect("another job can use the released slot")
    });
    workspace.extraction.request.as_mut().unwrap().options.files = ConflictChoice::KeepBoth;
    workspace.answer_extraction_metadata(NativeAlertAnswer::Action(0), &context);
    if let Some(other) = other {
        assert_eq!(workspace.operations.state(job), Some(JobState::Resuming));
        assert!(workspace.detach_extraction());
        tasks.run(&other, &context);
        workspace.poll();
        assert_eq!(workspace.operations.state(job), Some(JobState::Running));
    }
    let ReviewAnswer::Extract(approved) = worker.join().unwrap().unwrap() else {
        panic!("expected an approved write")
    };
    if !occupy_slot {
        assert!(workspace.detach_extraction());
    }
    tasks.send(Reply {
        ticket: first.ticket,
        result: Err(ArchiveError::MemoryNeeded {
            needed: 2 << 30,
            limit: arcforge_core::archive::MemoryLimit::Available { bytes: 1 << 30 },
        }),
    });
    workspace.poll();
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    workspace.service_memory_prompt(&NoNativeParent, &context);
    let retry = tasks.try_recv().unwrap();
    assert_eq!(first.ticket, retry.ticket);
    let Task::Extract { options, .. } = &retry.task else {
        panic!("the job repeated a review the user already answered")
    };
    assert_eq!(options.files, approved.files);
    assert!(options.preserve_metadata);
    tasks.run(&retry, &context);
    finish_job(&mut workspace);
    assert_eq!(
        fs::read(out.join("guide.txt")).unwrap(),
        b"Fixture preview\n"
    );
    assert!(!workspace.extraction.open);
}

/// The memory source is one for the process. A capture of other scenes that
/// runs beside a test about memory must not take its value away.
#[cfg(feature = "native-capture")]
#[test]
fn a_capture_resets_only_the_memory_it_set() {
    use arcforge_core::archive::memory::{available_memory, capture_memory};
    let _memory = hold_capture_memory();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    capture_memory::set(Some(4321));
    workspace.finish_native_capture(&context).unwrap();
    assert_eq!(available_memory(), Some(4321));

    workspace.set_capture_memory(1234);
    assert_eq!(available_memory(), Some(1234));
    workspace.finish_native_capture(&context).unwrap();
    assert_ne!(available_memory(), Some(1234));
}

/// Exercise the capture driver with a presenter whose answer stays
/// pending until the client has recorded the real workspace state.
#[cfg(feature = "native-capture")]
#[test]
fn the_memory_capture_waits_for_each_answer_and_verifies_the_write() {
    use crate::native_capture::{ReadyScene, Scene};
    let _memory = hold_capture_memory();
    let fixture = Fixture::new(b"unused.txt");
    let replay = fixture
        .directory
        .join("Storage scene fixtures/Memory replay");
    fs::create_dir_all(&replay).unwrap();
    let path = long_window(&fixture);
    fs::copy(&path, replay.join("Long Window.zst")).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace {
        filesystem: Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap()),
        filesystem_initialized: true,
        ..ArchiveWorkspace::default()
    };
    let mut frame = 0;
    let answers = std::rc::Rc::new(std::cell::RefCell::new(None));
    let presenter = answers.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        crate::answer_from_callback(|callback| {
            assert!(presenter.borrow_mut().replace(callback).is_none());
            Ok(())
        })
    }));
    for (scene, answer) in [
        (Scene::MemoryExtractCancel, NativeAlertAnswer::Cancel),
        (Scene::MemoryExtractAlert, NativeAlertAnswer::Action(0)),
        (Scene::MemoryExtracted, NativeAlertAnswer::Cancel),
    ] {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "{scene:?}: {}",
                workspace.status
            );
            finish_job(&mut workspace);
            workspace.service_native_picker(&NoNativeParent, &context);
            native_workspace_frame(
                &context,
                &mut workspace,
                egui::vec2(1280.0, 800.0),
                frame,
                vec![],
            );
            frame += 1;
            let Some(ready) = workspace
                .prepare_native_capture(scene, &context, &fixture.path)
                .unwrap()
            else {
                continue;
            };
            let output = replay.join("Long Window");
            match ready {
                ReadyScene::MemoryAlert(alert) => {
                    assert_ne!(scene, Scene::MemoryExtracted);
                    assert_eq!(alert.actions, ["Continue"]);
                    assert!(!output.exists());
                }
                ReadyScene::MemoryExtraction {
                    bytes_written,
                    alert,
                    ..
                } => {
                    assert_eq!(scene, Scene::MemoryExtracted);
                    assert_eq!(bytes_written, LONG_WINDOW_TEXT.len() as u64);
                    assert_eq!(alert.default_button, "Done");
                    assert_eq!(fs::read(output).unwrap(), LONG_WINDOW_TEXT);
                }
                _ => panic!("unexpected capture state"),
            }
            break;
        }
        answers.borrow_mut().take().unwrap()(answer);
        workspace.service_native_picker(&NoNativeParent, &context);
    }
    assert!(workspace.operations.is_idle());
    assert!(!workspace.extraction.open);
}
