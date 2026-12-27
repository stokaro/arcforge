//! The archive window closes while a new archive is made.

use super::*;

/// Start Create and let the worker check, without another frame of the window.
fn checked(window: &mut Window) {
    window.send(FormEvent::Finish);
    let context = window.context.clone();
    for _ in 0..4 {
        window.workspace.service_creation(&NoNativeParent, &context);
        if window.creation().stage == Stage::Checking {
            break;
        }
        finish_job(&mut window.workspace);
    }
    assert_eq!(window.creation().stage, Stage::Checking);
}

fn service(window: &mut Window) {
    let context = window.context.clone();
    window
        .workspace
        .service_native_picker(&NoNativeParent, &context);
}

/// The question says that the archive is not created yet. Whoever pressed
/// Create is asked too, also when nothing else was changed.
#[test]
fn nothing_is_written_under_the_question_about_the_answers() {
    for (label, stays) in [("", true), ("Discard", false)] {
        let mut window = Window::open(&["notes.txt"]);
        window.workspace.new_archive.as_mut().unwrap().touched = false;
        checked(&mut window);
        assert!(window.workspace.hold_window_close());
        service(&mut window);
        assert_eq!(window.asked()[0].question, "Discard the new archive?");
        // The check ends while the question is open.
        finish_job(&mut window.workspace);
        for _ in 0..5 {
            service(&mut window);
        }
        assert_eq!(window.creation().stage, Stage::Checked);
        assert!(!window.path("notes.txt.zip").exists());
        window.answer(label);
        assert_eq!(window.path("notes.txt.zip").exists(), stays);
        assert_eq!(window.workspace.take_window_close_canceled(), stays);
    }
}

/// A new archive whose job waits for the test.
fn writing(window: &mut Window) -> (crate::tests::HeldJobs, crate::jobs::Request) {
    let held = hold_jobs(&mut window.workspace);
    let context = window.context.clone();
    window.send(FormEvent::Finish);
    for _ in 0..8 {
        window.workspace.service_creation(&NoNativeParent, &context);
        if window.workspace.current.is_some() {
            finish_job(&mut window.workspace);
        }
    }
    assert!(window.creation().writing());
    let request = held.try_recv().expect("the job started");
    (held, request)
}

fn end(
    window: &mut Window,
    (held, request): (crate::tests::HeldJobs, crate::jobs::Request),
    result: Result<crate::jobs::Completed, ArchiveError>,
) {
    held.send(crate::jobs::Reply {
        ticket: request.ticket,
        result,
    });
    window.workspace.poll();
}

#[test]
fn closing_the_window_asks_before_it_stops_the_writing() {
    let stop = platform_case("Stop Writing");
    let mut window = Window::open(&["notes.txt"]);
    let held = writing(&mut window);
    assert!(window.workspace.hold_window_close());
    assert!(window.workspace.hold_window_close(), "it is one question");
    service(&mut window);
    let asked = window.asked().clone();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].question, "Stop writing “notes.txt.zip”?");
    assert_eq!(asked[0].labels, [stop.as_str()]);
    assert!(window.workspace.operations.busy(), "it goes on meanwhile");

    // Keep Writing.
    window.answers.lock().unwrap().push_back(String::new());
    service(&mut window);
    assert!(window.workspace.take_window_close_canceled());
    assert!(window.workspace.operations.busy());

    // Stop Writing. The window waits until the job has ended.
    assert!(window.workspace.hold_window_close());
    window.answers.lock().unwrap().push_back(stop);
    service(&mut window);
    assert!(!window.workspace.take_window_close_canceled());
    assert!(window.workspace.hold_window_close());
    assert!(held.1.cancel.is_cancelled());
    end(&mut window, held, Err(ArchiveError::Cancelled));
    assert!(!window.workspace.hold_window_close());
    assert_eq!(window.asked().len(), 2);
}

/// The archive can be finished before anybody answers.
#[test]
fn the_question_about_the_writing_goes_with_the_work() {
    let mut window = Window::open(&["notes.txt"]);
    let held = writing(&mut window);
    assert!(window.workspace.hold_window_close());
    service(&mut window);
    let made = crate::jobs::execute(&held.1, &(Arc::new(|_| {}) as _));
    end(&mut window, held, made);
    // The system takes its alert away, which answers as Cancel does.
    window.answers.lock().unwrap().push_back(String::new());
    service(&mut window);
    assert!(!window.workspace.take_window_close_canceled(), "it closes");
    assert!(window.path("notes.txt.zip").exists());
}

/// Logging out does not wait for a question. The work stops and leaves
/// nothing behind.
#[test]
fn the_end_of_the_session_waits_for_no_question() {
    let mut window = Window::open(&["notes.txt"]);
    window.choose(Step::Compression, key::LEVEL, "Smallest");
    window.workspace.set_session_ending(true);
    assert!(!window.workspace.hold_window_close());

    let mut window = Window::open(&["notes.txt"]);
    let held = writing(&mut window);
    window.workspace.set_session_ending(true);
    assert!(window.workspace.hold_window_close(), "until the job ends");
    service(&mut window);
    assert!(window.asked().is_empty());
    assert!(held.1.cancel.is_cancelled());
    end(&mut window, held, Err(ArchiveError::Cancelled));
    assert!(!window.workspace.hold_window_close());
}

/// Without alerts the window stays once and says why.
#[test]
fn without_a_question_the_second_try_closes_the_window() {
    let mut window = Window::open(&["notes.txt"]);
    window.choose(Step::Compression, key::LEVEL, "Smallest");
    window.workspace.set_native_alerts(Box::new(|_, _| {
        let reason = "no program for alerts".to_owned();
        Box::pin(std::future::ready(NativeAlertAnswer::Unavailable(reason)))
    }));
    assert!(window.workspace.hold_window_close());
    service(&mut window);
    assert!(window.workspace.take_window_close_canceled());
    let error = window.workspace.error.clone().unwrap();
    assert!(error.contains("Close the window again"), "{error}");
    assert!(window.workspace.new_archive.is_some());
    window.workspace.hold_window_close();
    service(&mut window);
    assert!(window.workspace.new_archive.is_none());
}
