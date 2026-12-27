//! Volume sets through the CLI (#84, #1125): a set that RAR wrote opens from
//! any volume, a missing volume exits 17 and can be named with --sidecar,
//! and a refused one exits 18.

use super::*;

/// The paths a report lists, from their native bytes; each display path
/// names the same file as text.
pub(super) fn native_paths(records: &Value) -> Vec<PathBuf> {
    records
        .as_array()
        .unwrap_or_else(|| panic!("a list of paths: {records}"))
        .iter()
        .map(|record| {
            let path = PathBuf::from(super::decode_inventory_path(&record["native_path"]));
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            assert!(
                record["display_path"]
                    .as_str()
                    .is_some_and(|display| display.ends_with(&name)),
                "{record}"
            );
            path
        })
        .collect()
}

/// Copy the fixture volumes `names` (under `tests/fixtures/rars`) into
/// the test's folder and return the copies in order.
fn volumes(fixture: &Fixture, names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|name| {
            let from = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/rars")
                .join(name);
            let to = fixture.0.join(from.file_name().expect("a file name"));
            fs::copy(&from, &to).expect("copy a fixture volume");
            to
        })
        .collect()
}

const MULTIVOL: [&str; 3] = [
    "rar50/multivol.part1.rar",
    "rar50/multivol.part2.rar",
    "rar50/multivol.part3.rar",
];

fn failure(output: &Output, code: i32) -> Value {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stderr).expect("structured failure");
    assert_eq!(value["data"]["exit_code"], code);
    value
}

fn detail(info: &Value, label: &str) -> Option<String> {
    info["data"]["properties"]["format_details"]
        .as_array()
        .unwrap()
        .iter()
        .find(|detail| detail["label"] == label)
        .map(|detail| detail["value"].as_str().unwrap().to_owned())
}

#[test]
fn a_volume_set_opens_from_its_last_volume_and_extracts() {
    let fixture = Fixture::new();
    let set = volumes(&fixture, &MULTIVOL);
    let originals: Vec<Vec<u8>> = set.iter().map(|path| fs::read(path).unwrap()).collect();
    let info = success(cli("info", &set[2], &["--json"]));
    assert_eq!(info["data"]["properties"]["volume_count"], 3);
    assert_eq!(
        detail(&info, "Opened from").as_deref(),
        Some("volume 3 (multivol.part3.rar)")
    );
    assert!(
        detail(&info, "Volume files")
            .unwrap()
            .starts_with("1. multivol.part1.rar")
    );
    let from_first = success(cli("list", &set[0], &["--json"]));
    let from_last = success(cli("list", &set[2], &["--json"]));
    assert_eq!(from_first["data"]["entries"], from_last["data"]["entries"]);

    let report = success(cli("test", &set[1], &["--json"]));
    assert_eq!(report["data"]["report"]["outcome"], "verified", "{report}");
    assert_eq!(report["data"]["report"]["whole_archive"], true, "{report}");

    let destination = fixture.0.join("out");
    let extracted = success(extract(&set[2], &destination, &[]));
    assert_eq!(
        extracted["data"]["report"]["status"], "completed",
        "{extracted}"
    );
    for (path, original) in set.iter().zip(&originals) {
        assert_eq!(&fs::read(path).unwrap(), original, "the set is not written");
    }
    // An edit is refused with the reason.
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["delete", "--json", "--entry", "0", "--output"])
        .arg(fixture.0.join("smaller.rar"))
        .arg("--")
        .arg(&set[0])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("volume set"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_missing_volume_exits_17_and_can_be_named_with_sidecar() {
    let fixture = Fixture::new();
    let set = volumes(&fixture, &MULTIVOL);
    let elsewhere = fixture.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("second part.bin");
    fs::rename(&set[1], &moved).unwrap();

    let value = failure(&cli("list", &set[0], &["--json"]), 17);
    assert_eq!(value["data"]["open_failure"]["kind"], "missing_sidecar");
    assert_eq!(
        value["data"]["open_failure"]["reference"],
        "multivol.part2.rar"
    );

    let output = cli("list", &set[0], &[]);
    assert_eq!(output.status.code(), Some(17));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.contains("--sidecar multivol.part2.rar=PATH"),
        "{message}"
    );

    let sidecar = format!("multivol.part2.rar={}", moved.display());
    let listing = success(cli("list", &set[0], &["--json", "--sidecar", &sidecar]));
    assert!(!listing["data"]["entries"].as_array().unwrap().is_empty());
    let destination = fixture.0.join("out");
    let extracted = success(extract(&set[2], &destination, &["--sidecar", &sidecar]));
    assert_eq!(
        extracted["data"]["report"]["status"], "completed",
        "{extracted}"
    );
}

/// A file given with `--sidecar` is used before a wrong file beside the
/// archive under the name, and a wrong file given that way is refused with
/// exit 18 and the hint to give the right one (#84 review).
#[test]
fn sidecar_wins_over_a_wrong_file_beside_and_a_wrong_one_is_refused() {
    let fixture = Fixture::new();
    let set = volumes(&fixture, &MULTIVOL);
    let elsewhere = fixture.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("second part.bin");
    fs::rename(&set[1], &moved).unwrap();
    // The third volume sits beside the archive as the second.
    fs::copy(&set[2], &set[1]).unwrap();
    let wrong = cli("list", &set[0], &["--json"]);
    assert!(!wrong.status.success());
    let sidecar = format!("multivol.part2.rar={}", moved.display());
    let listing = success(cli("list", &set[0], &["--json", "--sidecar", &sidecar]));
    assert!(!listing["data"]["entries"].as_array().unwrap().is_empty());
    // The third volume given as the second.
    fs::remove_file(&set[1]).unwrap();
    let given = format!("multivol.part2.rar={}", set[2].display());
    let value = failure(&cli("list", &set[0], &["--json", "--sidecar", &given]), 18);
    assert_eq!(value["data"]["open_failure"]["kind"], "sidecar_denied");
    assert_eq!(value["data"]["open_failure"]["selectable"], true);
    let text = cli("list", &set[0], &["--sidecar", &given]);
    assert_eq!(text.status.code(), Some(18));
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert!(stderr.contains("the chosen file"), "{stderr}");
    assert!(
        stderr.contains("--sidecar multivol.part2.rar=PATH"),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn a_volume_that_is_a_link_is_refused_with_exit_18() {
    let fixture = Fixture::new();
    let set = volumes(&fixture, &MULTIVOL);
    let elsewhere = fixture.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("multivol.part2.rar");
    fs::rename(&set[1], &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &set[1]).unwrap();
    let value = failure(&cli("list", &set[0], &["--json"]), 18);
    assert_eq!(value["data"]["open_failure"]["kind"], "sidecar_denied");
    // The text says once to choose the file, and how.
    let text = cli("list", &set[0], &[]);
    assert_eq!(text.status.code(), Some(18));
    let stderr = String::from_utf8_lossy(&text.stderr);
    assert_eq!(stderr.matches("hoose the file").count(), 1, "{stderr}");
    assert!(
        stderr.contains("give it with --sidecar multivol.part2.rar=PATH"),
        "{stderr}"
    );
    // Given that way, the file the link points to is used.
    let sidecar = format!("multivol.part2.rar={}", moved.display());
    success(cli("list", &set[0], &["--sidecar", &sidecar, "--json"]));
}

#[test]
fn sidecar_needs_a_name_and_a_path() {
    let fixture = Fixture::new();
    let set = volumes(&fixture, &MULTIVOL);
    for value in ["multivol.part2.rar", "=elsewhere", "multivol.part2.rar="] {
        let output = cli("list", &set[0], &["--sidecar", value]);
        assert_eq!(output.status.code(), Some(2), "{value}");
    }
    let output = cli(
        "list",
        &set[0],
        &["--sidecar", "a=one", "--sidecar", "a=two"],
    );
    assert_eq!(output.status.code(), Some(2));
}

/// Bytes that do not compress.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9E37_79B9_u32;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as u8
        })
        .collect()
}

fn create_set(fixture: &Fixture, args: &[&str]) -> Output {
    create_named(fixture, "Backup.rar", args)
}

fn create_named(fixture: &Fixture, name: &str, args: &[&str]) -> Output {
    let input = fixture.0.join("payload.bin");
    if !input.exists() {
        fs::write(&input, noise(30_000)).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("create")
        .arg(fixture.0.join(name))
        .arg(&input)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn create_writes_a_volume_set_with_volume_size() {
    let fixture = Fixture::new();
    let created = success(create_set(
        &fixture,
        &["--format", "rar", "--volume-size", "8KiB", "--json"],
    ));
    let volumes = native_paths(&created["data"]["report"]["volumes"]);
    assert_eq!(volumes.len(), 4, "{created}");
    for (index, volume) in volumes.iter().enumerate() {
        assert_eq!(
            volume.file_name().unwrap().to_string_lossy(),
            format!("Backup.part{:02}.rar", index + 1)
        );
        assert!(fs::metadata(volume).unwrap().len() <= 8 * 1024);
    }
    assert!(!fixture.0.join("Backup.rar").exists());
    let info = success(cli("info", &volumes[3], &["--json"]));
    assert_eq!(info["data"]["properties"]["volume_count"], 4);
    // Text output lists the volumes; a second run refuses the existing set.
    let again = create_set(&fixture, &["--format", "rar", "--volume-size", "8KiB"]);
    assert!(!again.status.success());
    assert!(volumes.iter().all(|volume| volume.exists()));
}

#[test]
fn volume_size_is_checked_before_writing() {
    let fixture = Fixture::new();
    for args in [
        &["--format", "rar", "--volume-size", "0"][..],
        &["--format", "rar", "--volume-size", "5x"],
        &["--format", "rar", "--volume-size", "-1"],
        // RAR 4 sets are not written with a password: said before a
        // password is asked for.
        &[
            "--format",
            "rar4",
            "--volume-size",
            "1m",
            "--password-stdin",
        ],
        &["--format", "rar4", "--volume-size", "1m", "--ask-password"],
    ] {
        let output = create_set(&fixture, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
    for (name, args, reason) in [
        (
            "Backup.zip",
            &["--volume-size", "50k"][..],
            "at least 64 KiB",
        ),
        (
            "Backup.zip",
            &["--volume-size", "5g"],
            "at most 4294967295 bytes",
        ),
        (
            "Backup.zip",
            &["--volume-kind", "numbered"],
            "needs '--volume-size'",
        ),
        (
            "Backup.7z",
            &["--volume-size", "1m", "--volume-kind", "native"],
            "'--volume-kind' does not apply to 7z",
        ),
        (
            "Backup.zip",
            &["--volume-size", "1m", "--volume-kind", "zip"],
            "native",
        ),
        (
            "Backup.exe",
            &["--format", "7z", "--self-extracting", "--volume-size", "1m"],
            "one program",
        ),
    ] {
        let output = create_named(&fixture, name, args);
        assert_eq!(output.status.code(), Some(2), "{name} {args:?}");
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(text.contains(reason), "{args:?}: {text}");
    }
    let refused = create_set(
        &fixture,
        &[
            "--format",
            "rar4",
            "--volume-size",
            "1m",
            "--password-stdin",
        ],
    );
    let text = String::from_utf8_lossy(&refused.stderr);
    assert!(text.contains("RAR 5 only"), "{text}");
    // A volume too small for its headers is a usage error too, in text and
    // in JSON.
    for format in ["rar", "rar4"] {
        let tiny = create_set(&fixture, &["--format", format, "--volume-size", "40"]);
        assert_eq!(tiny.status.code(), Some(2), "{format}");
        let text = String::from_utf8_lossy(&tiny.stderr);
        assert!(
            text.contains("volumes of 40 bytes cannot hold") && text.contains("--volume-size"),
            "{format}: {text}"
        );
        let json = failure(
            &create_set(
                &fixture,
                &["--format", format, "--volume-size", "40", "--json"],
            ),
            2,
        );
        assert_eq!(json["data"]["error"]["kind"], "volume_too_small", "{json}");
    }
    // The fixture's sample ZIP and the input, and nothing written.
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
}

fn run(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn split_and_join_check_their_hashes_and_a_split_opens_from_any_part() {
    let fixture = Fixture::new();
    let input = fixture.0.join("Notes.rar");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rars/rar50/m3_default.rar"),
        &input,
    )
    .unwrap();
    let split = success(run(&[
        "split".as_ref(),
        input.as_os_str(),
        "--part-size".as_ref(),
        "4000".as_ref(),
        "--json".as_ref(),
    ]));
    let parts = native_paths(&split["data"]["report"]["written"]);
    assert_eq!(parts.len(), 3);
    assert!(parts[2].ends_with("Notes.rar.003"));
    let original = success(cli("list", &input, &["--json"]));
    let joined_listing = success(cli("list", &parts[1], &["--json"]));
    assert_eq!(
        original["data"]["entries"].as_array().unwrap().len(),
        joined_listing["data"]["entries"].as_array().unwrap().len()
    );
    let output = fixture.0.join("Joined.rar");
    let joined = success(run(&[
        "join".as_ref(),
        parts[2].as_os_str(),
        "--output".as_ref(),
        output.as_os_str(),
        "--json".as_ref(),
    ]));
    assert_eq!(
        joined["data"]["report"]["sha256"],
        split["data"]["report"]["sha256"]
    );
    assert_eq!(fs::read(&output).unwrap(), fs::read(&input).unwrap());
    // A missing middle part is named, exit 17, and can be given.
    let moved = fixture.0.join("moved.bin");
    fs::rename(&parts[1], &moved).unwrap();
    let missing = failure(&cli("list", &parts[0], &["--json"]), 17);
    assert_eq!(
        missing["data"]["open_failure"]["reference"],
        "Notes.rar.002"
    );
    let given = fixture.0.join("Given.rar");
    let sidecar = format!("Notes.rar.002={}", moved.display());
    success(run(&[
        "join".as_ref(),
        parts[0].as_os_str(),
        "--output".as_ref(),
        given.as_os_str(),
        "--sidecar".as_ref(),
        sidecar.as_ref(),
        "--json".as_ref(),
    ]));
    assert_eq!(fs::read(&given).unwrap(), fs::read(&input).unwrap());
    let usage = run(&["split".as_ref(), input.as_os_str()]);
    assert_eq!(usage.status.code(), Some(2));
}

/// A file only named like a split's part keeps its own errors: an archive
/// with encrypted headers exits 15 for its password, not 17 for a missing
/// part. `--open-as` reads a real split's parts joined with `split`, or its
/// first part alone with a format (#84).
#[test]
fn a_file_named_like_a_part_keeps_its_errors_and_open_as_chooses() {
    let fixture = Fixture::new();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/rars");
    let notes = fixture.0.join("notes.123");
    fs::copy(fixtures.join("rar50/header_encrypted.rar"), &notes).unwrap();
    failure(&cli("list", &notes, &["--json"]), 15);

    let input = fixture.0.join("Notes.rar");
    fs::copy(fixtures.join("rar50/m3_default.rar"), &input).unwrap();
    let split = success(run(&[
        "split".as_ref(),
        input.as_os_str(),
        "--part-size".as_ref(),
        "4000".as_ref(),
        "--json".as_ref(),
    ]));
    let first = native_paths(&split["data"]["report"]["written"]).remove(0);
    let joined = success(cli("list", &first, &["--open-as", "split", "--json"]));
    let original = success(cli("list", &input, &["--json"]));
    assert_eq!(joined["data"]["entries"], original["data"]["entries"]);
    // The first part alone is a RAR archive cut short.
    let alone = cli("list", &first, &["--open-as", "rar", "--json"]);
    assert!(!alone.status.success());
    // A script's read limit holds the copy of the parts too.
    let limited = cli("list", &first, &["--max-read-bytes", "4000", "--json"]);
    assert_eq!(limited.status.code(), Some(4), "{limited:?}");
    let ample = cli("list", &first, &["--max-read-bytes", "1000000", "--json"]);
    assert!(ample.status.success(), "{ample:?}");
}

/// Ctrl+C during `split` stops it at its next check: the stage beside the
/// parts is removed, no part is published, and the command ends by the
/// signal, which a shell reports as exit status 130 (#84).
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn an_interrupted_split_leaves_no_stage_and_no_part() {
    use std::os::unix::process::ExitStatusExt as _;
    use std::time::{Duration, Instant};

    let fixture = Fixture::new();
    let folder = fixture.0.join("split");
    fs::create_dir(&folder).unwrap();
    let input = folder.join("large.bin");
    // Sparse: the split reads and writes it all, a part at a time.
    fs::File::create(&input)
        .unwrap()
        .set_len(768 << 20)
        .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["split".as_ref(), input.as_os_str()])
        .args(["--part-size", "1MiB"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let writing = || {
        fs::read_dir(&folder).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".arcforge-save-")
                && fs::read_dir(entry.path()).is_ok_and(|mut parts| parts.next().is_some())
        })
    };
    let deadline = Instant::now() + Duration::from_secs(120);
    while !writing() {
        if let Some(status) = child.try_wait().unwrap() {
            let mut stderr = String::new();
            std::io::Read::read_to_string(child.stderr.as_mut().unwrap(), &mut stderr).unwrap();
            panic!("the split ended before it wrote a part: {status} {stderr}");
        }
        assert!(Instant::now() < deadline, "no stage appeared");
        std::thread::sleep(Duration::from_millis(2));
    }
    rustix::process::kill_process(
        rustix::process::Pid::from_child(&child),
        rustix::process::Signal::INT,
    )
    .unwrap();
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(2), "{status}");
    let left: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["large.bin"], "a stage or a part was left behind");
}

/// A missing part's name comes back as its bytes: JSON gives
/// `native_reference` (`encoding`, `hex`), and the text a `--sidecar` name
/// quoted for the shell. Linux also has a byte that is not UTF-8 in it
/// (#84 review).
#[cfg(unix)]
#[test]
fn a_missing_part_s_name_is_given_back_as_its_bytes() {
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};

    let fixture = Fixture::new();
    let base: &[u8] = if cfg!(target_os = "linux") {
        b"My Notes-\xff.rar"
    } else {
        b"My Notes.rar"
    };
    let input = fixture.0.join(OsStr::from_bytes(base));
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rars/rar50/m3_default.rar"),
        &input,
    )
    .unwrap();
    let split = success(run(&[
        "split".as_ref(),
        input.as_os_str(),
        "--part-size".as_ref(),
        "4000".as_ref(),
        "--json".as_ref(),
    ]));
    let parts = native_paths(&split["data"]["report"]["written"]);
    let second = parts[1].file_name().unwrap().to_owned();
    let moved = fixture.0.join("moved.bin");
    fs::rename(&parts[1], &moved).unwrap();
    let missing = failure(
        &run(&["list".as_ref(), parts[0].as_os_str(), "--json".as_ref()]),
        17,
    );
    let native = &missing["data"]["open_failure"]["native_reference"];
    assert_eq!(native["encoding"], "unix-bytes", "{missing}");
    assert_eq!(super::decode_inventory_path(native), second);
    let text = run(&["list".as_ref(), parts[0].as_os_str()]);
    let stderr = String::from_utf8_lossy(&text.stderr);
    let quoted = if cfg!(target_os = "linux") {
        "--sidecar $'My Notes-\\xff.rar.002'=PATH"
    } else {
        "--sidecar $'My Notes.rar.002'=PATH"
    };
    assert!(stderr.contains(quoted), "{stderr}");
    // The name passed back as its bytes names the part.
    let mut sidecar = second.into_vec();
    sidecar.push(b'=');
    sidecar.extend_from_slice(moved.as_os_str().as_bytes());
    let sidecar = OsString::from_vec(sidecar);
    success(run(&[
        "list".as_ref(),
        parts[0].as_os_str(),
        "--sidecar".as_ref(),
        &sidecar,
        "--json".as_ref(),
    ]));
}

/// Every format is written in volumes, and the first and the last of them
/// open as the archive (#1125).
#[test]
fn create_writes_every_format_in_volumes() {
    let fixture = Fixture::new();
    let input = fixture.0.join("payload.bin");
    let payload = noise(300_000);
    fs::write(&input, &payload).unwrap();
    let numbered = &["--volume-kind", "numbered"][..];
    for (name, args, first, last) in [
        ("Backup.zip", &[][..], "Backup.z01", "Backup.zip"),
        ("Backup.Zip", &[], "Backup.z01", "Backup.Zip"),
        ("Backup.zip", numbered, "Backup.zip.001", "Backup.zip.005"),
        ("Backup.zip.001", &[], "Backup.zip.001", "Backup.zip.005"),
        ("Backup.7z", &[], "Backup.7z.001", "Backup.7z.005"),
        ("Backup.7z.001", &[], "Backup.7z.001", "Backup.7z.005"),
        ("Backup.tar", &[], "Backup.tar.001", "Backup.tar.005"),
        (
            "Backup.tar.gz",
            &[],
            "Backup.tar.gz.001",
            "Backup.tar.gz.005",
        ),
        (
            "payload.bin.gz",
            &[],
            "payload.bin.gz.001",
            "payload.bin.gz.005",
        ),
    ] {
        let folder = fixture.0.join("out");
        fs::create_dir(&folder).unwrap();
        let target = format!("out/{name}");
        let mut all = vec!["--volume-size", "64KiB", "--json"];
        all.extend(args);
        let plan = success(create_named(
            &fixture,
            &target,
            &[&all[..], &["--dry-run"]].concat(),
        ));
        let volumes = &plan["data"]["volumes"];
        assert_eq!(volumes["count"], 5, "{plan}");
        assert!(
            volumes["first"].as_str().unwrap().ends_with(first),
            "{plan}"
        );
        assert!(volumes["last"].as_str().unwrap().ends_with(last), "{plan}");
        assert_eq!(plan["data"]["blocked"], Value::Null);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);

        let created = success(create_named(&fixture, &target, &all));
        let volumes = native_paths(&created["data"]["report"]["volumes"]);
        assert_eq!(volumes.len(), 5, "{created}");
        assert!(volumes[0].ends_with(first), "{created}");
        assert!(volumes[4].ends_with(last), "{created}");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 5);
        let native = first == "Backup.z01";
        assert_eq!(created["data"]["snapshot_id"].is_string(), native);
        for volume in [&volumes[0], &volumes[4]] {
            let out = fixture.0.join("back");
            success(run(&[
                "extract".as_ref(),
                volume.as_os_str(),
                "--output".as_ref(),
                out.as_os_str(),
                "--json".as_ref(),
            ]));
            assert_eq!(
                fs::read(out.join("payload.bin")).unwrap(),
                payload,
                "{name}"
            );
            fs::remove_dir_all(out).unwrap();
        }
        // The set is there, so another one is refused, and names it.
        let again = failure(&create_named(&fixture, &target, &all), 4);
        assert_eq!(again["data"]["error"]["kind"], "earlier_volumes", "{again}");
        fs::remove_file(&volumes[1]).unwrap();
        let missing = failure(&cli("list", &volumes[0], &["--json"]), 17);
        assert_eq!(
            missing["data"]["open_failure"]["reference"],
            volumes[1].file_name().unwrap().to_str().unwrap(),
            "{name}"
        );
        fs::remove_dir_all(&folder).unwrap();
    }
}

#[test]
fn a_create_in_volumes_says_how_many_and_lists_them() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("payload.bin"), noise(300_000)).unwrap();
    let args = ["--volume-size", "100k", "--compression", "stored"];
    let plan = create_named(&fixture, "Backup.zip", &[&args[..], &["-n"]].concat());
    let text = String::from_utf8_lossy(&plan.stdout);
    assert!(
        text.contains("Volumes of at most 100 kB: about 4, Backup.z01 to Backup.zip."),
        "{text}"
    );
    let created = create_named(&fixture, "Backup.zip", &args);
    let text = String::from_utf8_lossy(&created.stdout);
    for name in [
        "Volumes:",
        "Backup.z01",
        "Backup.z02",
        "Backup.z03",
        "Backup.zip",
    ] {
        assert!(text.contains(name), "{name}: {text}");
    }
    // One archive for each input, each in volumes of its own.
    let folder = fixture.0.join("each");
    fs::create_dir(&folder).unwrap();
    let each = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args([
            "create",
            "--format",
            "zip",
            "--volume-size",
            "100k",
            "--each",
        ])
        .args([&folder, &fixture.0.join("payload.bin")])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&each.stdout);
    assert!(text.contains("in 4 volumes"), "{text}");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 4);
    let other = fixture.0.join("other");
    fs::create_dir(&other).unwrap();
    let plan = success(run(&[
        "create".as_ref(),
        "--format".as_ref(),
        "zip".as_ref(),
        "--volume-size".as_ref(),
        "100k".as_ref(),
        "--dry-run".as_ref(),
        "--json".as_ref(),
        "--each".as_ref(),
        other.as_os_str(),
        fixture.0.join("payload.bin").as_os_str(),
    ]));
    let volumes = &plan["data"]["plan"]["archives"][0]["volumes"];
    assert_eq!(volumes["count"], 4, "{plan}");
    assert!(
        volumes["first"]
            .as_str()
            .unwrap()
            .ends_with("payload.bin.z01"),
        "{plan}"
    );
}

/// `name.zip.001` is the first of numbered volumes, so the command that names
/// it writes that file, or says why not.
#[test]
fn the_name_of_a_first_volume_says_the_kind() {
    let fixture = Fixture::new();
    fs::write(fixture.0.join("payload.bin"), noise(300_000)).unwrap();
    let native = ["--volume-size", "100k", "--volume-kind", "native", "--json"];
    let refused = create_named(&fixture, "Backup.zip.001", &native);
    let text = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(2), "{text}");
    assert!(text.contains("Backup.zip.001"), "{text}");
    let refused = create_named(&fixture, "Backup.rar.001", &["--volume-size", "100k"]);
    let text = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(2), "{text}");
    assert!(
        text.contains("a RAR numbers its volumes in another way"),
        "{text}"
    );
}

/// Brotli and zlib have no signature: the name says the format, before the
/// number of the only volume.
#[test]
fn a_set_of_one_volume_opens_when_only_its_name_says_the_format() {
    let fixture = Fixture::new();
    let data = noise(20_000);
    fs::write(fixture.0.join("payload.bin"), &data).unwrap();
    for name in [
        "Backup.tar.br",
        "Backup.tar.zz",
        "payload.bin.br",
        "payload.bin.zz",
        "payload.bin.lzma",
        "Backup.tar.gz",
        "Backup.7z",
    ] {
        let created = success(create_named(
            &fixture,
            name,
            &["--volume-size", "1MiB", "--json"],
        ));
        let volumes = native_paths(&created["data"]["report"]["volumes"]);
        let [volume] = &volumes[..] else {
            panic!("{created}");
        };
        assert!(volume.ends_with(format!("{name}.001")), "{created}");
        let listed = success(cli("list", volume, &["--json"]));
        assert!(
            listed.to_string().contains("payload.bin"),
            "{name}: {listed}"
        );
        let tested = cli("test", volume, &[]);
        // A TAR has no checksum of its files.
        assert!(
            matches!(tested.status.code(), Some(0 | 11)),
            "{name}: {}",
            String::from_utf8_lossy(&tested.stderr)
        );
        let out = fixture.0.join("back");
        success(run(&[
            "extract".as_ref(),
            volume.as_os_str(),
            "--output".as_ref(),
            out.as_os_str(),
            "--json".as_ref(),
        ]));
        assert_eq!(fs::read(out.join("payload.bin")).unwrap(), data, "{name}");
        fs::remove_dir_all(out).unwrap();
    }
}
