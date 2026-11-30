//! `extract --into`: an existing destination, conflict choices and layout.

use super::*;

/// Run `extract` with `args` as given, without the `--output` that
/// [`extract`] adds.
fn extract_with(archive: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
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
    success(cli(
        "create",
        &input,
        &["--json", "--output", archive.to_str().unwrap()],
    ));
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
        (
            "rename",
            vec!["--entry", "0", "--name", "x", "--in-place", "--dry-run"],
        ),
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
