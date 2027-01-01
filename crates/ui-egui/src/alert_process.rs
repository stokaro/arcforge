//! Run a native alert helper that dismisses its dialog on standard-input EOF,
//! and a password dialog whose answer is read into a zeroing buffer.

use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use zeroize::Zeroizing;

/// Run a helper started with `--dismiss-on-stdin=eof` and return what it
/// prints. Its input stays open while the dialog is on screen, so the
/// dialog also closes when ArcForge ends for any reason (#975). `None`
/// means the alert was withdrawn before the helper started.
pub(super) fn output(
    command: &mut Command,
    close_requested: Option<&AtomicBool>,
) -> io::Result<Option<Output>> {
    if let Some(close_requested) = close_requested {
        return output_with_input(command, close_requested, &[]);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    // Waiting for the output closes an input the child still holds.
    let input = child.stdin.take();
    let output = child.wait_with_output();
    drop(input);
    output.map(Some)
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

/// The most a password dialog may print: an answer ID and two passwords,
/// with room to spare. The buffer is reserved whole before the first read,
/// so it never moves and leaves no copy of a password behind.
const SECRET_LIMIT: usize = 64 * 1024;
/// The most of a password dialog's error output kept for the log.
const STDERR_LIMIT: u64 = 16 * 1024;

/// What a password dialog printed. Standard output holds the typed text;
/// it is zeroed when dropped, and only its parser may read it. Standard
/// error never carries a password and may go to the log.
pub(super) struct SecretOutput {
    pub status: ExitStatus,
    pub stdout: Zeroizing<Vec<u8>>,
    pub stderr: String,
}

/// How a password dialog is closed when the prompt it answers is withdrawn.
#[derive(Clone, Copy)]
pub(super) enum Withdraw {
    /// An ArcForge helper started with `--dismiss-on-stdin=eof`: closing
    /// its standard input makes it answer Cancel.
    CloseInput,
    /// kdialog and zenity have no such option and are ended.
    Kill,
}

/// Run a password dialog and read what it prints into a zeroing buffer of
/// a fixed size. `None` means the prompt was withdrawn before the dialog
/// answered and nothing was typed.
pub(super) fn secret_output(
    command: &mut Command,
    close_requested: Option<&AtomicBool>,
    withdraw: Withdraw,
) -> io::Result<Option<SecretOutput>> {
    secret_output_fed(command, None, close_requested, withdraw)
}

/// [`secret_output`], first writing `fed` to the dialog's standard input,
/// such as the passphrases the GTK helper's Suggest button offers. The
/// input of an ArcForge helper stays open until it answers, so its dialog
/// closes when ArcForge ends. A dialog that ends before reading it all is
/// not an error.
pub(super) fn secret_output_fed(
    command: &mut Command,
    fed: Option<&[u8]>,
    close_requested: Option<&AtomicBool>,
    withdraw: Withdraw,
) -> io::Result<Option<SecretOutput>> {
    if close_requested.is_some_and(|close| close.load(Ordering::Acquire)) {
        return Ok(None);
    }
    let keep_open = matches!(withdraw, Withdraw::CloseInput);
    let input = if keep_open || fed.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    let mut child = command
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take();
    if let (Some(fed), Some(pipe)) = (fed, input.as_mut()) {
        match pipe.write_all(fed).and_then(|()| pipe.flush()) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
    }
    if !keep_open {
        drop(input.take());
    }
    let stdout = child.stdout.take().expect("stdout was piped");
    let stderr = child.stderr.take().expect("stderr was piped");
    std::thread::scope(|scope| {
        let printed = scope.spawn(move || read_secret(stdout));
        let errors = scope.spawn(move || read_errors(stderr));
        let mut killed = false;
        let status = loop {
            let Some(close_requested) = close_requested else {
                break child.wait();
            };
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => {}
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(error);
                }
            }
            if close_requested.load(Ordering::Acquire) {
                match withdraw {
                    Withdraw::CloseInput => drop(input.take()),
                    Withdraw::Kill if !killed => {
                        killed = true;
                        let _ = child.kill();
                    }
                    Withdraw::Kill => {}
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        let printed = printed.join().expect("the output reader does not panic");
        let stderr = errors.join().expect("the error reader does not panic");
        let status = status?;
        let (stdout, overflow) = printed?;
        if killed {
            return Ok(None);
        }
        if overflow {
            return Err(io::Error::other("the dialog printed more than an answer"));
        }
        Ok(Some(SecretOutput {
            status,
            stdout,
            stderr,
        }))
    })
}

/// Read all of `pipe` into a buffer reserved at its final size. The bool is
/// true when the pipe held more; the rest is read and dropped so the
/// dialog never blocks on a full pipe.
fn read_secret(mut pipe: impl Read) -> io::Result<(Zeroizing<Vec<u8>>, bool)> {
    let mut buffer = Zeroizing::new(Vec::with_capacity(SECRET_LIMIT));
    buffer.resize(SECRET_LIMIT, 0);
    let mut filled = 0;
    let result = loop {
        if filled == SECRET_LIMIT {
            break drain(&mut pipe);
        }
        match pipe.read(&mut buffer[filled..]) {
            Ok(0) => break Ok(false),
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => break Err(error),
        }
    };
    buffer.truncate(filled);
    result.map(|overflow| (buffer, overflow))
}

/// Read the rest of `pipe` into a zeroing scratch buffer; true when there
/// was any.
fn drain(pipe: &mut impl Read) -> io::Result<bool> {
    let mut scratch = Zeroizing::new([0_u8; 512]);
    let mut more = false;
    loop {
        match pipe.read(&mut scratch[..]) {
            Ok(0) => return Ok(more),
            Ok(_) => more = true,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

fn read_errors(mut pipe: impl Read) -> String {
    let mut kept = Vec::new();
    let _ = (&mut pipe).take(STDERR_LIMIT).read_to_end(&mut kept);
    let _ = io::copy(&mut pipe, &mut io::sink());
    String::from_utf8_lossy(&kept).into_owned()
}

/// The typed text in `bytes`, copied into a zeroing string of the exact
/// size. None when it is not UTF-8.
pub(super) fn secret_text(bytes: &[u8]) -> Option<Zeroizing<String>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut secret = Zeroizing::new(String::with_capacity(text.len()));
    secret.push_str(text);
    Some(secret)
}

/// `bytes` without the one line break a dialog prints after the text. Only
/// that one is removed: a password may end with a space or a line break of
/// its own.
pub(super) fn without_line_break(bytes: &[u8]) -> &[u8] {
    bytes.strip_suffix(b"\n").unwrap_or(bytes)
}

#[cfg(all(test, unix))]
mod secret_tests {
    use super::*;

    fn shell(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn the_whole_answer_is_read_and_the_status_kept() {
        let output = secret_output(
            &mut shell("printf 'accept\\nsentinel-pw\\0'; echo note >&2; exit 0"),
            None,
            Withdraw::Kill,
        )
        .unwrap()
        .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout.as_slice(), b"accept\nsentinel-pw\0");
        assert_eq!(output.stderr, "note\n");
    }

    #[test]
    fn an_answer_longer_than_the_buffer_is_refused_without_blocking() {
        let error = secret_output(&mut shell("head -c 200000 /dev/zero"), None, Withdraw::Kill)
            .err()
            .unwrap();
        assert!(error.to_string().contains("more than an answer"), "{error}");
        let exact = format!("head -c {SECRET_LIMIT} /dev/zero");
        let output = secret_output(&mut shell(&exact), None, Withdraw::Kill)
            .unwrap()
            .unwrap();
        assert_eq!(output.stdout.len(), SECRET_LIMIT);
    }

    #[test]
    fn a_withdrawn_prompt_ends_a_dialog_that_cannot_be_dismissed() {
        let close_requested = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let close = &close_requested;
            let answer = scope.spawn(move || {
                secret_output(&mut shell("exec sleep 30"), Some(close), Withdraw::Kill)
            });
            std::thread::sleep(Duration::from_millis(100));
            close_requested.store(true, Ordering::Release);
            assert!(answer.join().unwrap().unwrap().is_none());
        });
        assert!(
            secret_output(&mut shell("exit 0"), Some(&close_requested), Withdraw::Kill)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_withdrawn_prompt_closes_the_helper_input_and_keeps_its_answer() {
        let fixture = tempfile::tempdir().unwrap();
        let ready = fixture.path().join("ready");
        let close_requested = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let close = &close_requested;
            let mut command = shell(": >\"$0\" || exit 1; cat >/dev/null; printf 'cancel\\n'");
            command.arg(&ready);
            let answer =
                scope.spawn(move || secret_output(&mut command, Some(close), Withdraw::CloseInput));
            // Withdrawal before spawn has a different contract (no answer).
            // A busy runner may not have scheduled the thread after 100 ms.
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !ready.exists() && !answer.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            let started = ready.exists();
            close_requested.store(true, Ordering::Release);
            let output = answer.join().unwrap().unwrap();
            assert!(started, "helper did not start");
            let output = output.expect("a running helper answers after withdrawal");
            assert!(output.status.success());
            assert_eq!(output.stdout.as_slice(), b"cancel\n");
        });
    }

    /// Prints whether standard input ended while the dialog was on screen.
    const WATCH_INPUT: &str = "exec 3<&0
        (cat <&3; : >\"$0\") >/dev/null 2>&1 &
        sleep 0.4
        if [ -e \"$0\" ]; then echo closed; else echo open; fi";

    #[test]
    fn a_helper_loses_its_input_only_with_arcforge() {
        let fixture = tempfile::tempdir().unwrap();
        let watched = |name: &str| {
            let mut command = shell(WATCH_INPUT);
            command.arg(fixture.path().join(name));
            command
        };
        let alert = output(&mut watched("alert"), None).unwrap().unwrap();
        assert_eq!(alert.stdout, b"open\n");
        let password = secret_output(&mut watched("password"), None, Withdraw::CloseInput)
            .unwrap()
            .unwrap();
        assert_eq!(password.stdout.as_slice(), b"open\n");
        let suggestions = secret_output_fed(
            &mut watched("suggestions"),
            Some(b"\0"),
            None,
            Withdraw::CloseInput,
        )
        .unwrap()
        .unwrap();
        assert_eq!(suggestions.stdout.as_slice(), b"open\n");
        // kdialog and zenity do not watch their input.
        let other = secret_output(&mut watched("other"), None, Withdraw::Kill)
            .unwrap()
            .unwrap();
        assert_eq!(other.stdout.as_slice(), b"closed\n");
    }

    #[test]
    fn only_the_final_line_break_is_removed_and_text_must_be_utf8() {
        assert_eq!(without_line_break(b"a b \n\n"), b"a b \n");
        assert_eq!(without_line_break(b"plain"), b"plain");
        assert_eq!(
            secret_text("pässword".as_bytes()).unwrap().as_str(),
            "pässword"
        );
        assert!(secret_text(b"\xff").is_none());
    }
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
