//! Layouts of several files that ArcForge recognizes and does not read
//! (#84): a split ZIP, a RAR recovery volume and a volume inside another
//! archive exit 7 with the layout named, as the desktop alert says, and a
//! ZIP64 archive or two ZIPs end to end are never taken for a split ZIP.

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

/// The sample ZIP as a split ZIP's two files, `Notes.z01` and
/// `Notes.zip`: the first starts with the spanning signature and holds the
/// start of the entries, the last holds the rest and an end record that
/// names the second disk as its own and as the one its directory starts on.
fn split_zip(fixture: &Fixture) -> [PathBuf; 2] {
    let mut bytes = fs::read(fixture.path()).unwrap();
    let end = end_record(&bytes);
    bytes[end + 4..end + 8].copy_from_slice(&[1, 0, 1, 0]);
    let cut = bytes.len() / 2;
    let first = fixture.0.join("Notes.z01");
    fs::write(&first, [b"PK\x07\x08".as_slice(), &bytes[..cut]].concat()).unwrap();
    let last = fixture.0.join("Notes.zip");
    fs::write(&last, &bytes[cut..]).unwrap();
    [first, last]
}

/// Each file of a split ZIP, its files joined, and a ZIP whose end record
/// names another disk exit 7 with the layout named, in JSON and in words;
/// nothing offers `--scan-entries`, which refuses the first file too.
#[test]
fn every_file_of_a_split_zip_exits_7_naming_the_layout() {
    let fixture = Fixture::new();
    let [first, last] = split_zip(&fixture);
    let joined = fixture.0.join("Joined.zip");
    fs::write(
        &joined,
        [fs::read(&first).unwrap(), fs::read(&last).unwrap()].concat(),
    )
    .unwrap();
    let mut other_disk = fs::read(fixture.path()).unwrap();
    let end = end_record(&other_disk);
    other_disk[end + 6] = 3;
    let disk = fixture.0.join("Disk.zip");
    fs::write(&disk, other_disk).unwrap();
    for path in [&first, &last, &joined, &disk] {
        let value = refused(path, &[], "split_zip");
        assert_eq!(
            value["data"]["open_failure"],
            json!({
                "kind": "unsupported_layout",
                "layout": "split_zip",
                "technical": "unsupported archive layout: a file of a split ZIP archive (name.z01, name.z02, … name.zip), which ArcForge does not read",
            }),
            "{}",
            path.display()
        );
        let output = cli("list", path, &[]);
        assert_eq!(output.status.code(), Some(7));
        let message = String::from_utf8_lossy(&output.stderr);
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(
            message.starts_with(&format!(
                "arcforge-cli: “{name}” is part of a split ZIP archive, which ArcForge cannot open yet.\n"
            )),
            "{message}"
        );
        assert!(message.contains("(#491)"), "{message}");
        assert!(!message.contains("--scan-entries"), "{message}");
    }
    refused(&first, &["--scan-entries"], "split_zip");
    // Nothing was written beside the set.
    let mut left: Vec<_> = fs::read_dir(&fixture.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "Disk.zip",
            "Joined.zip",
            "Notes.z01",
            "Notes.zip",
            "sample.zip"
        ]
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
