//! `--inner` opens an entry as an archive, `--open-as` chooses how a file
//! is read, and both report where the archive came from (#53).

use super::*;

/// A ZIP of `files`, written by the CLI's own `create` into `name`.
pub(super) fn create_zip(folder: &Path, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
    let inputs = folder.join(format!("{name}.inputs"));
    fs::create_dir(&inputs).unwrap();
    let mut paths = Vec::new();
    for (file, bytes) in files {
        let path = inputs.join(file);
        fs::write(&path, bytes).unwrap();
        paths.push(path);
    }
    let output = folder.join(name);
    let status = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("create")
        .args(&paths)
        .arg("--output")
        .arg(&output)
        .args(["--compression", "stored"])
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
    output
}

/// An outer ZIP holding `notes.txt` and `inner.zip`, which holds
/// `deep.txt`.
fn nested_fixture(fixture: &Fixture) -> PathBuf {
    let inner = create_zip(&fixture.0, "inner.zip", &[("deep.txt", b"deep data\n")]);
    create_zip(
        &fixture.0,
        "outer.zip",
        &[
            ("notes.txt", b"notes\n"),
            ("inner.zip", &fs::read(inner).unwrap()),
        ],
    )
}

fn entry_id(listing: &Value, name: &str) -> u64 {
    listing["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"]["display"] == name)
        .unwrap_or_else(|| panic!("no entry {name}: {listing}"))["id"]
        .as_u64()
        .unwrap()
}

#[test]
fn inner_opens_an_entry_read_only_and_reports_its_nesting_path() {
    let fixture = Fixture::new();
    let outer = nested_fixture(&fixture);
    let original = fs::read(&outer).unwrap();
    let listing = success(cli("list", &outer, &["--json"]));
    let inner = entry_id(&listing, "inner.zip").to_string();
    let notes = entry_id(&listing, "notes.txt").to_string();

    let nested = success(cli("list", &outer, &["--json", "--inner", &inner]));
    assert_eq!(entry_id(&nested, "deep.txt"), 0);

    let info = success(cli("info", &outer, &["--json", "--inner", &inner]));
    let location = &info["data"]["location"];
    assert_eq!(location["layers"].as_array().unwrap().len(), 2);
    assert_eq!(location["layers"][1]["entry"]["name"], "inner.zip");
    assert_eq!(
        location["layers"][1]["entry"]["entry_id"].to_string(),
        inner
    );
    assert_eq!(location["layers"][1]["interpretation"]["id"], "zip@0");
    assert_eq!(info["data"]["nesting_path"], "outer.zip › inner.zip");
    assert!(
        info["data"]["capabilities"]["read_only"]
            .as_str()
            .unwrap()
            .contains("inside")
    );

    let text = cli("info", &outer, &["--inner", &inner]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("Inside: outer.zip › inner.zip\n"), "{text}");
    assert!(
        text.contains("Read-only: yes: This archive is inside “outer.zip”."),
        "{text}"
    );

    // Extracting from the inner archive writes its files only.
    let destination = fixture.0.join("out");
    let extracted = success(extract(&outer, &destination, &["--inner", &inner]));
    assert_eq!(extracted["data"]["report"]["files_written"], 1);
    assert_eq!(
        fs::read(destination.join("deep.txt")).unwrap(),
        b"deep data\n"
    );

    // Saving is turned off at the inner layer, with the reason.
    let copy = fixture.0.join("copy.zip");
    let output = cli(
        "delete",
        &outer,
        &[
            "--json",
            "--inner",
            &inner,
            "--entry",
            "0",
            "--output",
            copy.to_str().unwrap(),
        ],
    );
    let failure = archive_failure(output);
    assert!(
        failure["data"]["error"]["detail"]
            .as_str()
            .unwrap()
            .contains("inside"),
        "{failure}"
    );
    assert!(!copy.exists());

    // An entry that is not an archive says which one and where.
    let output = cli("list", &outer, &["--inner", &notes]);
    assert_eq!(output.status.code(), Some(4));
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(
        message.contains(&format!(
            "entry {notes} (“notes.txt”) of “outer.zip” did not open as an archive"
        )),
        "{message}"
    );
    let output = cli("list", &outer, &["--json", "--inner", "99"]);
    assert_eq!(output.status.code(), Some(4));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["data"]["error"]["kind"], "entry_not_found");
    assert_eq!(value["data"]["inner"]["entry_id"], 99);
    assert_eq!(fs::read(&outer).unwrap(), original);
}

#[test]
fn the_spool_limit_and_usage_errors_are_reported_before_reading() {
    let fixture = Fixture::new();
    let outer = nested_fixture(&fixture);
    let listing = success(cli("list", &outer, &["--json"]));
    let inner = entry_id(&listing, "inner.zip").to_string();
    let output = cli(
        "list",
        &outer,
        &["--json", "--inner", &inner, "--max-spool-bytes", "10"],
    );
    assert_eq!(output.status.code(), Some(4));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["data"]["error"]["kind"], "limit_exceeded");

    for args in [
        &["--inner", "x"][..],
        &["--inner", "1="],
        &["--open-as", ""],
        &["--max-spool-bytes", "100"],
        &["--inner", "1", "--max-spool-bytes", "0"],
        &["--scan-entries", "--inner", "1"],
        &["--scan-entries", "--open-as", "zip"],
        &["--open-as", "zip", "--open-as", "zip"],
    ] {
        let output = cli("list", &outer, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty());
    }
}

/// A read limit a script sets bounds the whole chain: the outer open, the
/// copy of the entry and the inner open together, not each on its own.
#[test]
fn a_script_s_read_limit_bounds_every_layer_together() {
    let fixture = Fixture::new();
    let payload: Vec<u8> = (0..400_000_u32).map(|value| (value % 251) as u8).collect();
    let inner = create_zip(&fixture.0, "inner.zip", &[("payload.bin", &payload)]);
    let inner = fs::read(inner).unwrap();
    let outer = create_zip(&fixture.0, "outer.zip", &[("inner.zip", &inner)]);
    let listing = success(cli("list", &outer, &["--json"]));
    let id = entry_id(&listing, "inner.zip").to_string();
    // Each step reads less than this, at most the inner archive's length
    // and its own records; together they read more.
    let limit = (inner.len() + 60_000).to_string();
    let alone = success(cli("list", &outer, &["--json", "--max-read-bytes", &limit]));
    assert_eq!(entry_id(&alone, "inner.zip").to_string(), id);
    let output = cli(
        "list",
        &outer,
        &["--json", "--inner", &id, "--max-read-bytes", &limit],
    );
    assert_eq!(
        output.status.code(),
        Some(4),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["data"]["error"]["kind"], "limit_exceeded");
    // Without a limit the same chain opens.
    let nested = success(cli("list", &outer, &["--json", "--inner", &id]));
    entry_id(&nested, "payload.bin");
}

/// What the chain of opens read is gone for the operation that follows:
/// with the smallest read limit that opens an `--inner` archive, nothing is
/// left to extract from it, and with more the extraction gets the rest.
#[test]
fn the_operation_after_an_inner_open_gets_what_the_chain_left() {
    let fixture = Fixture::new();
    // Bytes that do not compress, so extracting reads about as much again.
    let mut state = 0x2545_f491_u32;
    let payload: Vec<u8> = (0..300_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect();
    let inner = create_zip(&fixture.0, "inner.zip", &[("payload.bin", &payload)]);
    let inner = fs::read(inner).unwrap();
    let outer = create_zip(&fixture.0, "outer.zip", &[("inner.zip", &inner)]);
    let id = entry_id(&success(cli("list", &outer, &["--json"])), "inner.zip").to_string();
    let listing = success(cli("list", &outer, &["--json", "--inner", &id]));
    let payload_id = entry_id(&listing, "payload.bin").to_string();
    let opens = |bytes: u64| {
        cli(
            "list",
            &outer,
            &["--inner", &id, "--max-read-bytes", &bytes.to_string()],
        )
        .status
        .success()
    };
    let (mut low, mut high) = (1_u64, 64 << 20);
    assert!(opens(high));
    while low < high {
        let middle = low + (high - low) / 2;
        if opens(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    let chain = low;
    // The copy of the inner archive is charged with both opens.
    assert!(chain > inner.len() as u64, "{chain}");

    let limited = extract(
        &outer,
        &fixture.0.join("limited"),
        &[
            "--inner",
            &id,
            "--entry",
            &payload_id,
            "--max-read-bytes",
            &chain.to_string(),
        ],
    );
    let error = archive_failure(limited);
    assert_eq!(error["data"]["error"]["kind"], "limit_exceeded");
    let destination = fixture.0.join("extracted");
    let extracted = extract(
        &outer,
        &destination,
        &[
            "--inner",
            &id,
            "--entry",
            &payload_id,
            "--max-read-bytes",
            &(chain + 2 * payload.len() as u64).to_string(),
        ],
    );
    assert!(
        extracted.status.success(),
        "{}",
        String::from_utf8_lossy(&extracted.stderr)
    );
    assert_eq!(fs::read(destination.join("payload.bin")).unwrap(), payload);
}

#[test]
fn a_program_with_a_zip_opens_read_only_and_other_content_needs_open_as() {
    let fixture = Fixture::new();
    let archive = create_zip(&fixture.0, "payload.zip", &[("readme.txt", b"hello\n")]);
    let zip = fs::read(&archive).unwrap();

    let mut program = b"MZ\x90\0".to_vec();
    program.resize(4096, 0);
    program.extend_from_slice(&zip);
    let setup = fixture.0.join("setup.exe");
    fs::write(&setup, &program).unwrap();
    let listing = success(cli("list", &setup, &["--json"]));
    assert_eq!(entry_id(&listing, "readme.txt"), 0);
    let text = String::from_utf8(cli("info", &setup, &[]).stdout).unwrap();
    assert!(
        text.contains("Opened as: ZIP archive at byte 4,096 (zip@4096)\n"),
        "{text}"
    );
    assert!(
        text.contains(
            "Read-only: yes: This ZIP archive is part of a larger file, after a Windows program."
        ),
        "{text}"
    );

    // An image with a ZIP appended is offered, never opened by default.
    let mut image = b"\x89PNG\r\n\x1a\n".to_vec();
    image.resize(700, 1);
    image.extend_from_slice(&zip);
    let picture = fixture.0.join("picture.png");
    fs::write(&picture, &image).unwrap();
    let output = cli("list", &picture, &["--json"]);
    assert_eq!(output.status.code(), Some(16));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["data"]["exit_code"], 16);
    assert_eq!(
        value["data"]["open_failure"]["kind"],
        "interpretation_required"
    );
    assert_eq!(
        value["data"]["open_failure"]["interpretations"][0]["id"],
        "zip@700"
    );
    let output = cli("list", &picture, &[]);
    assert_eq!(output.status.code(), Some(16));
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(
        message.contains("“picture.png” has an archive inside it."),
        "{message}"
    );
    assert!(message.contains("  --open-as zip@700    "), "{message}");
    for choice in ["zip@700", "zip"] {
        let listing = success(cli("list", &picture, &["--json", "--open-as", choice]));
        assert_eq!(entry_id(&listing, "readme.txt"), 0);
    }
    // A choice that names none of them lists them again.
    let output = cli("list", &picture, &["--open-as", "rar@0"]);
    assert_eq!(output.status.code(), Some(16));
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(message.contains("“rar@0” does not name"), "{message}");

    // A ZIP chosen explicitly at the start of a file is the ordinary one,
    // and stays writable.
    let info = success(cli("info", &archive, &["--json", "--open-as", "zip@0"]));
    assert!(info["data"]["capabilities"]["read_only"].is_null());
}

/// A ZIP holding one stored entry `name` of `length` zero bytes, with the
/// data left as a hole in a sparse file. Its CRC is not computed: the test
/// that uses it ends the command before the entry is read to its end.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn sparse_zip(path: &Path, name: &str, length: u32) {
    use std::io::{Seek as _, SeekFrom, Write as _};
    let mut local = Vec::new();
    local.extend_from_slice(b"PK\x03\x04");
    local.extend_from_slice(&20_u16.to_le_bytes());
    local.extend_from_slice(&[0; 4]);
    local.extend_from_slice(&0_u16.to_le_bytes());
    local.extend_from_slice(&0x21_u16.to_le_bytes());
    local.extend_from_slice(&0_u32.to_le_bytes());
    local.extend_from_slice(&length.to_le_bytes());
    local.extend_from_slice(&length.to_le_bytes());
    local.extend_from_slice(&(name.len() as u16).to_le_bytes());
    local.extend_from_slice(&0_u16.to_le_bytes());
    local.extend_from_slice(name.as_bytes());
    let mut central = Vec::new();
    central.extend_from_slice(b"PK\x01\x02");
    central.extend_from_slice(&20_u16.to_le_bytes());
    central.extend_from_slice(&local[4..30]);
    // Comment length, disk, internal and external attributes.
    central.extend_from_slice(&[0; 10]);
    central.extend_from_slice(&0_u32.to_le_bytes());
    central.extend_from_slice(name.as_bytes());
    let central_offset = local.len() as u32 + length;
    let mut end = Vec::new();
    end.extend_from_slice(b"PK\x05\x06");
    end.extend_from_slice(&[0; 4]);
    end.extend_from_slice(&1_u16.to_le_bytes());
    end.extend_from_slice(&1_u16.to_le_bytes());
    end.extend_from_slice(&(central.len() as u32).to_le_bytes());
    end.extend_from_slice(&central_offset.to_le_bytes());
    end.extend_from_slice(&0_u16.to_le_bytes());
    let mut file = fs::File::create(path).unwrap();
    file.write_all(&local).unwrap();
    file.seek(SeekFrom::Start(u64::from(central_offset)))
        .unwrap();
    file.write_all(&central).unwrap();
    file.write_all(&end).unwrap();
}

/// The folders of the temporary sessions under `temporary`, a `TMPDIR` of
/// the test's own: `<TMPDIR>/arcforge-<uid>/session-<id>`. Every one there
/// belongs to the command the test ran.
pub(super) fn session_folders(temporary: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for root in fs::read_dir(temporary).unwrap().flatten() {
        for session in fs::read_dir(root.path()).into_iter().flatten().flatten() {
            found.push(session.path());
        }
    }
    found
}

/// The private folders of those sessions, where a copy lives:
/// `<session>/work-<n>/inner.zip`.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn work_folders(temporary: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for session in session_folders(temporary) {
        for folder in fs::read_dir(session).into_iter().flatten().flatten() {
            if folder.file_name().to_string_lossy().starts_with("work-") {
                found.push(folder.path());
            }
        }
    }
    found
}

/// Start listing `--inner 0` of a 1 GiB sparse entry with `temporary` as
/// `TMPDIR`, send `signal` once its private copy has started, and return
/// how the command ended.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn signal_during_copy(
    fixture: &Fixture,
    temporary: &Path,
    signal: rustix::process::Signal,
) -> std::process::ExitStatus {
    use std::time::{Duration, Instant};

    let outer = fixture.0.join("sparse.zip");
    sparse_zip(&outer, "inner.zip", 1 << 30);
    let mut child = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("list")
        .arg(&outer)
        .args(["--inner", "0", "--json"])
        .env("TMPDIR", temporary)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let copying = |temporary: &Path| {
        work_folders(temporary)
            .iter()
            .any(|folder| fs::metadata(folder.join("inner.zip")).is_ok_and(|data| data.len() > 0))
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    while !copying(temporary) {
        if let Some(status) = child.try_wait().unwrap() {
            let mut stderr = String::new();
            std::io::Read::read_to_string(child.stderr.as_mut().unwrap(), &mut stderr).unwrap();
            panic!("the command ended before the copy started: {status} {stderr}");
        }
        assert!(Instant::now() < deadline, "no private copy appeared");
        std::thread::sleep(Duration::from_millis(2));
    }
    rustix::process::kill_process(rustix::process::Pid::from_child(&child), signal).unwrap();
    child.wait().unwrap()
}

/// Ctrl+C while an `--inner` entry is being copied removes the private copy
/// and its folder, and the command still ends by the signal, which a shell
/// reports as exit status 130.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn an_interrupt_removes_the_private_copy_and_ends_by_the_signal() {
    use std::os::unix::process::ExitStatusExt as _;

    let fixture = Fixture::new();
    let temporary = fixture.0.join("tmp");
    fs::create_dir(&temporary).unwrap();
    let status = signal_during_copy(&fixture, &temporary, rustix::process::Signal::INT);
    assert_eq!(status.signal(), Some(2), "{status}");
    assert_eq!(
        work_folders(&temporary),
        Vec::<PathBuf>::new(),
        "a private copy was left behind"
    );
}

/// A command leaves no folder of its own in the recovery root: not when it
/// ends normally after an `--inner` copy, not on Ctrl+C and not on
/// SIGTERM. The session's marker, lock and folder go once its copies are
/// gone, so a user who only runs the CLI collects nothing there.
#[test]
fn a_command_leaves_no_session_folder_whether_it_ends_or_is_stopped() {
    let fixture = Fixture::new();
    let outer = nested_fixture(&fixture);
    let temporary = fixture.0.join("tmp-finished");
    fs::create_dir(&temporary).unwrap();
    let listing = success(cli("list", &outer, &["--json"]));
    let inner = entry_id(&listing, "inner.zip").to_string();
    let output = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("list")
        .arg(&outer)
        .args(["--json", "--inner", &inner])
        .env("TMPDIR", &temporary)
        .env("TMP", &temporary)
        .env("TEMP", &temporary)
        .output()
        .unwrap();
    let nested = success(output);
    entry_id(&nested, "deep.txt");
    // The copy was made in this recovery root, and nothing of it is left.
    assert_eq!(fs::read_dir(&temporary).unwrap().count(), 1);
    assert_eq!(session_folders(&temporary), Vec::<PathBuf>::new());

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    for (signal, number) in [
        (rustix::process::Signal::INT, 2),
        (rustix::process::Signal::TERM, 15),
    ] {
        use std::os::unix::process::ExitStatusExt as _;

        let temporary = fixture.0.join(format!("tmp-{number}"));
        fs::create_dir(&temporary).unwrap();
        let status = signal_during_copy(&fixture, &temporary, signal);
        assert_eq!(status.signal(), Some(number), "{status}");
        assert_eq!(
            session_folders(&temporary),
            Vec::<PathBuf>::new(),
            "the session of the stopped command was left behind"
        );
    }
}
