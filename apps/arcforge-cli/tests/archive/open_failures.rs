//! Why a file does not open, with an exit code for each case, and
//! `--scan-entries` for a ZIP without its end (#150).

use super::*;

/// The sample ZIP cut off before its central directory, as an interrupted
/// download leaves it.
fn incomplete(fixture: &Fixture) -> PathBuf {
    let bytes = fs::read(fixture.path()).unwrap();
    let directory = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .expect("the sample has a central directory");
    let path = fixture.0.join("download.zip");
    fs::write(&path, &bytes[..directory]).unwrap();
    path
}

fn failure(path: &Path) -> (i32, Value) {
    let output = cli("list", path, &["--json"]);
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("structured error");
    (output.status.code().unwrap(), value)
}

#[test]
fn each_kind_of_file_that_does_not_open_has_its_own_error_and_exit_code() {
    let fixture = Fixture::new();
    let write = |name: &str, bytes: &[u8]| {
        let path = fixture.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let cases = [
        (write("empty.zip", b""), 5, json!({"kind": "empty"})),
        (
            write("report.zip", b"%PDF-1.7\n%..."),
            6,
            json!({"kind": "not_archive", "content": "a PDF document"}),
        ),
        (
            write("photos.zip", b"MSCF\0\0\0\0more"),
            7,
            json!({"kind": "unsupported_format", "format": "Microsoft Cabinet"}),
        ),
        (
            write("photos.rar", b"Rar!\x1a\x07\x01\x00more"),
            9,
            json!({"kind": "broken_archive", "format": "RAR"}),
        ),
        (
            {
                let path = fixture.0.join("locked.rar");
                fs::copy(
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../tests/fixtures/rars/rar50/header_encrypted.rar"),
                    &path,
                )
                .unwrap();
                path
            },
            15,
            json!({"kind": "password_required"}),
        ),
        (incomplete(&fixture), 8, json!({"kind": "incomplete"})),
    ];
    for (path, code, expected) in cases {
        let (status, value) = failure(&path);
        assert_eq!(status, code, "{value}");
        assert_eq!(value["data"]["exit_code"], code);
        let diagnosis = &value["data"]["open_failure"];
        for (key, wanted) in expected.as_object().unwrap() {
            assert_eq!(&diagnosis[key], wanted, "{value}");
        }
        assert!(diagnosis["technical"].is_string(), "{value}");
    }

    // A damaged directory: its first record lost its signature.
    let mut bytes = fs::read(fixture.path()).unwrap();
    let directory = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    bytes[directory + 3] = 0x7f;
    let (status, value) = failure(&write("damaged.zip", &bytes));
    assert_eq!(status, 9, "{value}");
    assert_eq!(value["data"]["open_failure"]["kind"], "damaged");
}

#[test]
fn text_output_explains_and_offers_the_scan() {
    let fixture = Fixture::new();
    let path = incomplete(&fixture);
    let output = cli("list", &path, &[]);
    assert_eq!(output.status.code(), Some(8));
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(
        text.starts_with("arcforge-cli: “download.zip” is incomplete.\n"),
        "{text}"
    );
    assert!(text.contains("--scan-entries"), "{text}");
    assert!(text.contains("Technical detail: "), "{text}");
    assert!(!text.contains("(null)"));
}

#[test]
fn scan_entries_lists_and_extracts_what_the_headers_describe() {
    let fixture = Fixture::new();
    let path = incomplete(&fixture);
    let before = fs::read(&path).unwrap();
    let listed = success(cli("list", &path, &["--json", "--scan-entries"]));
    let entries = listed["data"]["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 2, "{listed}");
    assert!(
        entries.iter().all(|entry| entry["warnings"][0]
            .as_str()
            .unwrap()
            .starts_with("Recovered")),
        "{listed}"
    );
    assert_eq!(listed["data"]["capabilities"]["id"], "zip-recovered");

    let destination = fixture.0.join("out");
    let output = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(["extract", "--json", "--scan-entries", "--output"])
        .arg(&destination)
        .arg("--")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read(destination.join("hello.txt")).unwrap(),
        b"Hello from ArcForge.\n"
    );
    assert_eq!(fs::read(&path).unwrap(), before, "the scan only reads");

    let refused = cli(
        "delete",
        &path,
        &["--scan-entries", "--entry", "0", "--in-place"],
    );
    assert_eq!(refused.status.code(), Some(2));
}

#[cfg(windows)]
#[test]
fn windows_download_marks_are_checked_before_review_and_extraction() {
    use std::os::windows::fs::OpenOptionsExt as _;

    fn stream(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(":Zone.Identifier");
        PathBuf::from(name)
    }

    let fixture = Fixture::new();
    let complete = fixture.path();
    let recovered = incomplete(&fixture);
    for (archive, scan) in [(&complete, false), (&recovered, true)] {
        let original = fs::read(archive).unwrap();
        let mark = stream(archive);
        let name = archive.file_stem().unwrap();
        let output = fixture.0.join(name);
        let args: &[&str] = if scan { &["--scan-entries"] } else { &[] };
        let mut preview_args = args.to_vec();
        preview_args.push("--dry-run");

        let mut value = b"[ZoneTransfer]\r\nZoneId=3\r\n".to_vec();
        value.resize(64 * 1024, b' ');
        fs::write(&mark, &value).unwrap();
        success(extract(archive, &output, &preview_args));
        assert!(!output.exists());

        // Windows grants sharing per stream. Hold just the alternate stream
        // open exclusively to exercise a read failure of the mark itself.
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&mark)
            .unwrap();
        for mode in [args, preview_args.as_slice()] {
            let failure = archive_failure(extract(archive, &output, mode));
            assert_eq!(failure["data"]["error"]["kind"], "io");
            assert!(!output.exists());
        }
        drop(locked);

        value.push(b' ');
        fs::write(&mark, &value).unwrap();
        for mode in [args, preview_args.as_slice()] {
            let failure = archive_failure(extract(archive, &output, mode));
            assert!(
                failure["data"]["error"]["detail"]
                    .as_str()
                    .is_some_and(|detail| detail.contains("download mark exceeds")),
                "{failure}"
            );
            assert!(!output.exists());
        }

        value.pop();
        fs::write(&mark, &value).unwrap();
        let extracted = success(extract(archive, &output, args));
        assert_eq!(
            extracted["data"]["report"]["download_mark"], "kept",
            "completed extraction should report the copied mark for scan mode {scan}"
        );
        let hello = output.join("hello.txt");
        assert_eq!(fs::read(&hello).unwrap(), b"Hello from ArcForge.\n");
        assert_eq!(fs::read(stream(&hello)).unwrap(), value);
        assert_eq!(fs::read(&mark).unwrap(), value);
        assert_eq!(fs::read(archive).unwrap(), original);
    }
}

/// The user can extract without the archive's download mark. The archive
/// keeps its own, and the report says what happened to it (#142).
#[test]
fn leave_out_download_mark_extracts_files_without_it() {
    #[cfg(windows)]
    fn mark(path: &Path) -> Option<Vec<u8>> {
        let mut name = path.as_os_str().to_owned();
        name.push(":Zone.Identifier");
        fs::read(PathBuf::from(name)).ok()
    }
    #[cfg(windows)]
    fn set_mark(path: &Path) {
        let mut name = path.as_os_str().to_owned();
        name.push(":Zone.Identifier");
        fs::write(PathBuf::from(name), b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    }
    #[cfg(target_os = "macos")]
    fn mark(path: &Path) -> Option<Vec<u8>> {
        let output = Command::new("/usr/bin/xattr")
            .args(["-p", "com.apple.quarantine"])
            .arg(path)
            .output()
            .unwrap();
        output.status.success().then_some(output.stdout)
    }
    #[cfg(target_os = "macos")]
    fn set_mark(path: &Path) {
        let status = Command::new("/usr/bin/xattr")
            .args(["-w", "com.apple.quarantine", "0081;00000000;ArcForge;"])
            .arg(path)
            .status()
            .unwrap();
        assert!(status.success());
    }
    // Other systems have no such mark.
    #[cfg(not(any(windows, target_os = "macos")))]
    fn mark(_: &Path) -> Option<Vec<u8>> {
        None
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    fn set_mark(_: &Path) {}

    let fixture = Fixture::new();
    let archive = fixture.path();
    set_mark(&archive);
    let before = mark(&archive);
    let marks = before.is_some();
    for (folder, args, expected) in [
        ("marked", &[][..], "kept"),
        ("plain", &["--leave-out-download-mark"][..], "left_out"),
    ] {
        let output = fixture.0.join(folder);
        let report = success(extract(&archive, &output, args));
        assert_eq!(
            report["data"]["report"]["download_mark"],
            if marks { expected } else { "absent" }
        );
        assert_eq!(
            mark(&output.join("hello.txt")).is_some(),
            marks && expected == "kept"
        );
    }
    assert_eq!(mark(&archive), before, "the archive keeps its own mark");

    let refused = cli("test", &archive, &["--leave-out-download-mark"]);
    assert_eq!(refused.status.code(), Some(2), "it is an extract option");
}

/// A FIFO given as the archive fails at once, with the reason, rather
/// than waiting for a writer while it says why the open failed (#84).
#[cfg(unix)]
#[test]
fn a_fifo_given_as_the_archive_fails_without_waiting() {
    use std::time::{Duration, Instant};

    let fixture = Fixture::new();
    let fifo = fixture.0.join("archive.zip");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("list")
        .arg(&fifo)
        .arg("--json")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("the CLI waited on the FIFO");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut stderr = String::new();
    std::io::Read::read_to_string(child.stderr.as_mut().unwrap(), &mut stderr).unwrap();
    assert!(!status.success(), "{stderr}");
    let value: Value = serde_json::from_str(&stderr).expect("structured failure");
    assert!(value["data"]["error"].is_object(), "{value}");
}
