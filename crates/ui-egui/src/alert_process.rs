//! Run a native alert helper that dismisses its dialog on standard-input EOF.

use std::io::{self, Write};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub(super) fn output(
    command: &mut Command,
    close_requested: &AtomicBool,
) -> io::Result<Option<Output>> {
    output_with_input(command, close_requested, &[])
}

pub(super) fn output_with_input(
    command: &mut Command,
    close_requested: &AtomicBool,
    request: &[u8],
) -> io::Result<Option<Output>> {
    if close_requested.load(Ordering::Acquire) {
        return Ok(None);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().expect("stdin was piped");
    let exited = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let exited = &exited;
        let sender = scope.spawn(move || {
            // The helper reports invalid or incomplete input itself. An
            // older helper can reject the mode before reading the draft.
            if input.write_all(request).is_err() {
                return;
            }
            while !close_requested.load(Ordering::Acquire) && !exited.load(Ordering::Acquire) {
                std::thread::park_timeout(Duration::from_millis(50));
            }
            // Only this helper sees EOF. The helper handles dismissal on its
            // GTK thread, so it can emit its ordinary Cancel response.
            drop(input);
        });
        let output = child.wait_with_output();
        exited.store(true, Ordering::Release);
        sender.thread().unpark();
        output.map(Some)
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Read;

    const READY_MARKER: &str = "ARCFORGE_ALERT_TEST_READY";

    #[test]
    fn dismissal_closes_the_pipe_owned_by_a_wrapped_helper() {
        if let Some(ready) = std::env::var_os(READY_MARKER) {
            std::fs::write(ready, b"ready").unwrap();
            let (finished, result) = std::sync::mpsc::sync_channel(1);
            std::thread::spawn(move || {
                finished.send(std::io::stdin().read(&mut [0; 1])).ok();
            });
            assert_eq!(
                result
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .unwrap(),
                0
            );
            println!("arcforge-dismiss-ack");
            return;
        }
        let fixture = tempfile::tempdir().unwrap();
        let ready = fixture.path().join("ready");
        let close_requested = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let (finished, result) = std::sync::mpsc::sync_channel(1);
            let ready_path = &ready;
            let close_flag = &close_requested;
            scope.spawn(move || {
                let mut command = Command::new("/bin/sh");
                command
                    .args([
                        "-c",
                        "\"$@\"; result=$?; exit \"$result\"",
                        "arcforge-alert-test",
                    ])
                    .arg(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "alert_process::tests::dismissal_closes_the_pipe_owned_by_a_wrapped_helper",
                        "--nocapture",
                    ])
                    .env(READY_MARKER, ready_path);
                finished.send(output(&mut command, close_flag)).unwrap();
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !ready.exists() {
                assert!(std::time::Instant::now() < deadline, "helper did not start");
                std::thread::sleep(Duration::from_millis(5));
            }
            close_requested.store(true, Ordering::Release);
            let answer = result
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap()
                .unwrap();
            assert!(answer.status.success());
            assert!(
                String::from_utf8(answer.stdout)
                    .unwrap()
                    .contains("arcforge-dismiss-ack")
            );
        });
    }
}
