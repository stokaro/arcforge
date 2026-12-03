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
