//! Layouts of several files (#84, #491): a split ZIP opens from any of
//! its files, and names a missing or damaged one. A split ZIP's file that
//! cannot be read with its set, a RAR recovery volume and a volume inside
//! another archive exit 7 with the layout named, as the desktop alert
//! says, and a ZIP64 archive or two ZIPs end to end are never taken for a
//! split ZIP.

use std::io::Read as _;

use super::*;

fn refused(path: &Path, args: &[&str], layout: &str) -> Value {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    let output = cli("list", path, &all);
    assert_eq!(
        output.status.code(),
        Some(7),
        "{}: {}",
        path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("structured failure");
    assert_eq!(value["data"]["exit_code"], 7);
    assert_eq!(value["data"]["error"]["kind"], "unsupported_layout");
    assert_eq!(value["data"]["error"]["detail"], layout);
    value
}

/// Where the end record of the ZIP `bytes` starts.
fn end_record(bytes: &[u8]) -> usize {
    bytes
        .windows(4)
        .rposition(|window| window == b"PK\x05\x06")
        .expect("the sample has an end record")
}

/// The split ZIP sets of `tests/fixtures/split-zip-sets.hex` in the
/// fixture's folder: `Field` (Info-ZIP, three files, its directory running
/// from the second into the last), `Tide` (Info-ZIP ZIP64, two files) and
/// `Harbor` (zip4j, three files). Each file is its name, then its bytes as
/// raw DEFLATE in hexadecimal.
pub(super) fn split_zip_sets(fixture: &Fixture) {
    let text = include_str!("../../../../tests/fixtures/split-zip-sets.hex");
    let mut files: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.contains('.') {
            files.push((line.to_owned(), String::new()));
        } else if let Some((_, hex)) = files.last_mut() {
            hex.push_str(line.trim());
        }
    }
    assert_eq!(files.len(), 8);
    for (name, hex) in files {
        let mut bytes = Vec::new();
        flate2::read::DeflateDecoder::new(fixture_bytes(&hex).as_slice())
            .read_to_end(&mut bytes)
            .unwrap();
        fs::write(fixture.0.join(name), bytes).unwrap();
    }
}

fn detail(info: &Value, label: &str) -> String {
    info["data"]["properties"]["format_details"]
        .as_array()
        .unwrap()
        .iter()
        .find(|detail| detail["label"] == label)
        .map(|detail| detail["value"].as_str().unwrap().to_owned())
        .unwrap_or_default()
}

/// A split ZIP lists the same entries from each of its files, and tests
/// and extracts from any of them without writing to the set; an edit is
/// refused with the reason (#491).
#[test]
fn a_split_zip_lists_tests_and_extracts_from_any_of_its_files() {
    let fixture = Fixture::new();
    split_zip_sets(&fixture);
    let path = |name: &str| fixture.0.join(name);
    let field = ["Field.z01", "Field.z02", "Field.zip"];
    let originals: Vec<Vec<u8>> = field
        .iter()
        .map(|name| fs::read(path(name)).unwrap())
        .collect();
    let listed: Vec<Value> = field
        .iter()
        .map(|name| success(cli("list", &path(name), &["--json"]))["data"]["entries"].clone())
        .collect();
    assert_eq!(listed[0].as_array().unwrap().len(), 28);
    assert_eq!(listed[0], listed[1]);
    assert_eq!(listed[0], listed[2]);

    let info = success(cli("info", &path("Tide.z01"), &["--json"]));
    assert_eq!(info["data"]["format"], "zip64");
    assert_eq!(info["data"]["capabilities"]["multi_disk"], true);
    assert_eq!(info["data"]["properties"]["volume_count"], 2);
    assert_eq!(detail(&info, "Opened from"), "volume 1 (Tide.z01)");
    assert!(detail(&info, "Volume files").starts_with("1. Tide.z01"));
    // JSON gives the files one to an item, each sized as Size of all
    // volumes is; the value joins them for one line of text.
    let files = info["data"]["properties"]["format_details"]
        .as_array()
        .unwrap()
        .iter()
        .find(|detail| detail["label"] == "Volume files")
        .unwrap();
    let items: Vec<&str> = files["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap())
        .collect();
    assert_eq!(items.len(), 2, "{items:?}");
    for (number, name) in ["Tide.z01", "Tide.zip"].iter().enumerate() {
        let bytes = fs::metadata(path(name)).unwrap().len();
        let size = items[number]
            .strip_prefix(&format!("{}. {name}, ", number + 1))
            .unwrap_or_else(|| panic!("{items:?}"));
        assert!(
            size.ends_with(" bytes)") || size == format!("{bytes} bytes"),
            "{items:?}"
        );
    }
    assert_eq!(detail(&info, "Volume files"), items.join("; "));
    let text = cli("info", &path("Tide.z01"), &[]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(
        text.lines()
            .any(|line| line == format!("Volume files: {}", items.join("; "))),
        "{text}"
    );

    for name in ["Field.z02", "Tide.zip", "Harbor.z02"] {
        let report = success(cli("test", &path(name), &["--json"]));
        assert_eq!(
            report["data"]["report"]["outcome"], "verified",
            "{name}: {report}"
        );
        assert_eq!(report["data"]["report"]["whole_archive"], true, "{name}");
    }
    let destination = fixture.0.join("out");
    let extracted = success(extract(&path("Field.z01"), &destination, &[]));
    assert_eq!(
        extracted["data"]["report"]["status"], "completed",
        "{extracted}"
    );
    let readings = fs::read_to_string(destination.join("Field Notes/readings.csv")).unwrap();
    assert_eq!(readings.len(), 5652);
    assert!(readings.starts_with("time,depth_m,temperature_c\n0000,"));
    assert_eq!(
        fs::metadata(destination.join("Field Notes/tide-table.bin"))
            .unwrap()
            .len(),
        60745
    );
    for (name, original) in field.iter().zip(&originals) {
        assert_eq!(
            &fs::read(path(name)).unwrap(),
            original,
            "the set is not written"
        );
    }
    let output = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(["delete", "--json", "--entry", "1", "--output"])
        .arg(fixture.0.join("smaller.zip"))
        .arg("--")
        .arg(path("Field.zip"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("split into 3 volumes"), "{stderr}");
    assert!(!fixture.0.join("smaller.zip").exists());
}

/// A missing file of a split ZIP exits 17 naming it, and `--sidecar`
/// gives it from another folder; a file of another set given for it exits
/// 18, and files swapped in place exit 9 as a damaged split ZIP, with no
/// `--scan-entries` offered.
#[test]
fn a_split_zip_names_a_missing_given_or_swapped_file() {
    let fixture = Fixture::new();
    split_zip_sets(&fixture);
    let path = |name: &str| fixture.0.join(name);
    let elsewhere = fixture.0.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("second file.bin");
    fs::rename(path("Field.z02"), &moved).unwrap();

    let output = cli("list", &path("Field.zip"), &["--json"]);
    assert_eq!(output.status.code(), Some(17));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["data"]["open_failure"]["kind"], "missing_sidecar");
    assert_eq!(value["data"]["open_failure"]["reference"], "Field.z02");
    let text = cli("list", &path("Field.z01"), &[]);
    assert_eq!(text.status.code(), Some(17));
    let message = String::from_utf8_lossy(&text.stderr);
    assert!(message.contains("--sidecar Field.z02=PATH"), "{message}");

    let sidecar = format!("Field.z02={}", moved.display());
    let listing = success(cli(
        "list",
        &path("Field.zip"),
        &["--json", "--sidecar", &sidecar],
    ));
    assert_eq!(listing["data"]["entries"].as_array().unwrap().len(), 28);
    let report = success(cli(
        "test",
        &path("Field.z01"),
        &["--json", "--sidecar", &sidecar],
    ));
    assert_eq!(report["data"]["report"]["outcome"], "verified", "{report}");

    let wrong = format!("Field.z02={}", path("Harbor.z02").display());
    let output = cli("list", &path("Field.zip"), &["--json", "--sidecar", &wrong]);
    assert_eq!(output.status.code(), Some(18));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["data"]["open_failure"]["kind"], "sidecar_denied");
    assert_eq!(value["data"]["open_failure"]["selectable"], true);

    fs::copy(path("Field.z01"), path("Field.z02")).unwrap();
    fs::rename(&moved, path("Field.z01")).unwrap();
    for name in ["Field.z01", "Field.z02", "Field.zip"] {
        let output = cli("list", &path(name), &["--json"]);
        assert_eq!(output.status.code(), Some(9), "{name}");
        let value: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(
            value["data"]["open_failure"]["kind"], "broken_archive",
            "{name}"
        );
        let text = cli("list", &path(name), &[]);
        let message = String::from_utf8_lossy(&text.stderr);
        assert!(
            message.contains("This split ZIP archive cannot be read"),
            "{message}"
        );
        assert!(!message.contains("--scan-entries"), "{message}");
    }
}

/// A split ZIP's files joined end to end ask for the set's files by the
/// joined file's name (exit 17). A ZIP whose end record names another disk
/// as the directory's, without saying how many there are, exits 7 with the
/// layout named, in JSON and in words; `--scan-entries` refuses a set's
/// first file the same way.
#[test]
fn a_split_zips_file_that_cannot_be_read_with_its_set_is_named() {
    let fixture = Fixture::new();
    split_zip_sets(&fixture);
    let joined = fixture.0.join("Joined.zip");
    let bytes: Vec<u8> = ["Tide.z01", "Tide.zip"]
        .iter()
        .flat_map(|name| fs::read(fixture.0.join(name)).unwrap())
        .collect();
    fs::write(&joined, bytes).unwrap();
    let output = cli("list", &joined, &["--json"]);
    assert_eq!(output.status.code(), Some(17));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["data"]["open_failure"]["reference"], "Joined.z01");

    let mut other_disk = fs::read(fixture.path()).unwrap();
    let end = end_record(&other_disk);
    other_disk[end + 6] = 3;
    let disk = fixture.0.join("Disk.zip");
    fs::write(&disk, other_disk).unwrap();
    let value = refused(&disk, &[], "split_zip");
    assert_eq!(
        value["data"]["open_failure"],
        json!({
            "kind": "unsupported_layout",
            "layout": "split_zip",
            "technical": "unsupported archive layout: a file of a split ZIP archive (name.z01, name.z02, … name.zip), which ArcForge does not read",
        })
    );
    let output = cli("list", &disk, &[]);
    assert_eq!(output.status.code(), Some(7));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.starts_with(
            "arcforge-cli: “Disk.zip” is part of a split ZIP archive, which ArcForge opens only from its own files in a folder.\n"
        ),
        "{message}"
    );
    assert!(message.contains("open any of them there"), "{message}");
    assert!(!message.contains("--scan-entries"), "{message}");
    refused(
        &fixture.0.join("Field.z01"),
        &["--scan-entries"],
        "split_zip",
    );
}

/// Two ZIPs end to end are damaged, exit 9 with `--scan-entries` offered,
/// and are never refused as a split ZIP; the sample alone still opens.
#[test]
fn concatenated_zips_exit_9_as_damaged_not_as_a_split_zip() {
    let fixture = Fixture::new();
    let sample = fs::read(fixture.path()).unwrap();
    let both = fixture.0.join("Both.zip");
    fs::write(&both, [sample.as_slice(), &sample].concat()).unwrap();
    let output = cli("list", &both, &["--json"]);
    assert_eq!(output.status.code(), Some(9));
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["data"]["open_failure"]["kind"], "damaged");
    assert_ne!(value["data"]["error"]["kind"], "unsupported_layout");
    success(cli("list", &fixture.path(), &["--json"]));
}

/// The RAR 3 and RAR 5 sets with recovery volumes that RAR 6.24 wrote
/// (`tests/fixtures/rar-recovery-volumes.hex`, see THIRD_PARTY_NOTICES.md),
/// in the fixture's folder.
pub(super) fn recovery_sets(fixture: &Fixture) {
    let text = include_str!("../../../../tests/fixtures/rar-recovery-volumes.hex");
    let mut files: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.contains('.') {
            files.push((line.to_owned(), String::new()));
        } else if let Some((_, hex)) = files.last_mut() {
            hex.push_str(line.trim());
        }
    }
    assert_eq!(files.len(), 12);
    for (name, hex) in files {
        fs::write(fixture.0.join(name), fixture_bytes(&hex)).unwrap();
    }
}

/// A recovery volume exits 7 naming the layout, and a set missing a
/// volume exits 17 naming it with recovery volumes beside it: nothing is
/// rebuilt from them.
#[test]
fn a_recovery_volume_exits_7_and_a_missing_volume_is_named_beside_them() {
    let fixture = Fixture::new();
    recovery_sets(&fixture);
    for set in ["rev3", "rev5"] {
        for index in [1, 2] {
            let volume = fixture.0.join(format!("{set}.part{index}.rev"));
            let value = refused(&volume, &[], "rar_recovery_volume");
            assert_eq!(
                value["data"]["open_failure"]["layout"],
                "rar_recovery_volume"
            );
            let output = cli("list", &volume, &[]);
            let message = String::from_utf8_lossy(&output.stderr);
            assert!(
                message.contains("is a RAR recovery volume, not an archive."),
                "{message}"
            );
        }
        let listing = success(cli(
            "list",
            &fixture.0.join(format!("{set}.part1.rar")),
            &["--json"],
        ));
        assert_eq!(listing["data"]["entries"][0]["name"]["display"], "data.bin");
        let second = fixture.0.join(format!("{set}.part2.rar"));
        fs::remove_file(&second).unwrap();
        let output = cli(
            "list",
            &fixture.0.join(format!("{set}.part1.rar")),
            &["--json"],
        );
        assert_eq!(output.status.code(), Some(17));
        let value: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(value["data"]["open_failure"]["kind"], "missing_sidecar");
        assert_eq!(
            value["data"]["open_failure"]["reference"],
            format!("{set}.part2.rar")
        );
        assert!(!second.exists(), "nothing rebuilt {}", second.display());
    }
}

/// A name shows a layout only with another file of the set beside it. A
/// lone `game.z64`, a `snapshot.z80`, a text file named `changes.rev` that
/// ends as a RAR 3 recovery volume does, and a RAR 3 recovery volume
/// without its set exit 6 as not an archive; a `game.z64` beside a ZIP of
/// one disk named `game.zip` is not taken for a split ZIP either.
#[test]
fn a_lone_file_named_like_a_split_zip_or_recovery_volume_exits_6() {
    let fixture = Fixture::new();
    recovery_sets(&fixture);
    let alone = fixture.0.join("alone");
    fs::create_dir(&alone).unwrap();
    let rom = alone.join("game.z64");
    fs::write(&rom, b"\x80\x37\x12\x40 a cartridge image").unwrap();
    fs::copy(fixture.path(), alone.join("game.zip")).unwrap();
    let snapshot = alone.join("snapshot.z80");
    fs::write(&snapshot, b"a ZX Spectrum snapshot").unwrap();
    let notes = alone.join("changes.rev");
    fs::write(&notes, "Release notes\nFixed the layout rules. AB0done").unwrap();
    let recovery = alone.join("rev3.part1.rev");
    fs::copy(fixture.0.join("rev3.part1.rev"), &recovery).unwrap();
    for path in [&rom, &snapshot, &notes, &recovery] {
        let output = cli("list", path, &["--json"]);
        assert_eq!(
            output.status.code(),
            Some(6),
            "{}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        let value: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(value["data"]["open_failure"]["kind"], "not_archive");
    }
    // Beside a volume of its set, the recovery volume says what it is.
    fs::copy(
        fixture.0.join("rev3.part1.rar"),
        alone.join("rev3.part1.rar"),
    )
    .unwrap();
    refused(&recovery, &[], "rar_recovery_volume");
}

/// One volume of a RAR set inside a ZIP exits 7 with `--inner`: a set
/// opens only from its own files in a folder.
#[test]
fn a_volume_inside_another_archive_exits_7_with_inner() {
    let fixture = Fixture::new();
    let volume = fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rars/rar50/multivol.part1.rar"),
    )
    .unwrap();
    let outer =
        super::nested::create_zip(&fixture.0, "outer.zip", &[("multivol.part1.rar", &volume)]);
    let output = cli("list", &outer, &["--json", "--inner", "0"]);
    assert_eq!(
        output.status.code(),
        Some(7),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["data"]["error"]["kind"], "unsupported_layout");
    assert_eq!(value["data"]["error"]["detail"], "enclosed_rar_volume");
}
