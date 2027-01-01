use std::path::Path;
use std::time::{Duration, Instant};

use super::*;

fn limits(running: usize, queued: usize) -> JobLimits {
    JobLimits { running, queued }
}

fn extraction(source: &str, destination: &str) -> Claims {
    Claims::default()
        .read(Path::new(source))
        .write(Path::new(destination))
}

#[test]
fn ids_are_unique_and_grow() {
    let first = JobId::next();
    let second = JobId::next();
    assert!(second > first);
    assert_ne!(first, second);
}

#[test]
fn a_job_passes_through_its_states_and_never_leaves_the_end() {
    use JobEvent::*;
    let mut state = JobState::Queued;
    for (event, expected) in [
        (Start, JobState::Running),
        (AskInput, JobState::WaitingForInput),
        (Answered, JobState::Running),
        (Cancel, JobState::Cancelling),
        // The question it sent before it saw the cancel changes nothing.
        (AskInput, JobState::Cancelling),
        // It had written everything before it looked: it completed.
        (
            Finish(JobOutcome::Completed),
            JobState::Finished(JobOutcome::Completed),
        ),
        // A late cancel leaves it completed.
        (Cancel, JobState::Finished(JobOutcome::Completed)),
    ] {
        state = state.after(event).unwrap();
        assert_eq!(state, expected, "{event:?}");
    }
    for event in [Start, AskInput, Answered, Finish(JobOutcome::Failed)] {
        assert_eq!(
            state.after(event),
            Err(InvalidTransition { from: state, event }),
            "{event:?}"
        );
    }
}

#[test]
fn a_queued_job_ends_at_once_when_canceled_and_cannot_skip_running() {
    assert_eq!(
        JobState::Queued.after(JobEvent::Cancel),
        Ok(JobState::Finished(JobOutcome::Canceled))
    );
    assert!(JobState::Queued.after(JobEvent::AskInput).is_err());
    assert!(JobState::Queued.after(JobEvent::Answered).is_err());
    assert!(JobState::Running.after(JobEvent::Start).is_err());
    assert!(JobState::WaitingForInput.after(JobEvent::AskInput).is_err());
    // A job that could not start fails from the queue.
    assert_eq!(
        JobState::Queued.after(JobEvent::Finish(JobOutcome::Failed)),
        Ok(JobState::Finished(JobOutcome::Failed))
    );
}

#[test]
fn the_scheduler_runs_a_bounded_number_and_refuses_a_full_queue() {
    let mut scheduler = Scheduler::new(limits(2, 3));
    for index in 0..3 {
        scheduler
            .enqueue(
                JobKind::Test,
                "job",
                Claims::default().read(Path::new(&format!("/a/{index}.zip"))),
            )
            .unwrap();
    }
    assert_eq!(
        scheduler.enqueue(JobKind::Test, "one too many", Claims::default()),
        Err(QueueFull { limit: 3 })
    );
    let started = scheduler.start_ready();
    assert_eq!(started.len(), 2);
    assert!(
        scheduler.start_ready().is_empty(),
        "the third waits for a place"
    );
    // A place freed by the first lets the third start.
    let applied = scheduler
        .apply(started[0], JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert!(applied.finished.is_some());
    assert_eq!(scheduler.start_ready().len(), 1);
}

#[test]
fn a_job_that_waits_for_the_user_leaves_its_place_to_another() {
    let mut scheduler = Scheduler::new(limits(1, 10));
    let first = scheduler
        .enqueue(
            JobKind::Extract,
            "first",
            extraction("/a/one.zip", "/out/one"),
        )
        .unwrap();
    let second = scheduler
        .enqueue(
            JobKind::Extract,
            "second",
            extraction("/a/two.zip", "/out/two"),
        )
        .unwrap();
    assert_eq!(scheduler.start_ready(), vec![first]);
    scheduler.apply(first, JobEvent::AskInput).unwrap();
    assert_eq!(scheduler.start_ready(), vec![second]);
    // The answer brings the first back while the second runs: two run now,
    // and nothing more starts until both have left.
    scheduler.apply(first, JobEvent::Answered).unwrap();
    let third = scheduler
        .enqueue(
            JobKind::Test,
            "third",
            Claims::default().read(Path::new("/a/three.zip")),
        )
        .unwrap();
    assert!(scheduler.start_ready().is_empty());
    scheduler
        .apply(first, JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert!(scheduler.start_ready().is_empty(), "the second still runs");
    scheduler
        .apply(second, JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert_eq!(scheduler.start_ready(), vec![third]);
}

#[test]
fn a_requeued_job_waits_for_a_writer_in_its_wider_claim() {
    let mut scheduler = Scheduler::new(limits(2, 4));
    let first = scheduler
        .enqueue(
            JobKind::Extract,
            "first",
            extraction("/a/one.zip", "/out/one"),
        )
        .unwrap();
    let second = scheduler
        .enqueue(
            JobKind::Extract,
            "second",
            extraction("/a/two.zip", "/out/two"),
        )
        .unwrap();
    assert_eq!(scheduler.start_ready(), vec![first, second]);
    scheduler.apply(first, JobEvent::AskInput).unwrap();
    scheduler
        .requeue(first, extraction("/a/one.zip", "/out"))
        .unwrap();
    assert_eq!(scheduler.get(first).unwrap().state, JobState::Queued);
    assert!(scheduler.start_ready().is_empty());

    scheduler
        .apply(second, JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert_eq!(scheduler.start_ready(), vec![first]);
}

#[test]
fn waiting_jobs_are_bounded_too() {
    let mut scheduler = Scheduler::new(limits(1, 10));
    let mut asked = Vec::new();
    for index in 0..3 {
        scheduler
            .enqueue(
                JobKind::Extract,
                "job",
                extraction("/a/source.zip", &format!("/out/{index}")),
            )
            .unwrap();
    }
    for _ in 0..2 {
        let started = scheduler.start_ready();
        assert_eq!(started.len(), 1);
        scheduler.apply(started[0], JobEvent::AskInput).unwrap();
        asked.push(started[0]);
    }
    // One place to run and one more to wait: two jobs wait for answers.
    assert!(scheduler.start_ready().is_empty());
    scheduler.apply(asked[0], JobEvent::Cancel).unwrap();
    scheduler
        .apply(asked[0], JobEvent::Finish(JobOutcome::Canceled))
        .unwrap();
    assert_eq!(scheduler.start_ready().len(), 1);
}

#[test]
fn writers_of_one_path_run_in_order_and_others_overtake_them() {
    let mut scheduler = Scheduler::new(limits(4, 10));
    let into_folder = scheduler
        .enqueue(
            JobKind::Extract,
            "a into out",
            extraction("/a/a.zip", "/out"),
        )
        .unwrap();
    let into_subfolder = scheduler
        .enqueue(
            JobKind::Extract,
            "b into out/b",
            extraction("/a/b.zip", "/out/b"),
        )
        .unwrap();
    let elsewhere = scheduler
        .enqueue(
            JobKind::Extract,
            "c into other",
            extraction("/a/c.zip", "/other"),
        )
        .unwrap();
    let reads_output = scheduler
        .enqueue(
            JobKind::Test,
            "test out/b/x.zip",
            Claims::default().read(Path::new("/out/b/x.zip")),
        )
        .unwrap();
    let readers = scheduler
        .enqueue(
            JobKind::Test,
            "test a.zip",
            Claims::default().read(Path::new("/a/a.zip")),
        )
        .unwrap();
    // The first writer of /out starts; the writer of /out/b and the reader
    // of a file in it wait behind it; the others run beside it, and two
    // readers of one archive do not conflict.
    assert_eq!(
        scheduler.start_ready(),
        vec![into_folder, elsewhere, readers]
    );
    scheduler
        .apply(into_folder, JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert_eq!(scheduler.start_ready(), vec![into_subfolder]);
    scheduler
        .apply(into_subfolder, JobEvent::Finish(JobOutcome::Failed))
        .unwrap();
    assert_eq!(scheduler.start_ready(), vec![reads_output]);
}

#[test]
fn a_write_conflicts_with_a_read_of_the_same_file_in_another_spelling() {
    let save = Claims::default().write(Path::new("/a/./b/../b/archive.zip"));
    let test = Claims::default().read(Path::new("/a/b/archive.zip"));
    assert!(save.conflicts(&test));
    assert!(test.conflicts(&save));
    let other = Claims::default().read(Path::new("/a/b/archive.zip.bak"));
    assert!(!save.conflicts(&other));
    let two_reads = Claims::default().read(Path::new("/a/b/archive.zip"));
    assert!(!two_reads.conflicts(&test));
    if cfg!(any(target_os = "macos", windows)) {
        assert!(save.conflicts(&Claims::default().read(Path::new("/A/B/Archive.ZIP"))));
    }
    let mut scheduler = Scheduler::new(limits(2, 2));
    let reading = scheduler.enqueue(JobKind::Test, "test", test).unwrap();
    scheduler.start_ready();
    assert_eq!(scheduler.conflicting(&save), vec![reading]);
}

#[test]
fn a_cancel_after_the_end_and_events_for_unknown_jobs_change_nothing() {
    let mut scheduler = Scheduler::new(limits(1, 1));
    let id = scheduler
        .enqueue(
            JobKind::Create,
            "new",
            Claims::default().write(Path::new("/new.zip")),
        )
        .unwrap();
    scheduler.start_ready();
    let applied = scheduler
        .apply(id, JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert_eq!(applied.state, JobState::Finished(JobOutcome::Completed));
    assert!(scheduler.cancel(id).is_none());
    assert_eq!(
        scheduler.apply(id, JobEvent::Start).unwrap_err(),
        ScheduleError::Unknown(id)
    );
    assert!(scheduler.is_idle());
    // A queued job that is canceled leaves at once and frees its place.
    let queued = scheduler
        .enqueue(
            JobKind::Create,
            "new",
            Claims::default().write(Path::new("/new.zip")),
        )
        .unwrap();
    let applied = scheduler.cancel(queued).unwrap();
    assert_eq!(applied.state, JobState::Finished(JobOutcome::Canceled));
    assert!(scheduler.is_idle());
}

#[test]
fn titles_are_bounded() {
    let mut scheduler = Scheduler::new(limits(1, 1));
    let id = scheduler
        .enqueue(JobKind::Test, &"x".repeat(10_000), Claims::default())
        .unwrap();
    let title = &scheduler.get(id).unwrap().title;
    assert_eq!(title.chars().count(), 301);
    assert!(title.ends_with('…'));
}

fn sample(phase: &str, done: u64, total: Option<u64>, solid: bool) -> ProgressSample {
    ProgressSample {
        phase: phase.into(),
        done,
        total,
        entry: Some("folder/file.bin".into()),
        solid,
    }
}

#[test]
fn progress_gives_a_time_left_only_when_it_is_measured_and_steady() {
    let start = Instant::now();
    let at = |seconds: f64| start + Duration::from_secs_f64(seconds);
    let mut meter = ProgressMeter::new(start);
    meter.record(at(0.0), sample("Extracting", 0, Some(1000), false));
    meter.record(at(0.5), sample("Extracting", 50, Some(1000), false));
    let early = meter.view(at(0.5));
    assert_eq!(early.fraction, Some(0.05));
    assert_eq!(early.throughput, None, "half a second is too short");
    assert_eq!(early.remaining, None);
    // A steady 100 bytes a second for six seconds.
    for step in 1..=12 {
        let seconds = 0.5 * f64::from(step);
        meter.record(
            at(seconds),
            sample("Extracting", (seconds * 100.0) as u64, Some(1000), false),
        );
    }
    let steady = meter.view(at(6.0));
    assert_eq!(steady.throughput, Some(100));
    let remaining = steady.remaining.unwrap();
    assert!(
        (remaining.as_secs_f64() - 4.0).abs() < 0.01,
        "{remaining:?}"
    );
    assert_eq!(steady.entry.as_deref(), Some("folder/file.bin"));
    assert_eq!(steady.elapsed, Duration::from_secs(6));
}

#[cfg(target_os = "macos")]
#[test]
fn fast_mac_progress_keeps_the_measured_second_and_the_latest_count() {
    let start = Instant::now();
    let mut meter = ProgressMeter::new(start);
    for ms in 0..=6_015 {
        let now = start + Duration::from_millis(ms);
        meter.record(now, sample("Extracting", ms, Some(10_000), false));
        if [999, 1000, 1001, 4999, 5000, 6015].contains(&ms) {
            let view = meter.view(now);
            assert_eq!(view.done, ms);
            assert_eq!(view.throughput, (ms >= 1000).then_some(1000), "{ms}");
            assert_eq!(view.remaining.is_some(), ms >= 5000, "{ms}");
        }
    }
    let now = start + Duration::from_millis(6_016);
    meter.record(now, sample("Extracting", 1, Some(100), false));
    let view = meter.view(now);
    assert_eq!(view.done, 1);
    assert!(view.throughput.is_none() && view.remaining.is_none());
}

#[test]
fn an_unknown_total_a_solid_stream_or_an_uneven_speed_gives_no_time_left() {
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    for (total, solid) in [(None, false), (Some(10_000), true)] {
        let mut meter = ProgressMeter::new(start);
        for second in 0..=8 {
            meter.record(at(second), sample("Extracting", second * 100, total, solid));
        }
        let view = meter.view(at(8));
        assert_eq!(view.throughput, Some(100), "the speed is still measured");
        assert_eq!(view.remaining, None, "{total:?} {solid}");
        assert_eq!(view.fraction.is_some(), total.is_some());
    }
    let mut meter = ProgressMeter::new(start);
    let mut done = 0;
    for second in 0..=8 {
        // Fast, then nearly stopped inside the window of the last five
        // seconds.
        done += match second {
            0 => 0,
            1..=5 => 1000,
            _ => 10,
        };
        meter.record(at(second), sample("Extracting", done, Some(100_000), false));
    }
    assert_eq!(meter.view(at(8)).remaining, None);
}

#[test]
fn a_new_phase_measures_from_its_start() {
    let start = Instant::now();
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    let mut meter = ProgressMeter::new(start);
    for second in 0..=6 {
        meter.record(
            at(second),
            sample("Writing", second * 100, Some(1000), false),
        );
    }
    assert!(meter.view(at(6)).remaining.is_some());
    meter.record(at(7), sample("Checking", 0, Some(1000), false));
    let view = meter.view(at(7));
    assert_eq!(view.phase, "Checking");
    assert_eq!(view.throughput, None);
    assert_eq!(view.remaining, None);
    assert_eq!(view.elapsed, Duration::from_secs(7));
}

#[test]
fn a_long_entry_name_is_cut() {
    let start = Instant::now();
    let mut meter = ProgressMeter::new(start);
    let mut long = sample("Extracting", 1, None, false);
    long.entry = Some("é".repeat(5000));
    meter.record(start, long);
    let entry = meter.view(start).entry.unwrap();
    assert_eq!(entry.chars().count(), 513);
}

#[test]
fn changing_concurrency_keeps_ids_claims_and_running_work() {
    let mut scheduler = Scheduler::new(limits(1, 24));
    scheduler.set_concurrency(JobConcurrency::One);
    let output = Path::new("/out/report.zip");
    let create = scheduler
        .enqueue(JobKind::Create, "pack", Claims::default().write(output))
        .unwrap();
    let test = scheduler
        .enqueue(JobKind::Test, "inspect", Claims::default().read(output))
        .unwrap();
    let extract = scheduler
        .enqueue(
            JobKind::Extract,
            "unpack",
            extraction("/in/b.zip", "/out/b"),
        )
        .unwrap();
    let convert = scheduler
        .enqueue(JobKind::Convert, "convert", Claims::default())
        .unwrap();
    assert_eq!(scheduler.start_ready(), [create]);
    scheduler.set_concurrency(JobConcurrency::Three);
    assert_eq!(scheduler.start_ready(), [extract, convert]);
    assert_eq!(scheduler.get(test).unwrap().state, JobState::Queued);
    scheduler.set_concurrency(JobConcurrency::One);
    assert_eq!(scheduler.limits(), limits(1, 24));
    assert_eq!(
        scheduler
            .apply(create, JobEvent::Finish(JobOutcome::Completed))
            .unwrap()
            .finished
            .unwrap()
            .id,
        create
    );
    assert!(scheduler.start_ready().is_empty());
    assert_eq!(
        scheduler.cancel(convert).unwrap().state,
        JobState::Cancelling
    );
    scheduler
        .apply(extract, JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert!(scheduler.start_ready().is_empty());
    scheduler
        .apply(convert, JobEvent::Finish(JobOutcome::Canceled))
        .unwrap();
    assert_eq!(scheduler.start_ready(), [test]);
    scheduler.set_concurrency(JobConcurrency::Automatic);
    assert_eq!(scheduler.limits(), limits(JobLimits::default_running(), 24));
}

#[test]
fn fixed_concurrency_gives_the_slot_back_without_releasing_paths() {
    let mut scheduler = Scheduler::new(limits(3, 10));
    let out = Path::new("/out");
    let first = scheduler
        .enqueue(JobKind::Extract, "one", Claims::default().write(out))
        .unwrap();
    let second = scheduler
        .enqueue(JobKind::Test, "two", Claims::default())
        .unwrap();
    let later = scheduler
        .enqueue(JobKind::Create, "three", Claims::default().read(out))
        .unwrap();
    scheduler.set_concurrency(JobConcurrency::One);
    assert_eq!(scheduler.start_ready(), [first]);
    scheduler.apply(first, JobEvent::AskInput).unwrap();
    assert_eq!(scheduler.start_ready(), [second]);
    assert_eq!(
        scheduler.apply(first, JobEvent::Answered).unwrap().state,
        JobState::Resuming
    );
    assert_eq!(scheduler.get(first).unwrap().state.label(), "Queued");
    assert!(scheduler.start_ready().is_empty());
    scheduler
        .apply(second, JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert_eq!(scheduler.start_ready(), [first]);
    scheduler.set_concurrency(JobConcurrency::Four);
    assert!(scheduler.start_ready().is_empty());
    scheduler
        .apply(first, JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert_eq!(scheduler.start_ready(), [later]);
}

#[test]
fn shrinking_keeps_a_recheck_eligible_while_other_questions_are_open() {
    let mut scheduler = Scheduler::new(limits(3, 10));
    scheduler.set_concurrency(JobConcurrency::Three);
    let paths = ["/out/one", "/out/two", "/out/three"];
    let ids = paths.map(|path| {
        scheduler
            .enqueue(JobKind::Extract, path, extraction("/data.zip", path))
            .unwrap()
    });
    assert_eq!(scheduler.start_ready(), ids);
    for id in ids {
        scheduler.apply(id, JobEvent::AskInput).unwrap();
    }
    scheduler.set_concurrency(JobConcurrency::One);
    scheduler
        .requeue(ids[0], extraction("/data.zip", paths[0]))
        .unwrap();
    assert_eq!(scheduler.start_ready(), [ids[0]]);
    for id in &ids[1..] {
        assert_eq!(scheduler.get(*id).unwrap().state, JobState::WaitingForInput);
    }
}

#[test]
fn a_direct_start_cannot_bypass_admission_or_revive_a_waiting_worker() {
    let mut scheduler = Scheduler::new(limits(1, 10));
    scheduler.set_concurrency(JobConcurrency::One);
    let first = scheduler
        .enqueue(JobKind::Extract, "first", Claims::default())
        .unwrap();
    let next = scheduler
        .enqueue(JobKind::Create, "next", Claims::default())
        .unwrap();
    assert_eq!(scheduler.start_ready(), [first]);
    assert!(scheduler.apply(next, JobEvent::Start).is_err());
    scheduler.apply(first, JobEvent::AskInput).unwrap();
    assert_eq!(scheduler.start_ready(), [next]);
    scheduler.apply(first, JobEvent::Answered).unwrap();
    assert!(scheduler.apply(first, JobEvent::Start).is_err());
    assert_eq!(scheduler.get(first).unwrap().state, JobState::Resuming);
}

#[test]
fn a_wider_recheck_after_shrinking_can_still_take_its_old_place() {
    let mut scheduler = Scheduler::new(limits(3, 10));
    let ids = ["/out/one", "/b", "/c"].map(|path| {
        scheduler
            .enqueue(JobKind::Extract, path, extraction("/data.zip", path))
            .unwrap()
    });
    assert_eq!(scheduler.start_ready(), ids);
    for id in ids {
        scheduler.apply(id, JobEvent::AskInput).unwrap();
    }
    scheduler.set_concurrency(JobConcurrency::One);
    scheduler
        .requeue(ids[0], extraction("/data.zip", "/out"))
        .unwrap();
    let extra = scheduler
        .enqueue(JobKind::Test, "another", Claims::default())
        .unwrap();
    assert_eq!(scheduler.start_ready(), [ids[0]]);
    scheduler
        .apply(ids[0], JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert!(
        scheduler.start_ready().is_empty(),
        "the extra place ended with the old job"
    );
    scheduler
        .apply(ids[1], JobEvent::Finish(JobOutcome::Canceled))
        .unwrap();
    assert_eq!(scheduler.start_ready(), [extra]);
}

#[test]
fn a_recheck_keeps_its_place_while_another_worker_finishes_after_shrinking() {
    for recheck in ["/out/one", "/out"] {
        let mut scheduler = Scheduler::new(limits(4, 10));
        let [a, b, c, d] = ["/out/one", "/b", "/c", "/out/two"].map(|path| {
            scheduler
                .enqueue(JobKind::Extract, path, extraction("/data.zip", path))
                .unwrap()
        });
        let other = scheduler
            .enqueue(JobKind::Test, "another", Claims::default())
            .unwrap();
        assert_eq!(scheduler.start_ready(), [a, b, c, d]);
        for id in [a, b, c] {
            scheduler.apply(id, JobEvent::AskInput).unwrap();
        }
        scheduler.set_concurrency(JobConcurrency::One);
        scheduler
            .requeue(a, extraction("/data.zip", recheck))
            .unwrap();
        assert!(scheduler.start_ready().is_empty());
        scheduler
            .apply(d, JobEvent::Finish(JobOutcome::Completed))
            .unwrap();
        assert_eq!(scheduler.start_ready(), [a]);
        scheduler
            .apply(a, JobEvent::Finish(JobOutcome::Completed))
            .unwrap();
        assert!(scheduler.start_ready().is_empty());
        scheduler
            .apply(b, JobEvent::Finish(JobOutcome::Canceled))
            .unwrap();
        assert_eq!(scheduler.start_ready(), [other]);
    }
}

#[test]
fn older_writer_can_run_when_both_rechecks_need_its_path() {
    let mut scheduler = Scheduler::new(limits(3, 10));
    let [first, writer, a, b] = ["/out/one", "/out", "/a", "/b"].map(|path| {
        scheduler
            .enqueue(JobKind::Extract, path, extraction("/data.zip", path))
            .unwrap()
    });
    assert_eq!(scheduler.start_ready(), [first, a, b]);
    scheduler.set_concurrency(JobConcurrency::One);
    for id in [a, b] {
        scheduler.apply(id, JobEvent::AskInput).unwrap();
        scheduler
            .requeue(id, extraction("/data.zip", "/out"))
            .unwrap();
    }
    scheduler
        .apply(first, JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    for id in [writer, a, b] {
        assert_eq!(scheduler.start_ready(), [id]);
        scheduler
            .apply(id, JobEvent::Finish(JobOutcome::Completed))
            .unwrap();
    }
}

#[test]
fn a_recheck_can_yield_its_place_to_an_older_writer_above_the_reduced_budget() {
    let mut scheduler = Scheduler::new(limits(4, 10));
    let [first, writer, a, b, c, unrelated] =
        ["/out/one/x", "/out/one", "/out/two", "/b", "/c", "/other"].map(|path| {
            scheduler
                .enqueue(JobKind::Extract, path, extraction("/data.zip", path))
                .unwrap()
        });
    assert_eq!(scheduler.start_ready(), [first, a, b, c]);
    for id in [a, b, c] {
        scheduler.apply(id, JobEvent::AskInput).unwrap();
    }
    scheduler.set_concurrency(JobConcurrency::One);
    scheduler
        .requeue(a, extraction("/data.zip", "/out"))
        .unwrap();
    for (done, next) in [(first, writer), (writer, a)] {
        scheduler
            .apply(done, JobEvent::Finish(JobOutcome::Completed))
            .unwrap();
        assert_eq!(scheduler.start_ready(), [next]);
    }
    scheduler
        .apply(a, JobEvent::Finish(JobOutcome::Completed))
        .unwrap();
    assert!(scheduler.start_ready().is_empty());
    scheduler
        .apply(b, JobEvent::Finish(JobOutcome::Canceled))
        .unwrap();
    assert_eq!(scheduler.start_ready(), [unrelated]);
}
