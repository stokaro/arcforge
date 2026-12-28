use super::{
    ChildGuard, Duration, File, Instant, Path, Result, Stdio, Value, capture_mac_window,
    file_sha256, fs, json, read_json,
};
use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Command};
use std::sync::mpsc::{Receiver, channel};

const TIMEOUT: Duration = Duration::from_secs(12);
const TOLERANCE: f64 = 1.0;
/// egui ends a trackpad gesture when no wheel event arrives for a second
/// (`RESTING_FINGER_TIMEOUT` in egui's wheel state), and then smooths the
/// next move over several frames. Events of one gesture must come sooner.
const GESTURE_GAP: f64 = 0.9;
/// A gesture with a late event tests the runner, not ArcForge. Repeat it
/// this many times before the check fails.
const GESTURE_ATTEMPTS: usize = 3;
/// A move far past either edge, to return the outline to an edge.
const TO_EDGE: i32 = 16_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    Top,
    Bottom,
    ReachingTop,
    ReachingBottom,
    ReverseFromTop,
    ReverseFromBottom,
    Hold,
}

pub(super) fn capture(
    root: &Path,
    binary: &Path,
    directory: &Path,
    helper: &Result<std::path::PathBuf>,
    evidence: &mut Value,
) -> Result<()> {
    if evidence["display_configuration"]["after_helper_exit"]["can_post_quartz_events"] != true {
        evidence["outline_scroll"] = json!({
            "status": "blocked",
            "reason": "the desktop observer did not confirm Quartz event posting",
        });
        return Err("the requested outline test needs Quartz event posting".into());
    }

    let directory = directory.join("outline-scroll");
    fs::create_dir(&directory)?;
    let fixture = directory.join("workspace-scroll.zip");
    crate::run(
        Command::new("python3")
            .arg(root.join("scripts/generate_ui_fixture.py"))
            .arg(&fixture)
            .arg("--long-outline"),
    )?;
    let hash = file_sha256(&fixture)?;
    let client = directory.join("client");
    let mut child = ChildGuard(
        Command::new(binary)
            .arg("--capture-native")
            .arg(&client)
            .arg("--")
            .arg(&fixture)
            .env("ARCFORGE_CAPTURE_OUTLINE_SCROLL", "1")
            .stdin(Stdio::null())
            .stdout(File::create(directory.join("app.stdout.log"))?)
            .stderr(File::create(directory.join("app.stderr.log"))?)
            .spawn()?,
    );
    let ready = wait_frame(&client, &mut child, 0)?;
    let pid = child.0.id();
    let window = ready["window_id"]
        .as_u64()
        .and_then(|id| u32::try_from(id).ok())
        .filter(|&id| id > 0)
        .ok_or("native scroll window ID is absent")?;
    let point: [f64; 2] = serde_json::from_value(ready["screen_point"].clone())?;
    let [offset, limit]: [f64; 2] = serde_json::from_value(ready["offset_and_limit"].clone())?;
    if ready["process_id"] != pid || offset.abs() > TOLERANCE || limit < 128.0 {
        return Err(format!(
            "native scroll scene did not start at the top of a long outline: {ready}"
        )
        .into());
    }
    let sender = helper.as_ref().map_err(|error| error.to_string())?;
    // One poster for the whole sequence: starting a process for each event
    // spread one gesture's events over more than a second on hosted
    // runners, and egui then ends the gesture (#706).
    let mut poster = ChildGuard(
        Command::new(sender)
            .args([
                "--outline-scroll-session",
                &pid.to_string(),
                &window.to_string(),
                &point[0].to_string(),
                &point[1].to_string(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(directory.join("poster.stderr.log"))?)
            .spawn()?,
    );
    let mut session = Session {
        requests: poster
            .0
            .stdin
            .take()
            .ok_or("the scroll poster has no input")?,
        answers: answer_lines(
            poster
                .0
                .stdout
                .take()
                .ok_or("the scroll poster has no output")?,
        ),
        frame: 0,
        previous_post: None,
    };
    use Position::*;
    let mut report = json!({
        "status": "observing",
        "api": "Core Graphics precise scroll phases at the HID event tap",
        "fixture": "outline-scroll/workspace-scroll.zip",
        "fixture_sha256": hash,
        "ready": ready,
        "steps": [],
        "discarded_attempts": [],
    });
    let outcome = (|| -> Result<()> {
        let ready = answer(&session.answers)?;
        if ready["status"] == "blocked" {
            report["status"] = json!("blocked");
            report["blocked_at"] = json!({"frame": 0, "result": ready});
            return Err("Quartz event posting was blocked before the first event".into());
        }
        if ready["status"] != "ready" {
            return Err(format!("the scroll poster did not start: {ready}").into());
        }
        let mut settled = offset;
        let all = gestures(&STEPS);
        let count = all.len();
        // A window capture takes long enough to break up a gesture. Take it
        // once the outline has also held the edge through the momentum
        // that follows, before the next gesture begins.
        let mut edge_capture = None;
        for (number, gesture) in all.into_iter().enumerate() {
            let gesture_number = number + 1;
            let start = settled;
            let mut attempt = 1;
            loop {
                let mut events = Vec::new();
                let mut late = None;
                let mut position = start;
                let mut reached = None;
                for &(phase, delta, expected) in gesture {
                    let (post, observed) = match session.send(phase, delta, &client, &mut child) {
                        Sent::Blocked(frame, post) => {
                            report["status"] = json!("blocked");
                            report["blocked_at"] =
                                json!({"frame": frame, "phase": phase, "result": post});
                            return Err(format!(
                                "Quartz event posting was blocked at frame {frame}"
                            )
                            .into());
                        }
                        Sent::Undelivered(frame, post, error) => {
                            report["undelivered"] = json!({"frame": frame, "posted": post});
                            return Err(error);
                        }
                        Sent::Failed(error) => return Err(error),
                        Sent::Observed(post, observed) => (post, observed),
                    };
                    let gap = post["seconds_since_previous_post"].as_f64().unwrap_or(0.0);
                    if late.is_none() && !phase.ends_with("began") && gap > GESTURE_GAP {
                        late = Some(format!(
                            "{phase} {delta} came {gap:.2} s after the previous event"
                        ));
                    }
                    events.push(json!({"posted": post, "observed": observed}));
                    // Finish a discarded gesture without judging it, so the
                    // next one starts after a complete phase sequence.
                    if late.is_some() {
                        continue;
                    }
                    position = verify_frame(&observed, phase, delta, expected, limit, position)?;
                    if expected == ReachingTop {
                        reached = Some("outline-at-top");
                    } else if expected == ReachingBottom {
                        reached = Some("outline-at-bottom");
                    }
                }
                let Some(reason) = late else {
                    report["steps"]
                        .as_array_mut()
                        .expect("scroll steps array")
                        .extend(events);
                    settled = position;
                    edge_capture = reached.or(edge_capture);
                    let last_phase = gesture[gesture.len() - 1].0;
                    if let Some(name) = edge_capture
                        && (last_phase == "momentum-ended" || gesture_number == count)
                    {
                        edge_capture = None;
                        let mut pixels =
                            capture_mac_window(helper, &directory, name, pid, Some(window), None);
                        // WindowServer can briefly decline the image just after
                        // presentation. Keep the failed attempt and ask once
                        // more for the same window, without replaying input.
                        if retry_image(&pixels, window) {
                            report[format!("{name}-first-attempt")] = pixels;
                            std::thread::sleep(Duration::from_millis(250));
                            pixels = capture_mac_window(
                                helper,
                                &directory,
                                &format!("{name}-retry"),
                                pid,
                                Some(window),
                                None,
                            );
                        }
                        if pixels["status"] != "captured" || pixels["window_id"] != window {
                            return Err(format!(
                                "native scroll window screenshot {name} was unavailable: {pixels}"
                            )
                            .into());
                        }
                        report[name] = pixels;
                    }
                    break;
                };
                let discarded = report["discarded_attempts"]
                    .as_array_mut()
                    .expect("discarded attempts array");
                discarded.push(json!({
                    "gesture": gesture_number,
                    "attempt": attempt,
                    "reason": reason,
                    "events": events,
                }));
                if attempt == GESTURE_ATTEMPTS {
                    return Err(format!(
                        "every attempt of scroll gesture {gesture_number} had an event more than {GESTURE_GAP} s after the previous one; egui ends a trackpad gesture after 1 s, so the runner, not the outline, was tested"
                    )
                    .into());
                }
                let restore = return_to_edge(&mut session, &client, &mut child, start, limit)?;
                if let Some(record) = report["discarded_attempts"]
                    .as_array_mut()
                    .and_then(|discarded| discarded.last_mut())
                {
                    record["return_to_edge"] = restore;
                }
                attempt += 1;
            }
        }
        drop(session);
        fs::write(client.join("scroll-finished"), b"")?;
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(status) = child.0.try_wait()? {
                if !status.success() {
                    return Err(format!("native scroll application exited with {status}").into());
                }
                break;
            }
            if Instant::now() >= deadline {
                return Err("native scroll application did not acknowledge completion".into());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if file_sha256(&fixture)? != hash {
            return Err("native scroll testing changed its synthetic ZIP".into());
        }
        report["status"] = json!("passed");
        Ok(())
    })();
    if let Err(error) = &outcome {
        if report["status"] != "blocked" {
            report["status"] = json!("failed");
        }
        report["reason"] = json!(error.to_string());
    }
    evidence["outline_scroll"] = report;
    outcome
}

fn retry_image(capture: &Value, window: u32) -> bool {
    capture["status"] == "unavailable"
        && capture["reason"] == "screencapture did not produce a PNG"
        && capture["exit_code"] == 1
        && capture["window_id"] == window
}

type Step = (&'static str, i32, Position);

/// Send a nonzero tick in every phase. Start and End carry the gesture
/// state, and the outward ticks cannot move the clamped outline.
const STEPS: [Step; 19] = {
    use Position::*;
    [
        ("touch-began", 1, Top),
        ("touch-changed", 180, Top),
        ("touch-changed", -8_000, ReachingBottom),
        ("touch-changed", -180, Bottom),
        ("touch-ended", -1, Bottom),
        ("momentum-began", -1, Bottom),
        ("momentum-changed", -250, Bottom),
        ("momentum-ended", -1, Bottom),
        ("touch-began", -1, Bottom),
        ("touch-changed", 70, ReverseFromBottom),
        ("touch-changed", 8_000, ReachingTop),
        ("touch-changed", 180, Top),
        ("touch-ended", 1, Top),
        ("momentum-began", 1, Top),
        ("momentum-changed", 250, Top),
        ("momentum-ended", 1, Top),
        ("touch-began", 1, Top),
        ("touch-changed", -70, ReverseFromTop),
        ("touch-ended", 1, Hold),
    ]
};

/// The steps split where each gesture begins.
fn gestures(steps: &[Step]) -> Vec<&[Step]> {
    let mut gestures = Vec::new();
    let mut start = 0;
    for index in 1..=steps.len() {
        if index == steps.len() || steps[index].0.ends_with("began") {
            gestures.push(&steps[start..index]);
            start = index;
        }
    }
    gestures
}

struct Session {
    requests: ChildStdin,
    answers: Receiver<std::io::Result<String>>,
    frame: usize,
    previous_post: Option<f64>,
}

enum Sent {
    Blocked(usize, Value),
    Undelivered(usize, Value, Box<dyn std::error::Error>),
    Failed(Box<dyn std::error::Error>),
    Observed(Value, Value),
}

impl Session {
    /// Post one event, record the seconds since the previous post, and wait
    /// for the frames the app reports for it.
    fn send(&mut self, phase: &str, delta: i32, client: &Path, child: &mut ChildGuard) -> Sent {
        self.frame += 1;
        let frame = self.frame;
        let post = (|| -> Result<Value> {
            writeln!(self.requests, "{phase} {delta}")?;
            self.requests.flush()?;
            answer(&self.answers)
        })();
        let mut post = match post {
            Ok(post) => post,
            Err(error) => return Sent::Failed(error),
        };
        if post["status"] == "blocked" {
            return Sent::Blocked(frame, post);
        }
        let Some(posted) = post["posted_uptime_seconds"]
            .as_f64()
            .filter(|_| post["status"] == "posted")
        else {
            return Sent::Failed(format!("Quartz could not post frame {frame}: {post}").into());
        };
        let gap = self.previous_post.map_or(0.0, |previous| posted - previous);
        self.previous_post = Some(posted);
        post["seconds_since_previous_post"] = json!(gap);
        match wait_frame(client, child, frame) {
            Ok(observed) => Sent::Observed(post, observed),
            Err(error) => Sent::Undelivered(frame, post, error),
        }
    }
}

/// Move the outline back to the edge a discarded gesture started from.
fn return_to_edge(
    session: &mut Session,
    client: &Path,
    child: &mut ChildGuard,
    edge: f64,
    limit: f64,
) -> Result<Value> {
    // Positive deltas scroll toward the top.
    let toward = if edge.abs() <= TOLERANCE { 1 } else { -1 };
    let mut events = Vec::new();
    let mut last = None;
    for (phase, delta) in [
        ("touch-began", toward),
        ("touch-changed", TO_EDGE * toward),
        ("touch-ended", toward),
    ] {
        match session.send(phase, delta, client, child) {
            Sent::Observed(post, observed) => {
                last = Some(observed["offsets_and_limits"].clone());
                events.push(json!({"posted": post, "observed": observed}));
            }
            Sent::Blocked(frame, post) | Sent::Undelivered(frame, post, _) => {
                return Err(format!(
                    "the outline could not return to its edge at frame {frame}: {post}"
                )
                .into());
            }
            Sent::Failed(error) => return Err(error),
        }
    }
    let offsets: [[f64; 2]; 4] = serde_json::from_value(last.unwrap_or_default())?;
    if !offsets.iter().all(|&[offset, observed_limit]| {
        (offset - edge).abs() <= TOLERANCE && (observed_limit - limit).abs() <= TOLERANCE
    }) {
        return Err(format!(
            "the outline did not return to its edge before the gesture was repeated: {offsets:?}"
        )
        .into());
    }
    Ok(json!(events))
}

/// The poster's JSON answers, one per line, read on their own thread so a
/// stalled poster fails the check at its deadline.
fn answer_lines(output: std::process::ChildStdout) -> Receiver<std::io::Result<String>> {
    let (sender, receiver) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    receiver
}

fn answer(answers: &Receiver<std::io::Result<String>>) -> Result<Value> {
    let line = answers
        .recv_timeout(TIMEOUT)
        .map_err(|_| "the scroll poster did not answer")??;
    Ok(serde_json::from_str(&line)?)
}

fn wait_frame(client: &Path, child: &mut ChildGuard, frame: usize) -> Result<Value> {
    let path = client.join(format!("scroll-{frame:02}.json"));
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if path.try_exists()? {
            return read_json(&path);
        }
        if let Some(status) = child.0.try_wait()? {
            return Err(
                format!("the native scroll app exited with {status} before frame {frame}").into(),
            );
        }
        if Instant::now() >= deadline {
            return Err(format!("the native outline did not report scroll frame {frame}").into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn verify_frame(
    observed: &Value,
    phase: &str,
    delta: i32,
    expected: Position,
    limit: f64,
    prior: f64,
) -> Result<f64> {
    if observed["presented"] != true {
        return Err("the outline frame lacks a presentation receipt".into());
    }
    let event = &observed["event"];
    let source = if phase.starts_with("momentum") {
        "Momentum"
    } else {
        "Trackpad"
    };
    let event_phase = if phase.ends_with("began") {
        "Start"
    } else if phase.ends_with("ended") {
        "End"
    } else {
        "Move"
    };
    if event["source"] != source
        || event["phase"] != event_phase
        || event["unit"] != "Point"
        || !event["delta_y"].as_f64().is_some_and(|actual| {
            actual * f64::from(delta) > 0.0 && (actual - f64::from(delta)).abs() <= TOLERANCE
        })
    {
        return Err(
            format!("Quartz {phase} {delta} did not reach the outline intact: {event}").into(),
        );
    }
    let offsets: [[f64; 2]; 4] = serde_json::from_value(observed["offsets_and_limits"].clone())?;
    let within_bounds = offsets.iter().all(|&[offset, observed_limit]| {
        (observed_limit - limit).abs() <= TOLERANCE
            && (-TOLERANCE..=limit + TOLERANCE).contains(&offset)
    });
    let at_top = |offset: f64| offset.abs() <= TOLERANCE;
    let at_bottom = |offset: f64| (limit - offset).abs() <= TOLERANCE;
    let last = offsets[3][0];
    let matches_position = match expected {
        Position::Top => offsets.iter().all(|&[offset, _]| at_top(offset)),
        Position::Bottom => offsets.iter().all(|&[offset, _]| at_bottom(offset)),
        Position::ReachingTop => at_top(last),
        Position::ReachingBottom => at_bottom(last),
        Position::ReverseFromTop | Position::ReverseFromBottom => {
            let from_edge = match expected {
                Position::ReverseFromTop => at_top(prior),
                _ => at_bottom(prior),
            };
            let delta = f64::from(delta);
            let progress = offsets.map(|[offset, _]| (prior - offset) * delta.signum());
            let distance = delta.abs();
            // Timing can distribute one wheel delta across rendered frames.
            // The first updated frame must move inward, and no frame can
            // move backward or pass the gesture's target.
            from_edge
                && progress[1] > TOLERANCE
                && progress
                    .iter()
                    .all(|p| (-TOLERANCE..=distance + TOLERANCE).contains(p))
                && progress
                    .windows(2)
                    .all(|pair| pair[0] <= pair[1] + TOLERANCE)
                && (progress[3] - distance).abs() <= TOLERANCE
        }
        Position::Hold => offsets
            .iter()
            .all(|&[offset, _]| (offset - prior).abs() <= TOLERANCE),
    };
    if !within_bounds || !matches_position {
        return Err(format!("the rendered outline did not stay at, or reverse from, the expected edge during {phase} {delta}: {offsets:?}").into());
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::{Position, STEPS, gestures, json, retry_image, verify_frame};

    #[test]
    fn only_a_failed_screenshot_of_the_observed_window_can_repeat() {
        let missing = json!({
            "status": "unavailable",
            "reason": "screencapture did not produce a PNG",
            "exit_code": 1,
            "window_id": 332,
        });
        assert!(retry_image(&missing, 332));
        assert!(!retry_image(&missing, 334));
        assert!(!retry_image(
            &json!({"status": "captured", "window_id": 332}),
            332
        ));
        assert!(!retry_image(
            &json!({"status": "blocked", "window_id": 332}),
            332
        ));
        assert!(!retry_image(
            &json!({"status": "unavailable", "window_id": 332}),
            332
        ));
    }

    #[test]
    fn a_late_event_repeats_only_the_gesture_it_belongs_to() {
        let starts: Vec<_> = gestures(&STEPS)
            .iter()
            .map(|gesture| (gesture[0].0, gesture[gesture.len() - 1].0, gesture.len()))
            .collect();
        assert_eq!(
            starts,
            [
                ("touch-began", "touch-ended", 5),
                ("momentum-began", "momentum-ended", 3),
                ("touch-began", "touch-ended", 5),
                ("momentum-began", "momentum-ended", 3),
                ("touch-began", "touch-ended", 3),
            ]
        );
    }

    #[test]
    fn rejects_a_transient_overshoot_that_lands_back_on_the_edge() {
        let report = json!({
            "presented": true,
            "event": {"source": "Momentum", "phase": "Move", "unit": "Point", "delta_y": -250},
            "offsets_and_limits": [[400, 400], [405, 400], [400, 400], [400, 400]],
        });
        assert!(
            verify_frame(
                &report,
                "momentum-changed",
                -250,
                Position::Bottom,
                400.,
                400.
            )
            .is_err()
        );
    }

    #[test]
    fn reversal_must_move_in_the_first_updated_frame() {
        let mut report = json!({
            "presented": true,
            "event": {"source": "Trackpad", "phase": "Move", "unit": "Point", "delta_y": 70},
            "offsets_and_limits": [[400, 400], [400, 400], [330, 400], [330, 400]],
        });
        assert!(
            verify_frame(
                &report,
                "touch-changed",
                70,
                Position::ReverseFromBottom,
                400.,
                400.
            )
            .is_err()
        );
        report["offsets_and_limits"][1][0] = json!(330);
        assert!(
            verify_frame(
                &report,
                "touch-changed",
                70,
                Position::ReverseFromBottom,
                400.,
                400.
            )
            .is_ok()
        );
    }

    #[test]
    fn reversal_can_finish_in_later_frames_without_overshoot_or_backtracking() {
        let mut report = json!({
            "presented": true,
            "event": {"source": "Trackpad", "phase": "Move", "unit": "Point", "delta_y": 70},
            "offsets_and_limits": [[1681, 1681], [1618, 1681], [1612, 1681], [1611, 1681]],
        });
        let verify = |report: &serde_json::Value| {
            verify_frame(
                report,
                "touch-changed",
                70,
                Position::ReverseFromBottom,
                1681.,
                1681.,
            )
        };
        assert!(verify(&report).is_ok());
        report["offsets_and_limits"][2][0] = json!(1622);
        assert!(verify(&report).is_err());
        report["offsets_and_limits"][2][0] = json!(1609);
        assert!(verify(&report).is_err());
    }

    #[test]
    fn a_zero_tick_or_missing_presentation_cannot_verify_a_gesture_end() {
        let mut report = json!({
            "presented": true,
            "event": {"source": "Trackpad", "phase": "End", "unit": "Point", "delta_y": 0},
            "offsets_and_limits": [[0, 400], [0, 400], [0, 400], [0, 400]],
        });
        let verify = |report: &serde_json::Value| {
            verify_frame(report, "touch-ended", 1, Position::Top, 400., 0.)
        };
        assert!(verify(&report).is_err());
        report["event"]["delta_y"] = json!(1);
        assert!(verify(&report).is_ok());
        report["presented"] = json!(false);
        assert!(verify(&report).is_err());
    }
}
