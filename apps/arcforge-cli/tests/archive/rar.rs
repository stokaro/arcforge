//! RAR through the CLI (#83): an archive made by the official RAR lists,
//! tests, hashes and extracts every file, a solid archive gives a later file
//! alone, and nothing is written into the source.

use super::*;

const FIELD_NOTES: &str = include_str!("../../../../tests/fixtures/rar-field-notes.hex");

/// The files and CRC32s UnRAR 6.24 lists for the fixture; see
/// `scripts/generate_rar_fixture_inputs.py`.
const FILES: [(&str, u64, u32); 4] = [
    ("Field Notes/Data/readings.csv", 1629, 0xe9e8_4636),
    ("Field Notes/Journal/2026-11-28.txt", 147, 0x63f4_8b36),
    ("Field Notes/Journal/2026-11-29.txt", 153, 0x4556_2e83),
    ("Field Notes/README.txt", 368, 0x9f77_fa25),
];

/// CRC-32 (IEEE), bit by bit: enough for a few kilobytes.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn field_notes(fixture: &Fixture) -> PathBuf {
    let path = fixture.0.join("Field Notes.rar");
    fs::write(&path, fixture_bytes(FIELD_NOTES)).unwrap();
    path
}

#[test]
fn an_official_rar_archive_lists_tests_hashes_and_extracts_every_file() {
    let fixture = Fixture::new();
    let path = field_notes(&fixture);
    let original = fs::read(&path).unwrap();

    let info = success(cli("info", &path, &["--json"]));
    assert_eq!(info["data"]["capabilities"]["provider"], "rars");
    assert_eq!(info["data"]["capabilities"]["id"], "rar");
    assert_eq!(info["data"]["entry_count"], 7);
    let details = info["data"]["properties"]["format_details"]
        .as_array()
        .unwrap();
    let detail = |label: &str| {
        details
            .iter()
            .find(|detail| detail["label"] == label)
            .map(|detail| detail["value"].as_str().unwrap().to_owned())
    };
    assert_eq!(detail("Version").as_deref(), Some("RAR 5"));
    assert_eq!(detail("Solid").as_deref(), Some("Yes"));
    assert_eq!(detail("Recovery record").as_deref(), Some("Yes"));
    assert_eq!(
        info["data"]["properties"]["comment"]["text"],
        "Field Notes: a sample made by RAR for ArcForge's screenshots.\n"
    );

    let listed = success(cli("list", &path, &["--json"]));
    let entries = listed["data"]["entries"].as_array().unwrap();
    for (name, size, crc) in FILES {
        let entry = entries
            .iter()
            .find(|entry| entry["name"]["display"] == name)
            .unwrap_or_else(|| panic!("{name} is listed"));
        assert_eq!(entry["size"], size, "{name}");
        assert_eq!(entry["container"]["codec"], "rar5", "{name}");
        assert_eq!(
            entry["container"]["checksums"][0]["value"],
            format!("{crc:08x}"),
            "{name}"
        );
    }

    let tested = success(cli("test", &path, &["--json"]));
    assert_eq!(tested["data"]["report"]["outcome"], "verified");

    let output = fixture.0.join("out");
    let report = success(extract(&path, &output, &[]));
    assert_eq!(report["data"]["report"]["status"], "completed");
    for (name, size, crc) in FILES {
        let written = fs::read(output.join(name)).unwrap();
        assert_eq!(written.len() as u64, size, "{name}");
        assert_eq!(crc32(&written), crc, "{name}");
    }
    let hashed = cli("hash", &path, &[]);
    assert!(hashed.status.success());
    let hashed = String::from_utf8(hashed.stdout).unwrap();
    assert_eq!(hashed.lines().count(), FILES.len(), "{hashed}");
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn a_later_file_of_a_solid_archive_extracts_alone() {
    let fixture = Fixture::new();
    let path = field_notes(&fixture);
    let listed = success(cli("list", &path, &["--json"]));
    let readme = listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"]["display"] == "Field Notes/README.txt")
        .unwrap()["id"]
        .to_string();
    let output = fixture.0.join("one");
    let report = success(extract(&path, &output, &["--entry", &readme]));
    assert_eq!(report["data"]["report"]["status"], "completed");
    let text = fs::read_to_string(output.join("Field Notes/README.txt")).unwrap();
    assert!(text.starts_with("Field Notes\n===========\n"), "{text}");
    assert!(!output.join("Field Notes/Data/readings.csv").exists());
}

fn create(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("create")
        .args(args)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run create without a display")
}

#[test]
fn create_writes_rar5_and_rar4_archives_that_reopen_and_extract() {
    let fixture = Fixture::new();
    let official = field_notes(&fixture);
    let source = fixture.0.join("source");
    success(extract(&official, &source, &[]));
    let folder = source.join("Field Notes");
    let folder = folder.to_str().unwrap();
    for (format, level, solid) in [
        ("rar", "3", false),
        ("rar4", "5", true),
        ("rar", "0", false),
    ] {
        let output = fixture.0.join(format!("{format}-{level}-{solid}.rar"));
        let target = output.to_str().unwrap();
        let mut args = vec![
            "--output", target, "--format", format, "--level", level, "--json",
        ];
        if solid {
            args.push("--solid");
        }
        args.extend(["--", folder]);
        let created = create(&args);
        assert!(
            created.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&created.stderr)
        );
        let report: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
        assert_eq!(report["kind"], "create");
        assert_eq!(report["data"]["report"]["files"], FILES.len());
        assert_eq!(
            report["data"]["report"]["format"],
            if format == "rar4" { "rar4" } else { "rar5" }
        );
        // Only solid RAR 4 warns, about readers built on libarchive (#404).
        let warnings = report["data"]["warnings"].as_array().unwrap();
        assert_eq!(
            warnings.len(),
            usize::from(format == "rar4" && solid),
            "{args:?}"
        );

        let info = success(cli("info", &output, &["--json"]));
        assert_eq!(info["data"]["capabilities"]["provider"], "rars");
        let tested = success(cli("test", &output, &["--json"]));
        assert_eq!(tested["data"]["report"]["outcome"], "verified", "{args:?}");
        let extracted = fixture.0.join(format!("out-{format}-{level}-{solid}"));
        success(extract(&output, &extracted, &[]));
        for (name, size, crc) in FILES {
            let written = fs::read(extracted.join(name)).unwrap();
            assert_eq!(written.len() as u64, size, "{args:?} {name}");
            assert_eq!(crc32(&written), crc, "{args:?} {name}");
        }
    }

    // The text output names the settings and carries the same warning.
    let output = fixture.0.join("text.rar");
    let text = create(&[
        "--output",
        output.to_str().unwrap(),
        "--format",
        "rar4",
        "--solid",
        "--",
        folder,
    ]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains(": RAR 4 · Normal · Solid, "), "{text}");
    assert!(
        text.contains("Warning: Programs built on libarchive"),
        "{text}"
    );
}

#[test]
fn create_refuses_rar_options_it_cannot_honor_before_writing() {
    let fixture = Fixture::new();
    let input = fixture.0.join("a.txt");
    fs::write(&input, b"a").unwrap();
    let output = fixture.0.join("out.rar");
    let target = output.to_str().unwrap();
    let input = input.to_str().unwrap();
    for (args, message) in [
        (
            vec!["--format", "rar", "--level", "6"],
            "RAR --level must be an integer from 0 to 5",
        ),
        (vec!["--solid"], "--solid applies to RAR only"),
        (
            vec!["--format", "rar", "--level", "0", "--solid"],
            "--solid needs --level 1 to 5",
        ),
        (
            vec!["--format", "gzip", "--solid"],
            "--solid applies to RAR only",
        ),
        (
            vec!["--format", "rar4", "--compression", "stored"],
            "apply to ZIP only",
        ),
    ] {
        let mut all = args.clone();
        all.extend(["--output", target, "--", input]);
        let result = create(&all);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(said.contains(message), "{args:?}: {said}");
        assert!(!output.exists(), "{args:?}");
    }
    let separate = create(&[
        "--format",
        "rar",
        "--separate-into",
        fixture.0.to_str().unwrap(),
        "--",
        input,
    ]);
    assert_eq!(separate.status.code(), Some(2));
}

/// Links in a RAR 5 archive: a symbolic link inside the destination is
/// created, an absolute one is refused, a hard link links to its file, and a
/// file copy is a separate file with the same bytes.
#[test]
fn links_hard_links_and_copies_extract_under_the_link_rules() {
    let fixture = Fixture::new();
    let path = fixture.0.join("links.rar");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/rars/tests/fixtures/rar50/flat_links.rar"),
        &path,
    )
    .unwrap();

    let listed = success(cli("list", &path, &["--json"]));
    let entry = |name: &str| {
        listed["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"]["display"] == name)
            .unwrap_or_else(|| panic!("{name} is listed"))
            .clone()
    };
    assert_eq!(
        entry("b/hard.txt")["link"],
        json!({"type": "hard_link", "source": 0})
    );
    assert_eq!(
        entry("b/copy.txt")["link"],
        json!({"type": "copy", "source": 0})
    );
    assert_eq!(entry("a/sym.txt")["link"]["target"], "../c/target.txt");
    assert!(entry("local.txt").get("link").is_none());

    let tested = success(cli("test", &path, &["--json"]));
    assert_eq!(tested["data"]["report"]["outcome"], "verified");

    let output = fixture.0.join("out");
    let report = success(extract(&path, &output, &[]));
    let report = &report["data"]["report"];
    assert_eq!(report["status"], "completed");
    assert_eq!(report["files_written"], 3);
    assert_eq!(report["skipped"][0]["path"], "a/abs.txt");
    assert_eq!(report["skipped"][0]["reason"], "link_target_outside");
    assert!(fs::symlink_metadata(output.join("a/abs.txt")).is_err());
    assert_eq!(fs::read(output.join("b/copy.txt")).unwrap(), b"target\n");
    assert_eq!(fs::read(output.join("b/hard.txt")).unwrap(), b"target\n");
    let not_created = report["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|skipped| skipped["reason"] == "link_not_created")
        .count();
    // Windows creates symbolic links only in Developer Mode.
    assert_eq!(
        report["links_created"].as_u64().unwrap() as usize + not_created,
        3
    );
    if cfg!(unix) {
        assert_eq!(not_created, 0);
        assert_eq!(
            fs::read_link(output.join("a/sym.txt")).unwrap(),
            Path::new("../c/target.txt")
        );
    }

    let text = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("extract")
        .arg("--output")
        .arg(fixture.0.join("text"))
        .arg("--")
        .arg(&path)
        .output()
        .unwrap();
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("Files written: 3\n"), "{text}");
    assert!(
        text.contains("link target is outside the destination"),
        "{text}"
    );
    if cfg!(unix) {
        assert!(text.contains("Links created: 3\n"), "{text}");
    }
}
