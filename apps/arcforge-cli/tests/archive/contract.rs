//! The contract a script relies on (#57), checked on the program as a
//! process: one versioned JSON envelope, one set of exit codes, data alone
//! on standard output, and how arguments, closed pipes, missing providers
//! and signals are handled. docs/automation.md publishes it.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::process::Stdio;

use super::*;

fn run_in(folder: &Path, args: &[&OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(args)
        .current_dir(folder)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .output()
        .expect("run the CLI")
}

fn run(folder: &Path, args: &[&str]) -> Output {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    run_in(folder, &args)
}

/// The documents of one stream: standard output holds one document,
/// pretty-printed; standard error one per line.
fn documents(bytes: &[u8], one: bool) -> Vec<Value> {
    if bytes.is_empty() {
        return Vec::new();
    }
    if one {
        return vec![
            serde_json::from_slice(bytes)
                .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(bytes))),
        ];
    }
    String::from_utf8(bytes.to_vec())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line}")))
        .collect()
}

/// Check the envelope of every document `output` holds and return the
/// error document, if there is one.
#[track_caller]
fn envelopes(output: &Output, what: &str) -> Option<Value> {
    let code = output.status.code().expect("an exit code");
    let mut error = None;
    for (stream, one) in [(&output.stdout, true), (&output.stderr, false)] {
        for document in documents(stream, one) {
            let members: BTreeSet<_> = document.as_object().unwrap().keys().cloned().collect();
            assert_eq!(
                members,
                ["data", "kind", "schema_version"].map(String::from).into(),
                "{what}: {document}"
            );
            assert_eq!(document["schema_version"], 1, "{what}");
            assert!(document["kind"].is_string(), "{what}");
            if document["kind"] == "error" {
                assert!(!one, "{what}: an error on standard output");
                assert_eq!(document["data"]["exit_code"], code, "{what}: {document}");
                assert!(document["data"]["error"]["kind"].is_string(), "{what}");
                error = Some(document);
            }
        }
    }
    if code != 0 {
        assert!(
            error.is_some(),
            "{what}: exit code {code} without an error document"
        );
    }
    error
}

#[test]
fn every_json_document_has_one_versioned_envelope() {
    let fixture = Fixture::new();
    let folder = fixture.0.as_path();
    fs::write(folder.join("note.txt"), b"not an archive").unwrap();
    let cases: &[(&[&str], i32)] = &[
        (&["version", "--json"], 0),
        (&["commands", "--json"], 0),
        (&["doctor", "--json"], 0),
        (&["formats", "--json"], 0),
        (&["list", "--json", "sample.zip"], 0),
        (&["list", "--json", "--container", "sample.zip"], 0),
        (&["info", "--json", "sample.zip"], 0),
        (&["preview", "--json", "--entry", "0", "sample.zip"], 0),
        (&["test", "--json", "sample.zip"], 0),
        (&["hash", "--json", "sample.zip"], 0),
        (
            &[
                "extract",
                "--json",
                "--dry-run",
                "--output",
                "out",
                "sample.zip",
            ],
            0,
        ),
        (&["extract", "--json", "--output", "out", "sample.zip"], 0),
        (&["extract", "--json", "--output", "out", "sample.zip"], 4),
        (
            &[
                "delete",
                "--json",
                "--entry",
                "0",
                "--dry-run",
                "--output",
                "d.zip",
                "sample.zip",
            ],
            0,
        ),
        (
            &[
                "delete",
                "--json",
                "--entry",
                "0",
                "--output",
                "d.zip",
                "sample.zip",
            ],
            0,
        ),
        (
            &[
                "create",
                "--json",
                "--dry-run",
                "note.txt",
                "--output",
                "c.zip",
            ],
            0,
        ),
        (&["create", "--json", "note.txt", "--output", "c.zip"], 0),
        (
            &[
                "list",
                "--json",
                "--list-affected",
                "--include",
                "*.txt",
                "sample.zip",
            ],
            0,
        ),
        (
            &["test", "--json", "--include", "nothing*", "sample.zip"],
            4,
        ),
        (&["list", "--json", "note.txt"], 6),
        (&["list", "--json", "missing.zip"], 4),
        (&["convert", "--json", "sample.zip"], 2),
        (&["list", "--json", "--bogus", "sample.zip"], 2),
        (&["preset", "list", "--json"], 0),
        (
            &[
                "split",
                "--json",
                "--part-size",
                "100",
                "note.txt",
                "--output",
                "parts",
            ],
            0,
        ),
    ];
    for &(args, code) in cases {
        let output = run(folder, args);
        assert_eq!(
            output.status.code(),
            Some(code),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        envelopes(&output, &format!("{args:?}"));
        if code == 0 {
            assert!(!output.stdout.is_empty(), "{args:?}: no result");
        } else {
            assert!(output.stdout.is_empty(), "{args:?}: data with a failure");
        }
    }
}

/// With `--json`, invalid usage is an error document too, from whichever
/// part of the program found it; without it, a line of text.
#[test]
fn invalid_usage_is_an_error_document_with_json_and_text_without() {
    let fixture = Fixture::new();
    let folder = fixture.0.as_path();
    let cases: &[&[&str]] = &[
        &["list", "--bogus", "sample.zip"],
        &["list", "--max-entries", "lots", "sample.zip"],
        &["list", "sample.zip", "--entry"],
        &["info", "--entry", "1", "--entry", "1", "sample.zip"],
        &["extract", "sample.zip"],
        &["create", "sample.zip"],
        &["preset", "rename"],
        &["split", "sample.zip"],
        &["check-volumes"],
        &["version", "extra"],
        &["invented-command"],
    ];
    for &args in cases {
        let text = run(folder, args);
        assert_eq!(text.status.code(), Some(2), "{args:?}");
        assert!(text.stdout.is_empty(), "{args:?}");
        let message = String::from_utf8(text.stderr).unwrap();
        assert!(message.starts_with("arcforge-cli: "), "{args:?}: {message}");

        let mut with_json = args.to_vec();
        with_json.insert(1.min(with_json.len()), "--json");
        let output = run(folder, &with_json);
        assert_eq!(output.status.code(), Some(2), "{with_json:?}");
        assert!(output.stdout.is_empty(), "{with_json:?}");
        let error = envelopes(&output, &format!("{with_json:?}")).unwrap();
        assert_eq!(error["data"]["error"]["kind"], "usage", "{error}");
        let detail = error["data"]["error"]["message"].as_str().unwrap();
        assert!(
            !detail.is_empty() && !detail.starts_with("arcforge-cli"),
            "{error}"
        );
    }
}

/// `--` ends the options: an archive may be called `--json` or start with
/// a dash, and it is read as a path, not as an option.
#[test]
fn an_option_like_name_after_double_dash_is_a_path() {
    let fixture = Fixture::new();
    let folder = fixture.0.as_path();
    for name in ["--json", "-x.zip", "--"] {
        fs::copy(fixture.path(), folder.join(name)).unwrap();
        let text = run(folder, &["list", "--", name]);
        assert!(text.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&text.stdout).contains("hello.txt"),
            "{name}"
        );
        // The name after `--` is no request for JSON.
        assert!(
            serde_json::from_slice::<Value>(&text.stdout).is_err(),
            "{name}"
        );
        let json = run(folder, &["list", "--json", "--", name]);
        assert_eq!(success(json)["kind"], "list", "{name}");
    }
    let refused = run(folder, &["list", "-x.zip"]);
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("use --"));
}

/// A name that is not UTF-8 reaches the file system byte for byte, as the
/// archive and as the destination; nothing is decoded and encoded again.
/// Linux file names may be any bytes; macOS and Windows file systems
/// refuse such names.
#[cfg(target_os = "linux")]
#[test]
fn a_name_that_is_not_utf8_is_used_byte_for_byte() {
    use std::os::unix::ffi::OsStrExt as _;

    let fixture = Fixture::new();
    let folder = fixture.0.as_path();
    let archive = OsStr::from_bytes(b"caf\xe9 \xff.zip");
    let destination = OsStr::from_bytes(b"out-\xfe");
    fs::copy(fixture.path(), folder.join(archive)).unwrap();
    let listing = run_in(
        folder,
        &[
            OsStr::new("list"),
            OsStr::new("--json"),
            OsStr::new("--"),
            archive,
        ],
    );
    assert_eq!(success(listing)["kind"], "list");
    let extracted = run_in(
        folder,
        &[
            OsStr::new("extract"),
            OsStr::new("--json"),
            OsStr::new("--output"),
            destination,
            OsStr::new("--"),
            archive,
        ],
    );
    assert_eq!(success(extracted)["kind"], "extract");
    assert_eq!(
        fs::read(folder.join(destination).join("hello.txt")).unwrap(),
        b"Hello from ArcForge.\n"
    );
}

/// A reader that stops early, as `head` does, closes standard output. The
/// command still finishes its work and exits with the status of that work:
/// 0 for a listing, 10 for a test that found damage. Nothing is written to
/// standard error about the closed pipe.
#[cfg(unix)]
#[test]
fn a_reader_that_closes_standard_output_does_not_change_the_status() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;

    let fixture = Fixture::new();
    let folder = fixture.0.as_path();
    let mut damaged = fs::read(fixture.path()).unwrap();
    let start = damaged
        .windows(5)
        .position(|window| window == b"Hello")
        .expect("the sample stores its first file");
    damaged[start] = b'J';
    fs::write(folder.join("damaged.zip"), damaged).unwrap();
    let cases: &[(&[&str], i32)] = &[
        (&["list", "--json", "sample.zip"], 0),
        (&["list", "sample.zip"], 0),
        (&["list", "--csv", "sample.zip"], 0),
        (&["hash", "sample.zip"], 0),
        (&["commands", "--json"], 0),
        (&["test", "damaged.zip"], 10),
        (&["test", "--json", "damaged.zip"], 10),
    ];
    for &(args, code) in cases {
        let (reader, writer) = UnixStream::pair().unwrap();
        drop(reader);
        let writer: OwnedFd = writer.into();
        let output = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
            .args(args)
            .current_dir(folder)
            .stdout(Stdio::from(writer))
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stderr.is_empty(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// Any other failure to write standard output, such as a full disk, is
/// exit code 1, and with `--json` an `output` error document.
#[cfg(target_os = "linux")]
#[test]
fn a_failed_write_to_standard_output_is_exit_code_1() {
    let fixture = Fixture::new();
    // A listing is written while it is read; the others when they end.
    let cases: [&[&str]; 6] = [
        &["list", "sample.zip"],
        &["list", "--json", "sample.zip"],
        &["version"],
        &["version", "--json"],
        &["info", "--json", "sample.zip"],
        &["commands", "--json"],
    ];
    for args in cases {
        let json = args.contains(&"--json");
        let output = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
            .args(args)
            .current_dir(&fixture.0)
            .stdout(fs::File::create("/dev/full").unwrap())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        if json {
            let error = envelopes(&output, &format!("{args:?}")).unwrap();
            assert_eq!(error["data"]["error"]["kind"], "output", "{stderr}");
        } else {
            assert!(stderr.contains("output failed"), "{stderr}");
        }
    }
}

/// A format ArcForge knows and has no provider for in this build is its
/// own failure, exit code 7, and discovery says the format is not offered.
#[test]
fn a_format_without_a_provider_fails_as_unsupported_and_is_not_offered() {
    let fixture = Fixture::new();
    let folder = fixture.0.as_path();
    fs::write(folder.join("bundle.cab"), b"ISc(\x04\x02\0\x01rest").unwrap();
    let output = run(folder, &["list", "--json", "bundle.cab"]);
    assert_eq!(output.status.code(), Some(7));
    assert!(output.stdout.is_empty());
    let error = envelopes(&output, "installshield").unwrap();
    assert_eq!(error["data"]["open_failure"]["kind"], "unsupported_format");
    assert_eq!(error["data"]["open_failure"]["format"], "InstallShield");

    let formats = success(run(folder, &["formats", "--json"]));
    let installer = formats["data"]["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["id"] == "installshield")
        .unwrap();
    assert_eq!(installer["summary"], "planned", "{installer}");
}

/// The command lines of `--help`, by name.
fn help_commands() -> BTreeSet<String> {
    let output = run(Path::new("."), &["--help"]);
    let help = String::from_utf8(output.stdout).unwrap();
    let commands = help.split("\nOptions:").next().unwrap();
    commands
        .lines()
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .filter_map(|line| line.split_whitespace().next())
        // "edits with --dry-run" describes the edit commands.
        .filter(|name| *name != "edits")
        .map(str::to_owned)
        .collect()
}

/// Help, discovery and dispatch agree: help shows every implemented
/// command and nothing else, each one runs (here, refuses missing
/// arguments as invalid usage), and a planned one fails with exit code 3
/// before it reads anything.
#[test]
fn help_discovery_and_dispatch_list_the_same_commands() {
    let discovered = success(run(Path::new("."), &["commands", "--json"]));
    let mut implemented = BTreeSet::new();
    let mut planned = BTreeSet::new();
    for command in discovered["data"].as_array().unwrap() {
        let name = command["name"].as_str().unwrap().to_owned();
        let fresh = match command["availability"].as_str().unwrap() {
            "implemented" => implemented.insert(name),
            "planned" => planned.insert(name),
            other => panic!("{other}"),
        };
        assert!(fresh, "{command} is listed twice");
        assert!(
            command["description"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
    }
    assert_eq!(help_commands(), implemented);
    let fixture = Fixture::new();
    for name in &implemented {
        let output = run(&fixture.0, &[name.as_str()]);
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(
            matches!(output.status.code(), Some(0 | 2)),
            "{name}: {message}"
        );
        assert!(!message.contains("unknown command"), "{name}: {message}");
    }
    for name in &planned {
        let output = run(&fixture.0, &[name.as_str(), "--json", "missing.zip"]);
        assert_eq!(output.status.code(), Some(3), "{name}");
        let error = envelopes(&output, name).unwrap();
        assert_eq!(error["data"]["error"]["kind"], "not_implemented");
    }
    assert!(implemented.contains("convert"));
}

/// Start `args` with standard error piped, wait until `ready` says the
/// work is under way, send `signal` once and return the result.
#[cfg(unix)]
fn interrupted(
    folder: &Path,
    args: &[&str],
    ready: impl Fn() -> bool,
    signal: rustix::process::Signal,
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"));
    command.args(args).current_dir(folder);
    interrupt_command(&mut command, ready, signal)
}

#[cfg(unix)]
fn interrupt_command(
    command: &mut Command,
    ready: impl Fn() -> bool,
    signal: rustix::process::Signal,
) -> Output {
    use std::time::{Duration, Instant};

    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(300);
    while !ready() {
        if let Some(status) = child.try_wait().unwrap() {
            let output = child.wait_with_output().unwrap();
            panic!(
                "{command:?} ended first: {status} {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("{command:?} never got under way");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    rustix::process::kill_process(rustix::process::Pid::from_child(&child), signal).unwrap();
    child.wait_with_output().unwrap()
}

/// Whether `folder` holds a save's stage with data in it.
#[cfg(unix)]
fn staging(folder: &Path) -> bool {
    fs::read_dir(folder).unwrap().flatten().any(|item| {
        item.file_name()
            .to_string_lossy()
            .starts_with(".arcforge-save-")
            && fs::read_dir(item.path())
                .into_iter()
                .flatten()
                .flatten()
                .any(|file| fs::metadata(file.path()).is_ok_and(|data| data.len() > 0))
    })
}

#[cfg(unix)]
fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A large file of zeros that takes no room on disk.
#[cfg(unix)]
fn sparse_file(path: &Path, length: u64) {
    fs::File::create(path).unwrap().set_len(length).unwrap();
}

/// One Ctrl+C or SIGTERM stops a create and a save at their next check and
/// waits for their own end: the report is the error document `cancelled`
/// with the status the process ends by, and what was kept. Nothing is
/// published; a save says the source is `unchanged`, and it is.
#[cfg(unix)]
#[test]
fn a_stopped_create_or_save_reports_what_it_kept() {
    use std::os::unix::process::ExitStatusExt as _;

    use rustix::process::Signal;

    let fixture = Fixture::new();
    let folder = fixture.0.as_path();
    sparse_file(&folder.join("large.bin"), 2 << 30);
    for (signal, number) in [(Signal::INT, 2), (Signal::TERM, 15)] {
        let out = folder.join(format!("created-{number}"));
        fs::create_dir(&out).unwrap();
        let output = interrupted(
            folder,
            &[
                "create",
                "--json",
                "large.bin",
                "--output",
                &format!("created-{number}/large.zip"),
            ],
            || staging(&out),
            signal,
        );
        assert_eq!(output.status.signal(), Some(number), "{output:?}");
        assert!(output.stdout.is_empty());
        let error = envelopes_of_a_signal(&output, 128 + number);
        assert_eq!(error["data"]["error"]["kind"], "cancelled", "{error}");
        assert!(names_in(&out).is_empty(), "{:?}", names_in(&out));
    }

    let archive = folder.join("sample.zip");
    let before = fs::read(&archive).unwrap();
    let output = interrupted(
        folder,
        &["update", "--json", "sample.zip", "large.bin", "--in-place"],
        || staging(folder),
        Signal::INT,
    );
    assert_eq!(output.status.signal(), Some(2), "{output:?}");
    let error = envelopes_of_a_signal(&output, 130);
    assert_eq!(error["data"]["error"]["kind"], "cancelled", "{error}");
    assert_eq!(error["data"]["outcome"], "unchanged", "{error}");
    assert_eq!(fs::read(&archive).unwrap(), before);
    assert!(!staging(folder));
}

/// Ctrl+C during conversion's decoded spool reports a terminal JSON error,
/// preserves the input, and leaves neither a private spool nor a destination.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_stopped_conversion_removes_its_spool_without_publishing() {
    use std::io::Write as _;
    use std::os::unix::process::ExitStatusExt as _;

    use super::nested::{session_folders, work_folders};

    let fixture = Fixture::new();
    let folder = fixture.0.as_path();
    let temporary = folder.join("tmp");
    let destination = folder.join("out");
    fs::create_dir(&temporary).unwrap();
    fs::create_dir(&destination).unwrap();
    let source = folder.join("large.bin.gz");
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let zeros = vec![0_u8; 1 << 20];
    for _ in 0..128 {
        gzip.write_all(&zeros).unwrap();
    }
    let original = gzip.finish().unwrap();
    fs::write(&source, &original).unwrap();

    let mut command = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"));
    command
        .args(["convert", "--json", "--to", "tar", "--output"])
        .arg(destination.join("converted.tar"))
        .arg(&source)
        .env("TMPDIR", &temporary)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY");
    let output = interrupt_command(
        &mut command,
        || {
            work_folders(&temporary).iter().any(|folder| {
                fs::read_dir(folder)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .any(|file| file.metadata().is_ok_and(|data| data.len() >= 1 << 20))
            })
        },
        rustix::process::Signal::INT,
    );
    assert_eq!(
        output.status.signal(),
        Some(2),
        "conversion did not end by SIGINT"
    );
    assert!(output.stdout.is_empty());
    let error = envelopes_of_a_signal(&output, 130);
    assert_eq!(error["data"]["error"]["kind"], "cancelled");
    assert!(session_folders(&temporary).is_empty());
    assert!(names_in(&destination).is_empty());
    assert!(
        fs::read(source).unwrap() == original,
        "source archive changed"
    );
}

/// A batch that a signal stops after it published some archives keeps
/// them and names them; the status is the signal's, not 4 (#57).
#[cfg(unix)]
#[test]
fn a_stopped_batch_names_the_archives_it_kept() {
    use std::os::unix::process::ExitStatusExt as _;

    let fixture = Fixture::new();
    let folder = fixture.0.as_path();
    fs::write(folder.join("a.txt"), b"small").unwrap();
    sparse_file(&folder.join("b.bin"), 2 << 30);
    let out = folder.join("out");
    fs::create_dir(&out).unwrap();
    let output = interrupted(
        folder,
        &[
            "create",
            "--json",
            "a.txt",
            "b.bin",
            "--separate-into",
            "out",
        ],
        || out.join("a.txt.zip").exists() && staging(&out),
        rustix::process::Signal::INT,
    );
    assert_eq!(output.status.signal(), Some(2), "{output:?}");
    let error = envelopes_of_a_signal(&output, 130);
    let detail = &error["data"]["error"];
    assert_eq!(detail["kind"], "create_batch_incomplete", "{error}");
    assert_eq!(detail["detail"]["cause"]["kind"], "cancelled", "{error}");
    let published = detail["detail"]["published"].as_array().unwrap();
    assert_eq!(published.len(), 1, "{error}");
    assert!(
        published[0]["destination"]
            .as_str()
            .unwrap()
            .ends_with("a.txt.zip")
    );
    assert_eq!(names_in(&out), ["a.txt.zip"]);
}

/// The error document of a command a signal ended: one line on standard
/// error, with the status the shell reports.
#[cfg(unix)]
#[track_caller]
fn envelopes_of_a_signal(output: &Output, code: i32) -> Value {
    let lines: Vec<_> = documents(&output.stderr, false);
    assert_eq!(
        lines.len(),
        1,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let error = lines.into_iter().next().unwrap();
    assert_eq!(error["kind"], "error");
    assert_eq!(error["schema_version"], 1);
    assert_eq!(error["data"]["exit_code"], code, "{error}");
    error
}
