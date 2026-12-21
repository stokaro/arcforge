//! Test-only checkpoint for killing an actual save or extraction process.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Writer(Option<Child>);

impl Drop for Writer {
    fn drop(&mut self) {
        // A timeout, malformed checkpoint or failed observation must not
        // leave a worker holding the fixture open.
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Stop even if a writer never reports its checkpoint. The observer
/// examines the first matching line while the process is still alive.
pub(super) fn kill_at<T>(
    command: &mut Command,
    marker: &'static str,
    observe: impl FnOnce(&str) -> T,
) -> T {
    let child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writer = Writer(Some(child));
    let child = writer.0.as_mut().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            // With --nocapture the test runner can prefix a test name.
            if let Some((_, value)) = line.unwrap().split_once(marker) {
                let _ = send.send(value.trim().to_owned());
                return;
            }
        }
    });
    let checkpoint = receive
        .recv_timeout(Duration::from_secs(60))
        .unwrap_or_else(|error| panic!("waiting for {marker}: {error}"));
    reader.join().unwrap();
    let observation = observe(&checkpoint);
    child.kill().unwrap();
    let status = child.wait().unwrap();
    writer.0 = None;
    assert!(!status.success());
    observation
}
