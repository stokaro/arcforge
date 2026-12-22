//! Open the folder reported by our installed sibling afc, on a worker.
//! The helper owns FUSE. Only a verified, displayed mount may outlive us.
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use arcforge_platform_fs::archive_folders::{MountOutcome, mounted_archives};
use rustix::process::{Pid, Signal, kill_process};

const INVALID: &str = "The archive helper did not return a valid read-only folder.";

/// Wait for the ready line, not end of file. Wake up during a long scan
/// so Cancel and window close can stop the helper before showing anything.
fn read_reply(
    stream: &mut UnixStream,
    check: &dyn Fn() -> Result<(), String>,
) -> Result<serde_json::Value, String> {
    stream
        .set_read_timeout(Some(Duration::from_millis(150)))
        .map_err(|e| e.to_string())?;
    let mut line = Vec::new();
    let mut bytes = [0; 1024];
    while line.len() < 32 * 1024 {
        check()?;
        match stream.read(&mut bytes) {
            Ok(0) => break,
            Ok(n) => {
                if let Some(end) = bytes[..n].iter().position(|&b| b == b'\n') {
                    line.extend_from_slice(&bytes[..end]);
                    return serde_json::from_slice(&line).map_err(|_| INVALID.into());
                }
                line.extend_from_slice(&bytes[..n]);
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err(INVALID.into())
}

// afc serializes ArchiveError with a tagged "detail". A structured
// detail may include private entry names. Never display raw JSON.
fn helper_error(error: &serde_json::Value) -> String {
    match error["kind"].as_str().unwrap_or("") {
        "source_changed" => "The archive changed. Reopen it and try again.",
        "password_required" | "wrong_password" => {
            "This archive needs a password. Extract the files in ArcForge instead."
        }
        "missing_sidecar" => "A file required by this archive is missing.",
        "sidecar_denied" => "ArcForge cannot read another file required by this archive.",
        "interpretation_required" => {
            "The archive helper could not determine the format. Use Extract instead."
        }
        "unsupported_layout" => "This archive layout cannot be opened as a folder.",
        "cancelled" => "Opening the folder was canceled.",
        "io" | "invalid_archive" | "unsupported" | "limit_exceeded" => error["detail"]
            .as_str()
            .or_else(|| error["message"].as_str())
            .unwrap_or("The archive could not be opened as a folder."),
        _ => "The archive could not be opened as a folder.",
    }
    .to_owned()
}

// Files opened explicitly with Open As can have a different interpretation
// from the one afc detects. Never silently show the other tree.
fn parse_reply<'a>(
    value: &'a serde_json::Value,
    expected: Option<(&str, Option<&str>)>,
) -> Result<(&'a Path, u64), String> {
    let data = &value["data"];
    if value["schema_version"] != 2 {
        return Err(INVALID.into());
    }
    if value["kind"] == "error" {
        return Err(helper_error(&data["error"]));
    }
    if value["kind"] != "mount" || data["read_only"] != true {
        return Err(INVALID.into());
    }
    if let Some((revision, interpretation)) = expected
        && (data["metadata_revision"].as_str() != Some(revision)
            || interpretation.is_some_and(|id| data["interpretation"].as_str() != Some(id)))
    {
        return Err(
            "The helper opened a different version or format. Reopen the archive and try again."
                .into(),
        );
    }
    let path = Path::new(data["path"].as_str().ok_or(INVALID)?);
    if !path.is_absolute() {
        return Err(INVALID.into());
    }
    Ok((path, data["omitted"].as_u64().ok_or(INVALID)?))
}

struct Starting(Option<Child>);

impl Drop for Starting {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            // The first TERM asks afc to cancel, the second makes its
            // interrupt handler detach the mount even during a stalled read.
            // Never signal a PID again after try_wait reaped the process.
            for _ in 0..2 {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                let _ = kill_process(Pid::from_child(&child), Signal::TERM);
                for _ in 0..20 {
                    std::thread::sleep(Duration::from_millis(25));
                    if !matches!(child.try_wait(), Ok(None)) {
                        return;
                    }
                }
            }
            // An uninterruptible kernel read must not hold up the workspace.
            let _ = std::thread::Builder::new()
                .name("archive-folder-stop".into())
                .spawn(move || {
                    let _ = child.wait();
                });
        }
    }
}

impl Starting {
    fn keep(mut self) -> Result<(), String> {
        std::thread::Builder::new()
            .name("archive-folder".into())
            .spawn(move || {
                if let Some(mut child) = self.0.take() {
                    let _ = child.wait();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

// FileManager1 can remain registered while its owner is hung. Do not retry
// the request via gio on timeout — the original call may still open a window.
fn wait_for_manager(
    request: impl Future<Output = Result<(), String>>,
    check: &dyn Fn() -> Result<(), String>,
    timeout: Duration,
) -> Result<(), String> {
    check()?;
    let start = std::time::Instant::now();
    async_io::block_on(futures_lite::future::or(request, async {
        loop {
            async_io::Timer::after(Duration::from_millis(75)).await;
            check()?;
            if start.elapsed() >= timeout {
                return Err("The file manager did not respond. Try again.".to_owned());
            }
        }
    }))?;
    check()
}

// Drop a pending fallback launcher with the request. This is only the gio
// client, never the running file manager or the independent FUSE process.
struct Launcher(Child);

impl Drop for Launcher {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

async fn launch(command: &mut Command) -> Result<(), String> {
    let mut launcher = Launcher(command.spawn().map_err(|e| format!("gio: {e}"))?);
    loop {
        if let Some(status) = launcher.0.try_wait().map_err(|e| format!("gio: {e}"))? {
            return super::gio_result(status);
        }
        async_io::Timer::after(Duration::from_millis(25)).await;
    }
}

/// Enter a folder in the file manager, checking cancellation on this worker
/// while waiting for the session bus or the fallback launcher.
pub fn show(folder: &Path, check: &dyn Fn() -> Result<(), String>) -> Result<(), String> {
    let uri = super::file_uri(folder)?;
    wait_for_manager(
        async {
            if super::has_session_bus() && super::portal::show("ShowFolders", &uri).await.is_ok() {
                return Ok(());
            }
            check()?;
            launch(&mut super::gio_open_command(folder)).await
        },
        check,
        Duration::from_secs(8),
    )
}

/// Mount the selected file. Return the number of omitted entries. The
/// caller checks cancellation and, for an open document, the original
/// source identity while waiting and immediately before the handoff.
pub fn open(
    path: &Path,
    expected: Option<(&str, Option<&str>)>,
    check: &dyn Fn() -> Result<(), String>,
) -> Result<u64, String> {
    match start(path, expected, None, check)? {
        MountOutcome::Opened { omitted } => Ok(omitted),
        MountOutcome::WrongPassword => Err(INVALID.into()),
    }
}

/// Open one explicitly authorized view. The password and listing identity
/// go to the installed helper on its own anonymous stdin pipe.
pub fn open_protected(
    path: &Path,
    expected: (&str, Option<&str>),
    password: &str,
    check: &dyn Fn() -> Result<(), String>,
) -> Result<MountOutcome, String> {
    start(path, Some(expected), Some(password), check)
}

fn prepare_mount(command: &mut Command, path: &Path, protected: bool) {
    command.args(["mount", "--json"]);
    if protected {
        command
            .args([
                "--include-protected",
                "--password-stdin",
                "--workspace-view-stdin",
            ])
            .stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }
    command.arg("--").arg(path);
}

fn write_request(
    mut pipe: impl io::Write,
    expected: (&str, Option<&str>),
    password: &str,
) -> Result<(), String> {
    if password.is_empty() || password.len() > 1024 || password.contains(['\n', '\r']) {
        return Err("Use a password of up to 1,024 bytes without line breaks.".into());
    }
    let view = serde_json::to_vec(&expected).map_err(|_| INVALID)?;
    if view.len() > 2048 {
        return Err(INVALID.into());
    }
    pipe.write_all(password.as_bytes())
        .and_then(|()| pipe.write_all(b"\n"))
        .and_then(|()| pipe.write_all(&view))
        .map_err(|_| "The archive helper could not receive the folder request.".to_owned())
}

fn start(
    path: &Path,
    expected: Option<(&str, Option<&str>)>,
    password: Option<&str>,
    check: &dyn Fn() -> Result<(), String>,
) -> Result<MountOutcome, String> {
    check()?;
    let helper = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("afc");
    let (mut reader, writer) = UnixStream::pair().map_err(|e| e.to_string())?;
    // afc writes the one JSON reply to stdout on success, stderr on failure.
    let mut command = Command::new(helper);
    prepare_mount(&mut command, path, password.is_some());
    let mut child = command
        .stdout(OwnedFd::from(
            writer.try_clone().map_err(|e| e.to_string())?,
        ))
        .stderr(OwnedFd::from(writer))
        .process_group(0)
        .spawn()
        .map_err(|e| format!("Cannot start afc next to ArcForge. {e}"))?;
    drop(command);
    let input = child.stdin.take();
    let starting = Starting(Some(child));
    if let Some(password) = password {
        check()?;
        write_request(input.ok_or(INVALID)?, expected.ok_or(INVALID)?, password)?;
    }
    let reply = read_reply(&mut reader, check)?;
    if password.is_some() && reply["schema_version"] == 2 && reply["kind"] == "error" {
        return match reply["data"]["error"]["kind"].as_str() {
            Some("wrong_password") => Ok(MountOutcome::WrongPassword),
            Some("source_changed") => Err("The archive changed. Reopen it and try again.".into()),
            _ => Err(
                "The protected folder could not be opened. You can still use Extract… in ArcForge."
                    .into(),
            ),
        };
    }
    let (folder, omitted) = parse_reply(&reply, expected)?;
    // Even a well-formed reply is not authority to open an arbitrary path.
    let mounts = mounted_archives().map_err(|e| e.to_string())?;
    let mount = mounts
        .iter()
        .find(|m| m.key.path.as_os_str() == folder.as_os_str())
        .ok_or(INVALID)?;
    check()?;
    mount.key.check().map_err(|e| e.to_string())?;
    show(folder, check)?;
    starting.keep()?;
    Ok(MountOutcome::Opened { omitted })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn cancel_during_handoff_and_expired_file_manager_requests_are_terminal() {
        let polls = std::cell::Cell::new(0);
        let mut stall = Command::new("/bin/sleep");
        stall.arg("10");
        let canceled = wait_for_manager(
            launch(&mut stall),
            &|| {
                polls.set(polls.get() + 1);
                if polls.get() > 1 {
                    Err("canceled".into())
                } else {
                    Ok(())
                }
            },
            Duration::from_secs(5),
        );
        assert_eq!(canceled.unwrap_err(), "canceled");
        assert!(
            wait_for_manager(std::future::pending(), &|| Ok(()), Duration::ZERO)
                .unwrap_err()
                .contains("did not respond")
        );
        let done = std::cell::Cell::new(false);
        let late = wait_for_manager(
            async {
                done.set(true);
                Ok(())
            },
            &|| {
                if done.get() {
                    Err("changed".into())
                } else {
                    Ok(())
                }
            },
            Duration::from_secs(5),
        );
        assert_eq!(late.unwrap_err(), "changed");
    }

    #[test]
    fn the_file_manager_fallback_checks_the_exit_status() {
        for (command, succeeds) in [("/bin/true", true), ("/bin/false", false)] {
            let mut command = Command::new(command);
            assert_eq!(
                wait_for_manager(launch(&mut command), &|| Ok(()), Duration::from_secs(5)).is_ok(),
                succeeds
            );
        }
    }

    fn sample() -> serde_json::Value {
        serde_json::json!({"schema_version": 2, "kind": "mount", "data": {
            "metadata_revision": "new listing", "interpretation": "zip@0",
            "path": "/test runtime/arcforge/archive-9ZaQ27", "omitted": 4, "read_only": true
        }})
    }

    #[test]
    fn the_mount_request_keeps_credentials_and_private_metadata_out_of_arguments() {
        let expected = ("listing", Some("zip@0"));
        let mut command = Command::new("afc");
        prepare_mount(&mut command, Path::new("-a.zip"), true);
        let args = command
            .get_args()
            .map(|arg| arg.to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            args,
            [
                "mount",
                "--json",
                "--include-protected",
                "--password-stdin",
                "--workspace-view-stdin",
                "--",
                "-a.zip"
            ]
        );
        let mut random = [0; 16];
        std::fs::File::open("/dev/urandom")
            .unwrap()
            .read_exact(&mut random)
            .unwrap();
        let password = format!("{:032x}", u128::from_le_bytes(random));
        let longest = password.repeat(32);
        for value in [&password, &longest] {
            let mut sent = Vec::new();
            write_request(&mut sent, expected, value).unwrap();
            assert_eq!(sent, format!("{value}\n[\"listing\",\"zip@0\"]").as_bytes());
        }
        for invalid in [
            String::new(),
            format!("{password}\n{password}"),
            format!("{password}\r"),
            format!("{longest}x"),
        ] {
            let mut pipe = Vec::new();
            assert!(write_request(&mut pipe, expected, &invalid).is_err());
            assert!(pipe.is_empty());
        }
    }

    #[test]
    fn report_mount_failures_without_dumping_structured_details() {
        // The stderr envelope of afc mount --json on Linux without /dev/fuse.
        let mut reply: serde_json::Value = serde_json::from_str(r#"{"data":{"error":{"detail":"Cannot mount this archive. Check that FUSE 3 is installed and /dev/fuse is available. No such file or directory (os error 2)","kind":"io"},"exit_code":4},"kind":"error","schema_version":2}"#).unwrap();
        let why = parse_reply(&reply, None).unwrap_err();
        assert!(why.contains("FUSE 3") && why.contains("/dev/fuse"), "{why}");
        reply["data"]["error"] = serde_json::json!({"kind":"source_changed"});
        assert!(parse_reply(&reply, None).unwrap_err().contains("changed"));
        reply["data"]["error"] =
            serde_json::json!({"kind":"password_required","detail":{"entry":"private"}});
        let why = parse_reply(&reply, None).unwrap_err();
        assert!(
            why.contains("password") && !why.contains("private"),
            "{why}"
        );
    }

    #[test]
    fn only_the_requested_interpretation_and_revision_can_be_shown() {
        let reply = sample();
        let wanted = Some(("new listing", Some("zip@0")));
        let (path, count) = parse_reply(&reply, wanted).unwrap();
        assert_eq!(path, Path::new("/test runtime/arcforge/archive-9ZaQ27"));
        assert_eq!(count, 4);
        assert!(parse_reply(&reply, Some(("old listing", Some("zip@0")))).is_err());
        assert!(parse_reply(&reply, Some(("new listing", Some("zip@8")))).is_err());
        for (field, invalid) in [
            ("path", serde_json::json!("relative")),
            ("omitted", serde_json::json!(-1)),
            ("read_only", serde_json::json!(false)),
            ("metadata_revision", serde_json::Value::Null),
            ("interpretation", serde_json::Value::Null),
        ] {
            let mut bad = sample();
            bad["data"][field] = invalid;
            assert!(parse_reply(&bad, wanted).is_err(), "{bad}");
        }
        let mut bad = sample();
        bad["schema_version"] = 1.into();
        assert!(parse_reply(&bad, wanted).is_err());
        bad = sample();
        bad["kind"] = "list".into();
        assert!(parse_reply(&bad, wanted).is_err());
    }

    #[test]
    fn one_reply_while_the_process_remains_alive_and_abort_during_a_partial_reply() {
        let (mut reader, mut writer) = UnixStream::pair().unwrap();
        writeln!(writer, "{}", sample()).unwrap();
        assert_eq!(read_reply(&mut reader, &|| Ok(())).unwrap(), sample());
        writer.write_all(b"{").unwrap();
        let polls = std::cell::Cell::new(0);
        let result = read_reply(&mut reader, &|| {
            let count = polls.get() + 1;
            polls.set(count);
            if count >= 3 {
                Err("canceled".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(result.unwrap_err(), "canceled");
    }

    #[test]
    fn missing_newline_and_an_oversized_reply_do_not_start_the_file_manager() {
        for bytes in [sample().to_string().into_bytes(), vec![b'x'; 32 * 1024 + 1]] {
            let (mut reader, mut writer) = UnixStream::pair().unwrap();
            writer.write_all(&bytes).unwrap();
            drop(writer);
            assert!(read_reply(&mut reader, &|| Ok(())).is_err());
        }
    }

    #[test]
    fn a_stalled_archive_helper_gets_the_second_shutdown_request() {
        use std::io::BufRead;
        // The real afc uses the first signal for cooperative shutdown.
        // Leave the smoke test finite even if the second signal never arrives.
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                r#"
            trap 'if [ -n "$first" ]; then echo detached; exit; fi; first=yes' TERM
            first=
            echo ready
            i=0
            while [ $i -lt 60 ]; do sleep 0.05; i=$((i+1)); done
            echo expired
        "#,
            ])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = io::BufReader::new(child.stdout.take().unwrap()).lines();
        assert_eq!(lines.next().unwrap().unwrap(), "ready");
        drop(Starting(Some(child)));
        assert_eq!(lines.next().unwrap().unwrap(), "detached");
    }
}
