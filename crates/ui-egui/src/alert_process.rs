//! Run one native alert helper and dismiss its own process on request.

use std::io::{self, Read};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub(super) fn output(
    command: &mut Command,
    close_requested: Option<&AtomicBool>,
) -> io::Result<Option<Output>> {
    let Some(close_requested) = close_requested else {
        return command.output().map(Some);
    };
    if close_requested.load(Ordering::Acquire) {
        return Ok(None);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().expect("stdout was piped");
    let stderr = child.stderr.take().expect("stderr was piped");
    std::thread::scope(|scope| {
        let stdout = scope.spawn(|| read_reply(stdout));
        let stderr = scope.spawn(|| read_reply(stderr));
        let status = loop {
            if close_requested.load(Ordering::Acquire) {
                terminate(&mut child)?;
                break None;
            }
            // Keep the child identity until any foreground launcher and its
            // helper finish writing, including when the launcher exits first.
            if stdout.is_finished()
                && stderr.is_finished()
                && let Some(status) = child.try_wait()?
            {
                break Some(status);
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let stdout = stdout.join().expect("alert stdout reader")?;
        let stderr = stderr.join().expect("alert stderr reader")?;
        Ok(status.map(|status| Output {
            status,
            stdout,
            stderr,
        }))
    })
}

fn terminate(child: &mut Child) -> io::Result<()> {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};

        // The unreaped child owns this new group ID. Its foreground helpers
        // inherit the group and cannot keep the alert and its pipes alive.
        match kill_process_group(Pid::from_child(child), Signal::KILL) {
            Ok(()) | Err(rustix::io::Errno::SRCH) => {}
            Err(error) => return Err(error.into()),
        }
    }
    #[cfg(not(unix))]
    child.kill()?;
    child.wait()?;
    Ok(())
}

/// Responses are short IDs. Read streams concurrently so diagnostics cannot
/// fill a pipe and prevent the helper from answering or being reaped.
fn read_reply(mut stream: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    stream.by_ref().take(64 * 1024).read_to_end(&mut bytes)?;
    io::copy(&mut stream, &mut io::sink())?;
    Ok(bytes)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn dismissal_reaps_a_launcher_even_when_its_helper_inherits_the_reply_pipes() {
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
                        "sleep 10 & printf ready > \"$1\"",
                        "arcforge-alert-test",
                    ])
                    .arg(ready_path);
                finished
                    .send(output(&mut command, Some(close_flag)))
                    .unwrap();
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !ready.exists() {
                assert!(std::time::Instant::now() < deadline, "helper did not start");
                std::thread::sleep(Duration::from_millis(5));
            }
            close_requested.store(true, Ordering::Release);
            assert!(
                result
                    .recv_timeout(Duration::from_secs(2))
                    .unwrap()
                    .unwrap()
                    .is_none()
            );
        });
    }
}
