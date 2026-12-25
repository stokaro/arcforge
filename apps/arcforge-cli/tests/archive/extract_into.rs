//! `extract --into`: an existing destination, conflict choices and layout.

use super::*;

/// Run `extract` with `args` as given, without the `--output` that
/// [`extract`] adds.
fn extract_with(archive: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("extract")
        .args(args)
        .arg("--")
        .arg(archive)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run extraction without a display")
}

fn keep_both_name(stem: &str, extension: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("{stem} 2{extension}")
    } else {
        format!("{stem} (2){extension}")
    }
}

/// An existing destination holding `hello.txt` and `folder/keep.txt`.
fn occupied(fixture: &Fixture) -> PathBuf {
    let destination = fixture.0.join("existing");
    fs::create_dir_all(destination.join("folder")).unwrap();
    fs::write(destination.join("hello.txt"), b"old").unwrap();
    fs::write(destination.join("folder/keep.txt"), b"keep").unwrap();
    destination
}

fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_failed_extraction_reports_retained_files_and_preserves_a_failed_replacement() {
    let fixture = Fixture::new();
    let first = fixture.0.join("01-good.txt");
    let broken = fixture.0.join("02-damaged.txt");
    let later = fixture.0.join("03-later.txt");
    let good = b"verified first member";
    let damaged = b"damaged fixture content";
    fs::write(&first, good).unwrap();
    fs::write(&broken, damaged).unwrap();
    fs::write(&later, b"last member").unwrap();

    let archive = fixture.0.join("partial.zip");
    success(
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["create", "--json", "--compression", "stored", "--"])
            .arg(&archive)
            .args([&first, &broken, &later])
            .output()
            .unwrap(),
    );
    let mut source = fs::read(&archive).unwrap();
    let payload = source
        .windows(damaged.len())
        .position(|bytes| bytes == damaged)
        .unwrap();
    source[payload] = b'D';
    fs::write(&archive, &source).unwrap();

    for replace in [false, true] {
        let destination = fixture.0.join(if replace { "existing" } else { "new" });
        let previous = b"old content to keep";
        let damaged_path = destination.join("02-damaged.txt");
        let failure = if replace {
            fs::create_dir(&destination).unwrap();
            fs::write(&damaged_path, previous).unwrap();
            archive_failure(extract_with(
                &archive,
                &[
                    "--json",
                    "--into",
                    destination.to_str().unwrap(),
                    "--choice",
                    "02-damaged.txt=replace",
                ],
            ))
        } else {
            archive_failure(extract(&archive, &destination, &[]))
        };
        let report = &failure["data"]["extraction"];
        assert_eq!(report["status"], "failed");
        assert_eq!(report["destination_created"], !replace);
        assert_eq!(report["completed_entries"], json!([0]));
        assert_eq!(report["files_written"], 1);
        assert_eq!(report["entries_planned"], 3);
        assert_eq!(report["bytes_written"], good.len() + damaged.len());
        assert_eq!(report["crc32_verified"], false);
        assert_eq!(report["error"]["kind"], "invalid_archive");
        assert_eq!(report["replaced"], json!([]));
        assert_eq!(
            report["incomplete"],
            json!({
                "entry_id": 1,
                "path": "02-damaged.txt",
                "bytes_written": damaged.len(),
                "replacing": replace,
            })
        );
        let expected = if replace {
            previous.as_slice()
        } else {
            b"Damaged fixture content"
        };
        assert_eq!(fs::read(damaged_path).unwrap(), expected);
        assert_eq!(fs::read(destination.join("01-good.txt")).unwrap(), good);
        assert_eq!(names(&destination), ["01-good.txt", "02-damaged.txt"]);
        assert_eq!(fs::read(&archive).unwrap(), source);
    }
}

#[test]
fn into_previews_refuses_and_then_applies_the_chosen_actions() {
    let fixture = Fixture::new();
    let original = fs::read(fixture.path()).unwrap();
    let destination = occupied(&fixture);
    let into = destination.to_str().unwrap();

    let preview = success(extract_with(
        &fixture.path(),
        &["--json", "--dry-run", "--into", into],
    ));
    assert_eq!(preview["kind"], "extract_preview");
    let data = &preview["data"];
    assert_eq!(data["placement"], "existing_directory");
    assert_eq!(data["blocked"], 1);
    assert_eq!(data["created"], 1, "folder/Привет.txt");
    let items = data["items"].as_array().unwrap();
    assert!(items.contains(&json!({
        "entry_id": 0, "path": "hello.txt", "directory": false,
        "existing": "file", "action": "blocked", "reason": "exists"
    })));
    assert!(items.contains(&json!({
        "entry_id": null, "path": "folder", "directory": true,
        "existing": "directory", "action": "merge"
    })));
    assert_eq!(names(&destination), ["folder", "hello.txt"]);

    let text = extract_with(&fixture.path(), &["--dry-run", "--into", into]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("\nhello.txt: blocked (exists)\n"), "{text}");
    assert!(text.contains("\nfolder/: merge\n"), "{text}");
    assert!(text.contains("Blocked: 1."), "{text}");

    let failure = archive_failure(extract_with(&fixture.path(), &["--json", "--into", into]));
    assert_eq!(
        failure["data"]["error"],
        json!({"kind": "output_conflicts", "detail": {"count": 1, "paths": ["hello.txt"]}})
    );
    assert_eq!(fs::read(destination.join("hello.txt")).unwrap(), b"old");
    assert!(!destination.join("folder/Привет.txt").exists());

    let result = success(extract_with(
        &fixture.path(),
        &["--json", "--into", into, "--choice", "hello.txt=keep-both"],
    ));
    let report = &result["data"]["report"];
    assert_eq!(report["status"], "completed");
    assert_eq!(report["destination_created"], false);
    assert_eq!(report["directories_merged"], 1);
    let kept = keep_both_name("hello", ".txt");
    assert_eq!(
        report["kept_both"],
        json!([{"entry_id": 0, "path": "hello.txt", "written": kept}])
    );
    assert_eq!(fs::read(destination.join("hello.txt")).unwrap(), b"old");
    assert_eq!(
        fs::read(destination.join(&kept)).unwrap(),
        b"Hello from ArcForge.\n"
    );
    assert_eq!(
        fs::read(destination.join("folder/keep.txt")).unwrap(),
        b"keep"
    );

    let result = extract_with(&fixture.path(), &["--into", into, "--if-exists", "replace"]);
    assert!(result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("\nReplaced: hello.txt\n"), "{text}");
    assert!(text.contains("\nReplaced: folder/Привет.txt\n"), "{text}");
    assert!(text.contains("\nFolders merged: 1\n"), "{text}");
    assert_eq!(
        fs::read(destination.join("hello.txt")).unwrap(),
        b"Hello from ArcForge.\n"
    );

    let result = success(extract_with(
        &fixture.path(),
        &["--json", "--into", into, "--if-exists", "skip"],
    ));
    let report = &result["data"]["report"];
    assert_eq!(report["files_written"], 0);
    assert_eq!(report["skipped"].as_array().unwrap().len(), 2);
    assert_eq!(report["skipped"][0]["reason"], "chosen");
    assert_eq!(fs::read(fixture.path()).unwrap(), original);
}

#[test]
fn flat_extraction_writes_every_file_at_the_top() {
    let fixture = Fixture::new();
    let destination = fixture.0.join("flat");
    let result = success(extract(&fixture.path(), &destination, &["--flat"]));
    assert_eq!(result["data"]["report"]["files_written"], 2);
    assert_eq!(names(&destination), ["hello.txt", "Привет.txt"]);
}

#[test]
fn preserve_metadata_previews_and_restores_a_file_without_changing_defaults() {
    use std::time::{Duration, UNIX_EPOCH};

    let fixture = Fixture::new();
    let input = fixture.0.join("report.txt");
    fs::write(&input, b"payload").unwrap();
    let seconds = 1_600_000_004;
    let modified = UNIX_EPOCH + Duration::from_secs(seconds);
    fs::OpenOptions::new()
        .write(true)
        .open(&input)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let archive = fixture.0.join("dated.zip");
    success(create(&archive, &input, &["--json"]));
    let original = fs::read(&archive).unwrap();
    let destination = fixture.0.join("preserved");
    let preview = success(extract(
        &archive,
        &destination,
        &["--dry-run", "--preserve-metadata"],
    ));
    assert!(!destination.exists());
    let policy = &preview["data"]["metadata_policy"];
    assert_eq!(policy["operation"], "extract_with_metadata");
    assert_eq!(preview["data"]["metadata"][0]["path"], "report.txt");
    assert_eq!(
        preview["data"]["metadata"][0]["modification_time"],
        json!({"action": "restore", "utc_seconds": seconds})
    );
    let report = success(extract(&archive, &destination, &["--preserve-metadata"]));
    assert_eq!(report["data"]["report"]["metadata_policy"], *policy);
    assert_eq!(
        report["data"]["report"]["metadata"]["modification_times_restored"],
        1
    );
    assert_eq!(
        fs::metadata(destination.join("report.txt"))
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );
    assert_eq!(
        fs::read(destination.join("report.txt")).unwrap(),
        b"payload"
    );

    let ordinary = fixture.0.join("ordinary");
    let report = success(extract(&archive, &ordinary, &[]));
    assert_eq!(
        report["data"]["report"]["metadata_policy"]["operation"],
        "extract"
    );
    assert!(report["data"]["report"].get("metadata").is_none());
    assert_ne!(
        fs::metadata(ordinary.join("report.txt"))
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );
    assert_eq!(fs::read(archive).unwrap(), original);
}

/// The second of two entries with one name gets a number (#1059), and
/// `--names stop` ends the command before anything is written (#990).
#[test]
fn a_name_the_folder_cannot_use_gets_a_new_one_unless_the_command_stops() {
    let fixture = Fixture::adapter_inventory();
    let archive = fixture.path();
    let destination = fixture.0.join("out");
    let output = destination.to_str().unwrap();
    let new = "same (1).txt";
    let line = format!("New name: same.txt as {new} (another item has this name)\n");

    let refused = extract_with(&archive, &["--output", output, "--names", "stop"]);
    assert_eq!(refused.status.code(), Some(4));
    let text =
        String::from_utf8(refused.stderr).unwrap() + &String::from_utf8_lossy(&refused.stdout);
    assert!(text.contains(&line), "{text}");
    assert!(
        text.contains("Nothing was written. Without --names stop,"),
        "{text}"
    );
    assert!(!destination.exists());
    for more in [&["--names", "stop"][..], &["--names", "stop", "--dry-run"]] {
        let failure = archive_failure(extract(&archive, &destination, more));
        assert_eq!(failure["data"]["error"]["kind"], "path_collision");
    }

    let preview = extract_with(&archive, &["--output", output, "--dry-run"]);
    assert!(preview.status.success());
    let text = String::from_utf8(preview.stdout).unwrap();
    assert!(text.contains(&line), "{text}");
    assert!(text.contains("Nothing is blocked"), "{text}");
    assert!(!destination.exists());

    let shown = fixture.0.join("shown");
    let extracted = extract_with(&archive, &["--output", shown.to_str().unwrap()]);
    assert!(extracted.status.success());
    let text = String::from_utf8(extracted.stdout).unwrap();
    assert!(text.contains(&line), "{text}");

    let report = success(extract(&archive, &destination, &[]));
    let report = &report["data"]["report"];
    assert_eq!(report["files_written"], 3);
    assert_eq!(
        report["changed_names"],
        json!([{
            "entry_id": 1,
            "path": "same.txt",
            "written": new,
            "directory": false,
            "problem": "taken",
        }])
    );
    assert_eq!(names(&destination), sorted(["folder", "same.txt", new]));

    // A file that has the new name stays, and one path can be left out.
    fs::write(destination.join(new), b"mine").unwrap();
    let again = &["--into", output, "--json", "--if-exists", "replace"];
    let report = success(extract_with(&archive, again));
    let report = &report["data"]["report"];
    assert_eq!(report["changed_names"][0]["written"], "same (2).txt");
    assert_eq!(fs::read(destination.join(new)).unwrap(), b"mine");
    // The path that `--dry-run` lists, and the one before the disk was asked.
    fs::remove_file(destination.join("same (2).txt")).unwrap();
    for choice in ["same (2).txt=skip", "same (1).txt=skip"] {
        let left_out = [again.as_slice(), &["--choice", choice]].concat();
        let report = success(extract_with(&archive, &left_out));
        assert_eq!(report["data"]["report"]["files_written"], 2);
        assert_eq!(fs::read(destination.join(new)).unwrap(), b"mine");
        assert_eq!(names(&destination), sorted(["folder", "same.txt", new]));
    }
}

fn sorted<const N: usize>(names: [&str; N]) -> Vec<String> {
    let mut names = names.map(str::to_owned).to_vec();
    names.sort();
    names
}

#[test]
fn placement_options_are_checked_before_anything_is_opened() {
    let fixture = Fixture::new();
    let destination = occupied(&fixture);
    let into = destination.to_str().unwrap();
    for args in [
        vec!["--into", into, "--output", "other"],
        vec!["--into", ""],
        vec!["--into", into, "--if-exists", "merge"],
        vec!["--into", into, "--folders", "replace"],
        vec!["--into", into, "--folders", "keep-newer"],
        vec!["--into", into, "--if-exists", "overwrite"],
        vec!["--into", into, "--choice", "hello.txt"],
        vec!["--into", into, "--choice", "=skip"],
        vec!["--into", into, "--choice", "hello.txt=later"],
        vec![
            "--into",
            into,
            "--choice",
            "hello.txt=skip",
            "--choice",
            "hello.txt=stop",
        ],
        vec!["--into", into, "--flat", "--flat"],
    ] {
        let invalid = extract_with(&fixture.path(), &args);
        assert_eq!(invalid.status.code(), Some(2), "{args:?}");
        assert!(invalid.stdout.is_empty());
    }
    for (command, args) in [
        ("list", vec!["--flat"]),
        ("test", vec!["--if-exists", "skip"]),
        ("delete", vec!["--entry", "0", "--in-place", "--into", into]),
        ("list", vec!["--dry-run"]),
    ] {
        let invalid = cli(command, &fixture.path(), &args);
        assert_eq!(invalid.status.code(), Some(2), "{command} {args:?}");
    }
    let missing = fixture.0.join("missing");
    let failure = archive_failure(extract_with(
        &fixture.path(),
        &["--json", "--into", missing.to_str().unwrap()],
    ));
    assert_eq!(failure["data"]["error"]["kind"], "invalid_destination");
    assert!(!missing.exists());
    let failure = archive_failure(extract_with(
        &fixture.path(),
        &["--json", "--into", into, "--choice", "missing.txt=skip"],
    ));
    assert_eq!(failure["data"]["error"]["kind"], "unsupported");
    assert_eq!(names(&destination), ["folder", "hello.txt"]);
    assert_eq!(names(&destination.join("folder")), ["keep.txt"]);
}

/// Ctrl+C or SIGTERM during an extraction cancels it, and its report gives
/// the status the shell then sees: 130 for SIGINT and 143 for SIGTERM
/// (#458).
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_signal_during_an_extraction_reports_the_status_the_shell_sees() {
    use std::os::unix::process::ExitStatusExt as _;
    use std::time::{Duration, Instant};

    use rustix::process::Signal;

    use super::nested::sparse_zip;

    /// Whether a file under `folder` has data in it yet.
    fn writing(folder: &Path) -> bool {
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .any(|item| {
                let path = item.path();
                if path.is_dir() {
                    writing(&path)
                } else {
                    fs::metadata(&path).is_ok_and(|data| data.len() > 0)
                }
            })
    }

    let fixture = Fixture::new();
    let archive = fixture.0.join("sparse.zip");
    sparse_zip(&archive, "target", 1 << 30);
    for (signal, number, code) in [(Signal::INT, 2, 130), (Signal::TERM, 15, 143)] {
        let destination = fixture.0.join(format!("out-{number}"));
        let mut child = Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["extract", "--json", "--output"])
            .arg(&destination)
            .arg("--")
            .arg(&archive)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(120);
        while !writing(&destination) {
            if let Some(status) = child.try_wait().unwrap() {
                let mut stderr = String::new();
                std::io::Read::read_to_string(child.stderr.as_mut().unwrap(), &mut stderr).unwrap();
                panic!("the extraction ended before it wrote anything: {status} {stderr}");
            }
            assert!(Instant::now() < deadline, "the extraction wrote nothing");
            std::thread::sleep(Duration::from_millis(2));
        }
        rustix::process::kill_process(rustix::process::Pid::from_child(&child), signal).unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(
            output.status.signal(),
            Some(number),
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(report["data"]["exit_code"], code, "{report}");
        assert_eq!(
            report["data"]["extraction"]["status"], "cancelled",
            "{report}"
        );
        assert_eq!(report["data"]["error"]["kind"], "cancelled", "{report}");
    }
}

/// Ctrl+C while a replacement is staged in the session folder, because
/// other accounts can write to the destination, removes the stage with the
/// private copies, and then the session folder. The old file stays.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn an_interrupt_removes_a_stage_in_the_session_folder() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::process::ExitStatusExt as _;
    use std::time::{Duration, Instant};

    use super::nested::{session_folders, sparse_zip, work_folders};

    let fixture = Fixture::new();
    let temporary = fixture.0.join("tmp");
    fs::create_dir(&temporary).unwrap();
    let archive = fixture.0.join("sparse.zip");
    sparse_zip(&archive, "target", 1 << 30);
    let destination = fixture.0.join("shared");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("target"), b"old").unwrap();
    fs::set_permissions(&destination, fs::Permissions::from_mode(0o777)).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("extract")
        .args(["--into", destination.to_str().unwrap()])
        .args(["--if-exists", "replace", "--"])
        .arg(&archive)
        .env("TMPDIR", &temporary)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let staging = |temporary: &Path| {
        work_folders(temporary).iter().any(|folder| {
            fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .any(|stage| {
                    fs::metadata(stage.path().join("payload.part")).is_ok_and(|data| data.len() > 0)
                })
        })
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    while !staging(&temporary) {
        if let Some(status) = child.try_wait().unwrap() {
            let mut stderr = String::new();
            std::io::Read::read_to_string(child.stderr.as_mut().unwrap(), &mut stderr).unwrap();
            panic!("the command ended before it staged the replacement: {status} {stderr}");
        }
        assert!(
            Instant::now() < deadline,
            "no stage appeared in the session folder"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    rustix::process::kill_process(
        rustix::process::Pid::from_child(&child),
        rustix::process::Signal::INT,
    )
    .unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(2), "{status}");
    assert_eq!(
        session_folders(&temporary),
        Vec::<PathBuf>::new(),
        "the stage kept the session folder"
    );
    assert_eq!(names(&destination), ["target"]);
    assert_eq!(fs::read(destination.join("target")).unwrap(), b"old");
}
