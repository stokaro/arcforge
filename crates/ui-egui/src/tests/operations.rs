//! Operations that run beside the window (#46). The tests hold each job's
//! request and answer it themselves, so completion, cancellation, questions
//! and the window's own changes can come in any order.

use std::sync::mpsc::{Receiver, Sender};

use arcforge_core::activity::{ActivityKind, ActivityOutcome};
use arcforge_core::archive::MemoryLimit;
use arcforge_core::jobs::{Claims, JobId, JobKind, JobLimits, JobOutcome, JobState};

use super::*;
use crate::jobs::{Reply, Request};
use crate::queue::JobQueue;

/// The requests that started, and where their replies go.
struct Held {
    started: Receiver<(JobId, Request)>,
    replies: Sender<(JobId, Reply)>,
}

impl Held {
    fn next(&self) -> (JobId, Request) {
        self.started.try_recv().expect("a job started")
    }

    fn nothing_started(&self) -> bool {
        self.started.try_recv().is_err()
    }

    /// Do what the job's thread does, and send its reply.
    fn run(&self, (id, request): (JobId, Request), context: &egui::Context) {
        let progress = Arc::default();
        let report = crate::jobs::reporter(&request, &progress, context);
        let result = crate::jobs::complete(&request, &report, &Default::default());
        self.reply(id, &request, result);
    }

    fn reply(
        &self,
        id: JobId,
        request: &Request,
        result: Result<crate::jobs::Completed, ArchiveError>,
    ) {
        let ticket = request.ticket;
        self.replies.send((id, Reply { ticket, result })).unwrap();
    }
}

fn hold_operations(workspace: &mut ArchiveWorkspace, running: usize) -> Held {
    let (queue, started, replies) = JobQueue::for_test(JobLimits { running, queued: 4 });
    workspace.operations.queue = Some(queue);
    Held { started, replies }
}

/// Wait for the window's worker only: a held job runs until the test
/// answers it.
fn finish_worker(workspace: &mut ArchiveWorkspace) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while workspace.current.is_some() {
        workspace.poll();
        assert!(std::time::Instant::now() < deadline, "the worker is stuck");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn three_entries() -> Fixture {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"docs/a.txt", b"first file\n"),
            (b"docs/b.txt", b"second file\n"),
            (b"c.txt", b"third file\n"),
        ]),
    )
    .unwrap();
    fixture
}

fn logged_tests(workspace: &ArchiveWorkspace) -> Vec<ActivityOutcome> {
    workspace
        .activity
        .entries()
        .iter()
        .filter(|(_, entry)| entry.kind == ActivityKind::Test)
        .map(|(_, entry)| entry.outcome)
        .collect()
}

#[test]
fn the_window_stays_usable_while_its_archive_is_tested() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let held = hold_operations(&mut workspace, 2);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let job = held.next();
    assert_eq!(workspace.status, "Testing “fixture.zip”…");
    assert!(workspace.current.is_none(), "the worker is free");
    let state = workspace.toolbar_state();
    assert!(!state.can_test, "one test of an archive at a time");
    assert!(state.can_cancel, "Stop reaches the test");
    assert!(state.can_extract_all);
    assert!(state.can_close);
    workspace.dispatch_command(WorkspaceCommand::SelectAll, &context);
    assert!(workspace.selection_count() > 0, "the list takes commands");

    held.run(job, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.status,
        "Tested “fixture.zip”: all 3 entries are intact."
    );
    assert!(workspace.test_verdict(0).is_some());
    assert!(workspace.operations.is_idle());
    assert!(workspace.toolbar_state().can_test);
    assert_eq!(logged_tests(&workspace), [ActivityOutcome::Completed]);
}

#[test]
fn a_stop_after_the_result_changes_nothing() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let held = hold_operations(&mut workspace, 2);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let (id, request) = held.next();
    let cancel = request.cancel.clone();
    held.run((id, request), &context);
    // The test ended, but the window has not seen it when Stop comes.
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(cancel.is_cancelled(), "Stop reached the job");
    assert!(!workspace.toolbar_state().can_cancel, "Stop was asked once");

    finish_job(&mut workspace);
    assert_eq!(
        workspace.status, "Tested “fixture.zip”: all 3 entries are intact.",
        "the result stands"
    );
    assert!(workspace.test_verdict(0).is_some());
    assert_eq!(logged_tests(&workspace), [ActivityOutcome::Completed]);
    // Nothing is left to stop.
    assert!(!workspace.toolbar_state().can_cancel);
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(
        workspace.status.starts_with("Tested "),
        "{}",
        workspace.status
    );
}

#[test]
fn two_archives_are_tested_at_once_and_each_result_reaches_its_own() {
    let fixture = three_entries();
    let other = fixture.directory.join("other.zip");
    fs::copy(&fixture.path, &other).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let held = hold_operations(&mut workspace, 2);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let first = held.next();

    // Another archive opens while the first is tested, and is tested too.
    workspace.open(other.clone(), &context);
    finish_worker(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    assert!(workspace.toolbar_state().can_test);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let second = held.next();

    held.run(second, &context);
    finish_worker(&mut workspace);
    workspace.poll();
    assert_eq!(
        workspace.status,
        "Tested “other.zip”: all 3 entries are intact."
    );
    assert!(workspace.test_verdict(0).is_some());

    // The first archive's result does not replace the open one's.
    held.run(first, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.status,
        "Tested “fixture.zip”: all 3 entries are intact."
    );
    assert!(
        workspace.test_verdict(0).is_some(),
        "other.zip keeps its own"
    );
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        other.as_path()
    );
    assert_eq!(logged_tests(&workspace).len(), 2);
}

#[test]
fn a_queued_test_that_is_stopped_never_starts() {
    let fixture = three_entries();
    let other = fixture.directory.join("other.zip");
    fs::copy(&fixture.path, &other).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let held = hold_operations(&mut workspace, 1);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let first = held.next();
    workspace.open(other, &context);
    finish_worker(&mut workspace);

    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    assert!(held.nothing_started(), "one job runs at a time");
    assert_eq!(
        workspace.status,
        "“other.zip” waits for the operations before it. Activity lists them."
    );
    assert!(workspace.toolbar_state().can_cancel);
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    workspace.poll();
    assert_eq!(workspace.status, "The test of “other.zip” was canceled.");
    assert!(held.nothing_started(), "the stopped job never ran");

    held.run(first, &context);
    finish_job(&mut workspace);
    assert!(held.nothing_started());
    assert!(
        workspace.test_verdict(0).is_none(),
        "nothing tested other.zip"
    );
    assert_eq!(
        logged_tests(&workspace),
        [ActivityOutcome::Canceled, ActivityOutcome::Completed]
    );
}

#[test]
fn a_save_waits_until_no_operation_reads_the_file() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    let held = hold_operations(&mut workspace, 2);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let job = held.next();

    // An edit while the test runs stays staged; Save waits for the test.
    let row = workspace
        .rows
        .iter()
        .position(|row| row.folder.is_none())
        .unwrap();
    workspace.select_row(row, egui::Modifiers::NONE);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_worker(&mut workspace);
    assert!(workspace.toolbar_state().can_save);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_worker(&mut workspace);
    assert_eq!(
        workspace.error.as_deref(),
        Some("An operation still reads “fixture.zip”. Save again after it ends, or stop it.")
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);

    // The test of the file before the edit ends and says so, but its
    // verdicts do not mark the edited list.
    held.run(job, &context);
    finish_job(&mut workspace);
    assert!(
        workspace.status.starts_with("Tested "),
        "{}",
        workspace.status
    );
    assert!(workspace.test_verdict(0).is_none());

    workspace.error = None;
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_worker(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_ne!(fs::read(&fixture.path).unwrap(), original, "the save wrote");
}

#[test]
fn closing_the_window_stops_its_operations_and_waits_for_them() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let held = hold_operations(&mut workspace, 2);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let (id, request) = held.next();

    assert!(
        workspace.hold_window_close(),
        "the window waits for the test"
    );
    assert!(request.cancel.is_cancelled(), "and stops it");
    assert!(
        workspace.status_bar_visible(),
        "the window shows what it waits for"
    );
    held.reply(id, &request, Err(ArchiveError::Cancelled));
    workspace.poll();
    assert!(!workspace.hold_window_close());
    assert_eq!(logged_tests(&workspace), [ActivityOutcome::Canceled]);
}

#[test]
fn a_test_that_needs_memory_waits_for_the_answer_and_runs_again() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let answers = std::rc::Rc::new(std::cell::RefCell::new(None));
    let presenter = answers.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        crate::answer_from_callback(|callback| {
            *presenter.borrow_mut() = Some(callback);
            Ok(())
        })
    }));
    let held = hold_operations(&mut workspace, 1);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let (id, request) = held.next();
    let gib = 1024 * 1024 * 1024;
    held.reply(
        id,
        &request,
        Err(ArchiveError::MemoryNeeded {
            needed: 2 * gib,
            limit: MemoryLimit::Available { bytes: gib },
        }),
    );
    workspace.poll();
    assert!(workspace.memory_prompt_on_screen());
    assert_eq!(
        workspace.operations.state(id),
        Some(JobState::WaitingForInput),
        "the job waits without its place"
    );
    assert!(!workspace.operations.busy());
    assert!(logged_tests(&workspace).is_empty(), "it has not ended");

    workspace.service_native_picker(&NoNativeParent, &context);
    answers
        .borrow_mut()
        .take()
        .expect("the question is on screen")(NativeAlertAnswer::Action(0));
    workspace.service_native_picker(&NoNativeParent, &context);
    let (again, request) = held.next();
    assert_eq!(again, id, "the same job runs again");
    assert_eq!(workspace.operations.state(id), Some(JobState::Running));
    held.run((again, request), &context);
    finish_job(&mut workspace);
    assert!(workspace.test_verdict(0).is_some());
    assert_eq!(logged_tests(&workspace), [ActivityOutcome::Completed]);
}

#[test]
fn a_declined_memory_question_ends_the_job() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    let held = hold_operations(&mut workspace, 1);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let (id, request) = held.next();
    held.reply(
        id,
        &request,
        Err(ArchiveError::MemoryNeeded {
            needed: 2 << 30,
            limit: MemoryLimit::Available { bytes: 1 << 30 },
        }),
    );
    workspace.poll();
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(!workspace.memory_prompt_on_screen());
    assert!(workspace.operations.is_idle());
    assert!(held.nothing_started());
    assert_eq!(logged_tests(&workspace), [ActivityOutcome::Canceled]);
    assert!(workspace.toolbar_state().can_test);
}

#[test]
fn stopping_a_test_that_waits_for_memory_ends_it_and_its_question() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    // The alert stays on screen: nobody answers it.
    let answers = std::rc::Rc::new(std::cell::RefCell::new(None));
    let presenter = answers.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        crate::answer_from_callback(|callback| {
            *presenter.borrow_mut() = Some(callback);
            Ok(())
        })
    }));
    let held = hold_operations(&mut workspace, 1);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let (id, request) = held.next();
    held.reply(
        id,
        &request,
        Err(ArchiveError::MemoryNeeded {
            needed: 2 << 30,
            limit: MemoryLimit::Available { bytes: 1 << 30 },
        }),
    );
    workspace.poll();
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(answers.borrow().is_some(), "the question is on screen");
    assert_eq!(
        workspace.operations.state(id),
        Some(JobState::WaitingForInput)
    );

    // Stop in the status bar or in Activity. No thread runs the job, so
    // the queue answers for it.
    workspace.stop_operation(id);
    workspace.poll();
    assert_eq!(workspace.operations.state(id), None, "the job ended");
    assert_eq!(logged_tests(&workspace), [ActivityOutcome::Canceled]);
    // A native alert cannot be taken back: it stays until it is answered,
    // and no second one opens over it. Continue then runs nothing.
    assert!(workspace.memory_prompt_on_screen());
    answers
        .borrow_mut()
        .take()
        .expect("the question is still on screen")(NativeAlertAnswer::Action(0));
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(!workspace.memory_prompt_on_screen());
    assert!(
        held.nothing_started(),
        "the stopped test does not run again"
    );
    assert!(!workspace.hold_window_close());
    assert_eq!(logged_tests(&workspace), [ActivityOutcome::Canceled]);
    assert!(workspace.toolbar_state().can_test);
}

#[test]
fn escape_closes_the_sheet_before_it_stops_the_test() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let held = hold_operations(&mut workspace, 2);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let (_id, request) = held.next();
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    assert!(workspace.extraction.open);
    let size = egui::vec2(1100.0, 680.0);
    let escape = || archive_key(egui::Key::Escape, egui::Modifiers::NONE);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    native_workspace_frame(&context, &mut workspace, size, 1, escape());
    assert!(!workspace.extraction.open, "Escape closed the sheet");
    assert!(!request.cancel.is_cancelled(), "and left the test running");
    native_workspace_frame(&context, &mut workspace, size, 2, escape());
    assert!(
        request.cancel.is_cancelled(),
        "with nothing else to close, Escape stops the test"
    );
}

#[test]
fn a_test_asked_to_stop_asks_no_memory_question() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = asked.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        count.set(count.get() + 1);
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    let held = hold_operations(&mut workspace, 1);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let (id, request) = held.next();
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert_eq!(workspace.operations.state(id), Some(JobState::Cancelling));
    // The run stopped for memory before it saw the stop.
    held.reply(
        id,
        &request,
        Err(ArchiveError::MemoryNeeded {
            needed: 2 << 30,
            limit: MemoryLimit::Available { bytes: 1 << 30 },
        }),
    );
    workspace.poll();
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(asked.get(), 0, "nothing is asked");
    assert_eq!(workspace.operations.state(id), None);
    assert!(held.nothing_started(), "the test does not run again");
    assert!(!workspace.hold_window_close());
    assert_eq!(logged_tests(&workspace), [ActivityOutcome::Canceled]);
}

#[test]
fn stop_of_the_workers_job_leaves_the_test_running() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let held = hold_operations(&mut workspace, 1);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let (id, request) = held.next();
    // The worker runs something of its own, such as a listing export.
    workspace.current = Some(crate::jobs::Ticket {
        generation: workspace.generation,
        request: u64::MAX,
    });
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(
        !request.cancel.is_cancelled(),
        "Stop reached the worker's job, not the test"
    );
    assert_eq!(workspace.operations.state(id), Some(JobState::Running));
    workspace.current = None;
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(
        request.cancel.is_cancelled(),
        "with the worker free, Stop reaches the test"
    );
}

/// The queue alone: what starts, in which order, and what a question,
/// a stop and an end do to the others.
mod queue {
    use super::*;

    fn request(document: &Arc<PreparedDocument>, request: u64) -> Request {
        Request {
            ticket: crate::jobs::Ticket {
                generation: 1,
                request,
            },
            order: Default::default(),
            cancel: CancellationToken::new(),
            task: crate::jobs::Task::Integrity {
                document: Arc::clone(document),
                hash_entry: None,
            },
            zip_write_profile: Default::default(),
            edition: arcforge_core::BuildVariant::Full.into(),
        }
    }

    fn reads(path: &str) -> Claims {
        Claims::default().read(std::path::Path::new(path))
    }

    use arcforge_core::jobs::JobConcurrency;

    #[test]
    fn closing_after_stop_replies_once_for_a_deferred_retry() {
        let document = Fixture::new(b"a.txt").document();
        let (mut queue, started, _) = JobQueue::for_test(JobLimits::default());
        queue.set_concurrency(JobConcurrency::One);
        let first = queue
            .submit(
                JobKind::Test,
                "first",
                reads("/a.zip"),
                request(&document, 1),
            )
            .unwrap();
        let second = queue
            .submit(
                JobKind::Test,
                "second",
                reads("/b.zip"),
                request(&document, 2),
            )
            .unwrap();
        assert_eq!(started.try_recv().unwrap().0, first);
        queue.waits(first);
        assert_eq!(started.try_recv().unwrap().0, second);
        queue.rerun(first, request(&document, 1));
        queue.cancel(first);
        queue.cancel_all();
        let ended = queue.poll();
        assert_eq!(ended.len(), 1);
        assert_eq!(ended[0].0, first);
        assert!(matches!(ended[0].1.result, Err(ArchiveError::Cancelled)));
        assert!(started.try_recv().is_err());
    }

    #[test]
    fn fixed_concurrency_preserves_a_retry_over_a_change_of_limit() {
        let document = Fixture::new(b"a.txt").document();
        let (mut queue, started, _) = JobQueue::for_test(JobLimits::default());
        queue.set_concurrency(JobConcurrency::One);
        let first = queue
            .submit(
                JobKind::Test,
                "first",
                reads("/a.zip"),
                request(&document, 1),
            )
            .unwrap();
        let second = queue
            .submit(
                JobKind::Test,
                "next",
                reads("/b.zip"),
                request(&document, 2),
            )
            .unwrap();
        assert_eq!(started.try_recv().unwrap().0, first);
        queue.waits(first);
        assert_eq!(started.try_recv().unwrap().0, second);
        queue.rerun(first, request(&document, 1));
        assert_eq!(queue.state(first), Some(JobState::Resuming));
        assert!(started.try_recv().is_err());
        queue.set_concurrency(JobConcurrency::Two);
        assert_eq!(started.try_recv().unwrap().0, first);
        assert_eq!(queue.state(second), Some(JobState::Running));
        assert!(started.try_recv().is_err());
    }

    #[test]
    fn fixed_concurrency_holds_a_review_answer_until_a_slot_opens_or_stop() {
        use arcforge_core::archive::{
            ExtractionLimits, ExtractionOptions, ExtractionSelection, ReviewAnswer,
            preview_extraction,
        };
        let fixture = Fixture::new(b"a.txt");
        let document = fixture.document();
        for stop in [false, true] {
            let (mut queue, started, _) = JobQueue::for_test(JobLimits::default());
            queue.set_concurrency(JobConcurrency::One);
            let first = queue
                .submit(
                    JobKind::Extract,
                    "first",
                    reads("/a.zip"),
                    request(&document, 1),
                )
                .unwrap();
            let cancel = started.try_recv().unwrap().1.cancel;
            let second = queue
                .submit(
                    JobKind::Test,
                    "next",
                    reads("/b.zip"),
                    request(&document, 2),
                )
                .unwrap();
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            let preview = preview_extraction(
                &document.snapshot,
                &ExtractionSelection::All,
                &fixture.directory.join("extracted"),
                &ExtractionOptions::default(),
                &ExtractionLimits::default(),
                &cancel,
            )
            .unwrap();
            queue.report(
                first,
                crate::held_extraction::pending_review(preview, send.clone()),
            );
            assert!(queue.poll().is_empty());
            drop(queue.take_report(first));
            assert_eq!(started.try_recv().unwrap().0, second);
            let answer = ReviewAnswer::Extract(ExtractionOptions::default());
            assert!(queue.answer_review(
                first,
                send,
                ReviewAnswer::Extract(ExtractionOptions::default())
            ));
            assert_eq!(queue.state(first), Some(JobState::Resuming));
            assert!(receive.try_recv().is_err());
            if stop {
                queue.cancel(first);
                assert!(cancel.is_cancelled());
            }
            queue.end(second, JobOutcome::Completed);
            if stop {
                assert!(matches!(
                    receive.try_recv(),
                    Err(std::sync::mpsc::TryRecvError::Disconnected)
                ));
                assert_eq!(queue.state(first), Some(JobState::Cancelling));
            } else {
                assert_eq!(receive.try_recv().unwrap(), answer);
                assert_eq!(queue.state(first), Some(JobState::Running));
                assert!(started.try_recv().is_err(), "resume the original worker");
            }
        }
    }

    #[test]
    fn a_job_that_waits_for_the_user_gives_its_place_to_the_next() {
        let document = Fixture::new(b"a.txt").document();
        let (mut queue, started, _) = JobQueue::for_test(JobLimits {
            running: 1,
            queued: 4,
        });
        let first = queue
            .submit(
                JobKind::Test,
                "first",
                reads("/a.zip"),
                request(&document, 1),
            )
            .unwrap();
        let second = queue
            .submit(
                JobKind::Test,
                "second",
                reads("/b.zip"),
                request(&document, 2),
            )
            .unwrap();
        assert_eq!(started.try_recv().unwrap().0, first);
        assert!(started.try_recv().is_err(), "one at a time");
        assert_eq!(queue.state(second), Some(JobState::Queued));

        queue.waits(first);
        assert_eq!(started.try_recv().unwrap().0, second);
        queue.rerun(first, request(&document, 1));
        assert_eq!(started.try_recv().unwrap().0, first, "it kept its place");
        assert_eq!(queue.state(first), Some(JobState::Running));
    }

    #[test]
    fn a_stopped_queued_job_ends_at_once_and_never_starts() {
        let document = Fixture::new(b"a.txt").document();
        let (mut queue, started, _) = JobQueue::for_test(JobLimits {
            running: 1,
            queued: 4,
        });
        let first = queue
            .submit(
                JobKind::Test,
                "first",
                reads("/a.zip"),
                request(&document, 1),
            )
            .unwrap();
        let second = queue
            .submit(
                JobKind::Test,
                "second",
                reads("/b.zip"),
                request(&document, 2),
            )
            .unwrap();
        started.try_recv().unwrap();
        queue.cancel(second);
        let replies = queue.poll();
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].0, second);
        assert!(matches!(replies[0].1.result, Err(ArchiveError::Cancelled)));
        queue.end(second, JobOutcome::Canceled);
        queue.end(first, JobOutcome::Completed);
        assert!(started.try_recv().is_err(), "the stopped job never ran");
        assert!(queue.is_idle());
        // A stop after the end changes nothing.
        queue.cancel(first);
        assert!(queue.poll().is_empty());
        assert_eq!(queue.state(first), None);
    }

    #[test]
    fn a_full_queue_refuses_the_next_job() {
        let document = Fixture::new(b"a.txt").document();
        let (mut queue, _started, _) = JobQueue::for_test(JobLimits {
            running: 1,
            queued: 1,
        });
        for (index, path) in ["/a.zip", "/b.zip"].into_iter().enumerate() {
            queue
                .submit(
                    JobKind::Test,
                    path,
                    reads(path),
                    request(&document, index as u64),
                )
                .unwrap();
        }
        let refused = queue
            .submit(JobKind::Test, "c", reads("/c.zip"), request(&document, 3))
            .unwrap_err();
        assert!(refused.to_string().contains('1'), "{refused}");
    }

    #[test]
    fn writers_of_one_folder_run_in_turn() {
        let document = Fixture::new(b"a.txt").document();
        let (mut queue, started, _) = JobQueue::for_test(JobLimits {
            running: 2,
            queued: 4,
        });
        let write = |path: &str| Claims::default().write(std::path::Path::new(path));
        let first = queue
            .submit(
                JobKind::Extract,
                "first",
                write("/out"),
                request(&document, 1),
            )
            .unwrap();
        let second = queue
            .submit(
                JobKind::Extract,
                "second",
                write("/out/sub"),
                request(&document, 2),
            )
            .unwrap();
        let third = queue
            .submit(
                JobKind::Test,
                "third",
                reads("/c.zip"),
                request(&document, 3),
            )
            .unwrap();
        assert_eq!(started.try_recv().unwrap().0, first);
        assert_eq!(started.try_recv().unwrap().0, third, "others overtake");
        assert!(started.try_recv().is_err());
        assert_eq!(queue.state(second), Some(JobState::Queued));
        queue.end(first, JobOutcome::Completed);
        assert_eq!(started.try_recv().unwrap().0, second);
    }
}

#[test]
fn the_activity_window_lists_a_running_test_first_and_stops_it() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let held = hold_operations(&mut workspace, 2);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let (id, request) = held.next();
    workspace.open_activity(None);
    let form = workspace
        .form(crate::forms::FormWindow::Activity, &context)
        .expect("the window is open");
    let row = &form.pages[0].rows[0];
    let arcforge_form::Control::Table(table) = &row.control else {
        panic!("the list is a table");
    };
    let listed = &table.rows[0];
    assert_eq!(listed.cells[1], "Test");
    assert_eq!(listed.cells[2], "fixture.zip");
    assert_eq!(listed.cells[3], "Running…");
    let stop = table
        .buttons
        .iter()
        .find(|button| button.title == "Stop")
        .expect("a Stop button");
    assert!(!stop.enabled, "nothing is selected yet");

    let event = arcforge_form::FormEvent::TableButton {
        row: row.key,
        button: stop.key,
        item: Some(listed.key),
    };
    workspace.apply_form_event(crate::forms::FormWindow::Activity, event, &context);
    assert!(request.cancel.is_cancelled());
    assert_eq!(workspace.operations.state(id), Some(JobState::Cancelling));
    held.reply(id, &request, Err(ArchiveError::Cancelled));
    workspace.poll();
    let form = workspace
        .form(crate::forms::FormWindow::Activity, &context)
        .unwrap();
    let arcforge_form::Control::Table(table) = &form.pages[0].rows[0].control else {
        panic!("the list is a table");
    };
    assert_eq!(
        table.rows.len(),
        1,
        "the log entry replaced the running row"
    );
    assert_eq!(table.rows[0].cells[1], "Test");
    assert_ne!(table.rows[0].key, listed.key);
}

/// Extractions (#46) that the test runs or answers itself.
mod extractions {
    use super::*;
    use crate::tests::{hold_jobs, start_default_extraction};

    /// Fill the sheet to extract everything into `folder`: a new folder,
    /// or an existing one.
    fn extract_into(
        workspace: &mut ArchiveWorkspace,
        folder: &std::path::Path,
        new: bool,
        context: &egui::Context,
    ) {
        if new {
            let parent = folder.parent().unwrap().to_path_buf();
            workspace.review_extraction_parent(ExtractionScope::All, parent, false);
            workspace.extraction.placement = Placement::NewDirectory;
            workspace.extraction.name_input =
                folder.file_name().unwrap().to_string_lossy().into_owned();
            workspace.extraction.destination = folder.to_path_buf();
        } else {
            workspace.review_extraction_parent(ExtractionScope::All, folder.to_path_buf(), false);
            workspace.extraction.placement = Placement::ExistingDirectory;
        }
        workspace.extraction.placement_chosen = true;
        start_default_extraction(workspace, context);
    }

    fn logged_extractions(workspace: &ArchiveWorkspace) -> Vec<ActivityOutcome> {
        workspace
            .activity
            .entries()
            .iter()
            .filter(|(_, entry)| entry.kind == ActivityKind::Extract)
            .map(|(_, entry)| entry.outcome)
            .collect()
    }

    #[test]
    fn memory_questions_of_two_operations_are_asked_in_turn() {
        let fixture = three_entries();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        let asked = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = asked.clone();
        workspace.set_native_alerts(Box::new(move |_, _| {
            count.set(count.get() + 1);
            Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
        }));
        let held = hold_jobs(&mut workspace);
        workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
        let test = held.try_recv().expect("the test started");
        let test_id = held.job(test.ticket);
        let folder = fixture.directory.join("out");
        extract_into(&mut workspace, &folder, true, &context);
        let extraction = held.try_recv().expect("the extraction started");
        let memory = || {
            Err(ArchiveError::MemoryNeeded {
                needed: 2 << 30,
                limit: MemoryLimit::Available { bytes: 1 << 30 },
            })
        };
        held.send(Reply {
            ticket: test.ticket,
            result: memory(),
        });
        workspace.poll();
        held.send(Reply {
            ticket: extraction.ticket,
            result: memory(),
        });
        workspace.poll();
        assert_eq!(
            workspace.operations.state(test_id),
            Some(JobState::WaitingForInput),
            "the second question did not replace the first"
        );

        workspace.service_native_picker(&NoNativeParent, &context);
        assert_eq!(asked.get(), 1);
        assert_eq!(
            workspace.operations.state(test_id),
            None,
            "the declined test ended"
        );
        assert!(
            workspace.memory_prompt_on_screen(),
            "the extraction's question waits for its turn"
        );
        workspace.service_native_picker(&NoNativeParent, &context);
        assert_eq!(asked.get(), 2, "then the extraction asks");
        assert!(!workspace.memory_prompt_on_screen());
        assert!(workspace.operations.is_idle());
        assert!(workspace.toolbar_state().can_test);
        assert!(!folder.exists(), "nothing was written");
    }

    #[test]
    fn a_flattened_single_folder_claims_the_whole_folder() {
        let fixture = Fixture::new(b"unused.txt");
        fs::write(
            &fixture.path,
            stored_zip_entries(&[(b"docs/a.txt", b"first\n"), (b"docs/b.txt", b"second\n")]),
        )
        .unwrap();
        let out = fixture.directory.join("out");
        fs::create_dir(&out).unwrap();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.extraction_defaults.flatten = true;
        let held = hold_jobs(&mut workspace);
        extract_into(&mut workspace, &out, false, &context);
        let _extraction = held.try_recv().expect("the extraction started");
        let queue = workspace.operations.queue.as_ref().unwrap();
        assert!(
            !queue
                .conflicting(&Claims::default().write(&out.join("a.txt")))
                .is_empty(),
            "a.txt lands directly in the folder"
        );
    }

    #[test]
    fn a_second_extraction_moves_the_first_to_the_background() {
        let fixture = three_entries();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        let held = hold_jobs(&mut workspace);
        let first_folder = fixture.directory.join("first");
        extract_into(&mut workspace, &first_folder, true, &context);
        let first = held.try_recv().expect("the first extraction started");
        assert!(matches!(first.task, Task::Extract { .. }));
        assert!(workspace.current.is_none(), "the worker stays free");
        assert!(workspace.toolbar_state().can_extract_all);

        // Extract again: the first goes on without the sheet.
        workspace.close_extraction_sheet();
        workspace.dispatch_command(WorkspaceCommand::ExtractAll, &context);
        assert_eq!(
            workspace.status,
            "The extraction goes on in the background. Activity lists it."
        );
        assert!(matches!(
            workspace.extraction.state,
            ExtractionState::Editing
        ));
        workspace.native_picker_request = None;
        let second_folder = fixture.directory.join("second");
        extract_into(&mut workspace, &second_folder, true, &context);
        let second = held.try_recv().expect("the second runs beside the first");
        assert_eq!(workspace.operations.rows().len(), 2);

        held.run(&first, &context);
        workspace.poll();
        assert!(
            workspace.status.starts_with("Extracted 3 files"),
            "{}",
            workspace.status
        );
        assert!(
            matches!(workspace.extraction.state, ExtractionState::Running { .. }),
            "the sheet keeps the second"
        );
        held.run(&second, &context);
        workspace.poll();
        assert!(matches!(
            &workspace.extraction.state,
            ExtractionState::Finished(Ok(report)) if report.status == ExtractionStatus::Completed
        ));
        for folder in [&first_folder, &second_folder] {
            assert_eq!(fs::read(folder.join("c.txt")).unwrap(), b"third file\n");
        }
        assert_eq!(
            logged_extractions(&workspace),
            [ActivityOutcome::Completed, ActivityOutcome::Completed]
        );
        assert!(workspace.operations.is_idle());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_an_unknown_total_shows_only_written_bytes_until_the_job_knows_its_size() {
        let fixture = three_entries();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.set_native_extraction_progress_attached(true);
        let held = hold_jobs(&mut workspace);
        let out = fixture.directory.join("out");
        extract_into(&mut workspace, &out, true, &context);
        let request = held.try_recv().unwrap();
        let job = held.job(request.ticket);
        for (written, total, fraction) in [(7, 0, None), (8, 32, Some(250)), (9, 0, None)] {
            workspace.operations.queue.as_ref().unwrap().report(
                job,
                jobs::JobProgress::Extraction(ExtractionProgress {
                    phase: ExtractionPhase::Extracting,
                    completed_entries: 0,
                    total_entries: 0,
                    bytes_written: written,
                    total_bytes: total,
                    current_entry: Some(0),
                }),
            );
            workspace.poll();
            let sheet = workspace.native_extraction_progress().unwrap();
            assert_eq!(sheet.fraction, fraction);
            assert!(sheet.can_background && sheet.can_cancel);
            let meter = workspace
                .operations
                .queue
                .as_ref()
                .unwrap()
                .running_progress(job, request.ticket)
                .unwrap();
            let line = crate::operations::progress_text(meter);
            assert_eq!(line.contains('%'), fraction.is_some(), "{line}");
            assert!(line.contains(&format!("{written} B")), "{line}");
            if total == 0 {
                assert_eq!(sheet.counts, Some(format!("{written} B")));
                assert!(meter.remaining.is_none() && meter.total.is_none());
                assert!(!line.contains("left") && !sheet.phase.contains("left"));
            }
        }
        let sheet = workspace.native_extraction_progress().unwrap();
        workspace.background_native_extraction_progress(sheet.serial, &context);
        assert!(workspace.native_extraction_progress().is_none());
        assert_eq!(workspace.operations.rows()[0].id, job);
        assert!(!request.cancel.is_cancelled());
        held.run(&request, &context);
        workspace.poll();
        assert_eq!(logged_extractions(&workspace), [ActivityOutcome::Completed]);
        assert_eq!(fs::read(out.join("c.txt")).unwrap(), b"third file\n");
    }

    #[test]
    fn the_native_progress_action_releases_the_archive_window_and_keeps_the_job() {
        let fixture = three_entries();
        let source = fs::read(&fixture.path).unwrap();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.set_native_extraction_progress_attached(true);
        let held = hold_jobs(&mut workspace);
        let out = fixture.directory.join("out");
        extract_into(&mut workspace, &out, true, &context);
        let request = held.try_recv().expect("the write has started");
        let progress = workspace.native_extraction_progress().unwrap();
        let job = workspace.operations.rows()[0].id;
        assert!(progress.can_background);
        workspace.background_native_extraction_progress(progress.serial.wrapping_sub(1), &context);
        assert!(workspace.native_extraction_progress().is_some());

        workspace.background_native_extraction_progress(progress.serial, &context);
        assert!(workspace.native_extraction_progress().is_none());
        assert!(!workspace.extraction.open);
        assert_eq!(workspace.operations.rows()[0].id, job);
        assert!(workspace.toolbar_state().can_open);
        workspace.close(&context);
        assert!(workspace.document.is_none());
        assert!(!request.cancel.is_cancelled());

        held.run(&request, &context);
        workspace.poll();
        assert!(workspace.status.starts_with("Extracted 3 files"));
        assert_eq!(logged_extractions(&workspace), [ActivityOutcome::Completed]);
        assert!(workspace.operations.is_idle());
        assert!(!workspace.extraction.open);
        assert_eq!(fs::read(out.join("c.txt")).unwrap(), b"third file\n");
        assert_eq!(fs::read(&fixture.path).unwrap(), source);
    }

    #[test]
    fn closing_the_window_waits_for_a_background_extraction_to_stop() {
        let fixture = three_entries();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.set_native_extraction_progress_attached(true);
        let held = hold_jobs(&mut workspace);
        extract_into(
            &mut workspace,
            &fixture.directory.join("out"),
            true,
            &context,
        );
        let request = held.try_recv().expect("the write has started");
        let serial = workspace.native_extraction_progress().unwrap().serial;
        workspace.background_native_extraction_progress(serial, &context);
        assert!(workspace.hold_window_close());
        assert!(request.cancel.is_cancelled());
        assert!(!workspace.extraction.open);

        held.send(Reply {
            ticket: request.ticket,
            result: Err(ArchiveError::Cancelled),
        });
        workspace.poll();
        assert!(!workspace.hold_window_close());
        assert_eq!(logged_extractions(&workspace), [ActivityOutcome::Canceled]);
    }

    #[test]
    fn extractions_into_one_folder_run_one_after_the_other() {
        let fixture = three_entries();
        let out = fixture.directory.join("out");
        fs::create_dir(&out).unwrap();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        let held = hold_jobs(&mut workspace);
        extract_into(&mut workspace, &out, false, &context);
        let first = held.try_recv().expect("the first extraction started");

        workspace.close_extraction_sheet();
        workspace.dispatch_command(WorkspaceCommand::ExtractAll, &context);
        workspace.native_picker_request = None;
        extract_into(&mut workspace, &out, false, &context);
        assert!(held.try_recv().is_err(), "the second waits for the folder");
        assert_eq!(
            workspace.status,
            "The extraction of “fixture.zip” waits for the operations before it."
        );

        held.run(&first, &context);
        workspace.poll();
        let second = held.try_recv().expect("the second starts after the first");
        assert!(matches!(second.task, Task::Extract { .. }));
        held.send(Reply {
            ticket: second.ticket,
            result: Err(ArchiveError::Cancelled),
        });
        workspace.poll();
        assert!(workspace.operations.is_idle());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_close_keeps_an_already_finished_extraction_and_the_other_window_running() {
        let context = egui::Context::default();
        let first = three_entries();
        let second = three_entries();
        let mut closing = opened_workspace(&first, &context);
        let mut other = opened_workspace(&second, &context);
        let jobs = hold_jobs(&mut closing);
        let others = hold_jobs(&mut other);
        let out = first.directory.join("out");
        extract_into(&mut closing, &out, true, &context);
        extract_into(&mut other, &second.directory.join("out"), true, &context);
        let request = jobs.try_recv().unwrap();
        let independent = others.try_recv().unwrap();

        // The worker has published the files, but the window has not polled yet.
        jobs.run(&request, &context);
        assert_eq!(fs::read(out.join("c.txt")).unwrap(), b"third file\n");
        assert!(closing.hold_window_close());
        assert!(closing.hold_window_close());
        assert!(!independent.cancel.is_cancelled());
        closing.poll();
        assert!(!closing.hold_window_close());
        assert_eq!(logged_extractions(&closing), [ActivityOutcome::Completed]);
        assert_eq!(fs::read(out.join("c.txt")).unwrap(), b"third file\n");
        others.run(&independent, &context);
        other.poll();
        assert_eq!(logged_extractions(&other), [ActivityOutcome::Completed]);
    }

    #[test]
    fn closing_the_window_stops_an_extraction_and_waits_for_it() {
        let fixture = three_entries();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        let held = hold_jobs(&mut workspace);
        extract_into(
            &mut workspace,
            &fixture.directory.join("out"),
            true,
            &context,
        );
        let request = held.try_recv().expect("the extraction started");
        workspace.close_extraction_sheet();

        assert!(workspace.hold_window_close());
        assert!(request.cancel.is_cancelled(), "Stop reached the job");
        assert!(
            workspace.extraction.open,
            "the sheet shows what the window waits for"
        );
        assert!(matches!(
            workspace.extraction.state,
            ExtractionState::Running {
                cancel_requested: true,
                ..
            }
        ));
        held.send(Reply {
            ticket: request.ticket,
            result: Ok(Completed::Extraction(Box::new(
                crate::tests::extraction_report(ExtractionStatus::Cancelled),
            ))),
        });
        workspace.poll();
        assert!(!workspace.hold_window_close());
        assert_eq!(logged_extractions(&workspace), [ActivityOutcome::Canceled]);
    }
}

/// A reviewed conversion runs as a queued operation beside the window
/// (#46): the archive can be tested meanwhile, Stop reaches it, and its end
/// goes to the status line and the activity log.
#[test]
fn a_conversion_runs_beside_the_window_and_stop_reaches_it() {
    let fixture = three_entries();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Action(0)))
    }));
    let held = crate::tests::hold_jobs(&mut workspace);
    let convert = |workspace: &mut ArchiveWorkspace, output: &std::path::Path| {
        workspace.conversion_destination_picked(Some(output.to_path_buf()), None, &context);
        finish_worker(workspace);
        assert!(workspace.conversion.reviewing());
        workspace.service_conversion_review(&NoNativeParent, &context);
    };

    let output = fixture.directory.join("converted.tar");
    convert(&mut workspace, &output);
    let request = held.try_recv().expect("the conversion started");
    assert!(matches!(request.task, Task::ConvertArchive(_)));
    assert!(workspace.current.is_none(), "the worker stays free");
    assert_eq!(workspace.status, "Converting “fixture.zip”…");
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let test = held.try_recv().expect("the test runs beside it");
    held.run(&test, &context);
    held.run(&request, &context);
    workspace.poll();
    assert!(
        workspace.status.starts_with("Converted to “converted.tar”"),
        "{}",
        workspace.status
    );
    assert!(output.exists());

    let second = fixture.directory.join("again.tar");
    convert(&mut workspace, &second);
    let request = held.try_recv().expect("the second conversion started");
    assert!(workspace.toolbar_state().can_cancel);
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(request.cancel.is_cancelled());
    held.send(Reply {
        ticket: request.ticket,
        result: Err(ArchiveError::Cancelled),
    });
    workspace.poll();
    assert_eq!(workspace.status, "Conversion canceled.");
    assert!(workspace.operations.is_idle());
    let outcomes: Vec<ActivityOutcome> = workspace
        .activity
        .entries()
        .iter()
        .filter(|(_, entry)| entry.kind == ActivityKind::Convert)
        .map(|(_, entry)| entry.outcome)
        .collect();
    assert_eq!(
        outcomes,
        [ActivityOutcome::Completed, ActivityOutcome::Canceled]
    );
}
