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

/// RAR 7.23 for Linux wrote this archive with a 4480 MiB dictionary for
/// two text files of about 30 KB (see THIRD_PARTY_NOTICES.md).
const RAR7_DICTIONARY: &str = include_str!("../../../../tests/fixtures/rar-v70-dictionary.hex");

fn read_vint(bytes: &[u8], at: &mut usize) -> u64 {
    let mut value = 0u64;
    let mut shift = 0;
    loop {
        let byte = bytes[*at];
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return value;
        }
        shift += 7;
    }
}

fn write_vint(mut value: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// RAR 7.23 for Linux wrote this solid archive of four text files with a
/// 4224 MiB dictionary (see THIRD_PARTY_NOTICES.md).
const RAR7_SOLID: &str = include_str!("../../../../tests/fixtures/rar-v70-solid.hex");

/// The RAR 7 sample with its first file's header declaring `size` bytes of
/// data and RAR 7's dictionary field `power`, with the header's size and
/// CRC32 rewritten to match.
fn rar7_declaring(size: u64, power: u64) -> Vec<u8> {
    first_file_declaring(&fixture_bytes(RAR7_DICTIONARY), size, |info| {
        info & !(0x3ff << 10) | power << 10
    })
}

/// `archive` with its first file's header declaring `size` bytes of data
/// and the compression information `info` makes of its own, with the
/// header's size and CRC32 rewritten to match.
fn first_file_declaring(archive: &[u8], size: u64, info: impl Fn(u64) -> u64) -> Vec<u8> {
    let mut at = 8;
    loop {
        let start = at;
        let mut cursor = start + 4;
        let header_size = read_vint(archive, &mut cursor);
        let body = cursor;
        let end = body + usize::try_from(header_size).unwrap();
        let header_type = read_vint(archive, &mut cursor);
        let flags = read_vint(archive, &mut cursor);
        if flags & 1 != 0 {
            read_vint(archive, &mut cursor);
        }
        let data = if flags & 2 != 0 {
            read_vint(archive, &mut cursor)
        } else {
            0
        };
        if header_type != 2 {
            at = end + usize::try_from(data).unwrap();
            continue;
        }
        let file_flags = read_vint(archive, &mut cursor);
        let size_at = cursor;
        read_vint(archive, &mut cursor);
        let size_end = cursor;
        read_vint(archive, &mut cursor); // attributes
        if file_flags & 2 != 0 {
            cursor += 4;
        }
        if file_flags & 4 != 0 {
            cursor += 4;
        }
        let info_at = cursor;
        let compression = read_vint(archive, &mut cursor);
        let mut header = archive[body..size_at].to_vec();
        write_vint(size, &mut header);
        header.extend_from_slice(&archive[size_end..info_at]);
        write_vint(info(compression), &mut header);
        header.extend_from_slice(&archive[cursor..end]);
        let mut sized = Vec::new();
        write_vint(header.len() as u64, &mut sized);
        sized.extend_from_slice(&header);
        let mut out = archive[..start].to_vec();
        out.extend_from_slice(&crc32(&sized).to_le_bytes());
        out.extend_from_slice(&sized);
        out.extend_from_slice(&archive[end..]);
        return out;
    }
}

/// RAR refuses the RAR 7 sample unless `-md` allows 4480 MiB, because
/// UnRAR allocates the declared dictionary. ArcForge reads each file with
/// the memory its data needs, about 30 KB, and names the amount when
/// --max-memory-bytes is smaller (#583).
#[test]
fn a_rar_7_dictionary_over_4_gib_reads_with_the_memory_its_files_need() {
    let fixture = Fixture::new();
    let path = fixture.0.join("v70.rar");
    fs::write(&path, fixture_bytes(RAR7_DICTIONARY)).unwrap();

    let tested = cli("test", &path, &[]);
    assert!(
        tested.status.success(),
        "{}",
        String::from_utf8_lossy(&tested.stderr)
    );
    let destination = fixture.0.join("out");
    let extracted = extract(&path, &destination, &["--max-memory-bytes", "33000"]);
    assert!(
        extracted.status.success(),
        "{}",
        String::from_utf8_lossy(&extracted.stderr)
    );
    assert_eq!(
        fs::read_to_string(destination.join("a.txt")).unwrap(),
        "alpha line\n".repeat(3000)
    );
    assert_eq!(
        fs::read_to_string(destination.join("b.txt")).unwrap(),
        "beta line\n".repeat(3000)
    );

    let refused = cli("test", &path, &["--max-memory-bytes", "16384"]);
    assert_eq!(refused.status.code(), Some(4));
    let text = String::from_utf8(refused.stderr).unwrap();
    assert!(
        text.contains("decoding needs 32.2 KiB of memory, more than the 16 KiB allowed"),
        "{text}"
    );
    assert!(
        text.contains("To decode it, give --max-memory-bytes 33000 or more."),
        "{text}"
    );
}

/// A RAR window over 4 GiB is read only with --max-memory-bytes, however
/// much memory is available, as RAR reads such a dictionary only with
/// `-md`. The sample's first file is patched to declare 5 GiB of data and
/// an 8 GiB dictionary; the check comes before anything is decoded. A
/// machine with less than 5 GiB available refuses it for that reason
/// instead, with the same option to give.
#[test]
fn a_rar_window_over_4_gib_needs_the_memory_option() {
    const NEEDED: u64 = 5 << 30;
    let fixture = Fixture::new();
    let path = fixture.0.join("large.rar");
    // RAR 7's dictionary field 16 with no fraction: 32 << 28, 8 GiB.
    fs::write(&path, rar7_declaring(NEEDED, 16)).unwrap();

    let refused = cli("test", &path, &[]);
    assert_eq!(refused.status.code(), Some(4));
    let text = String::from_utf8(refused.stderr).unwrap();
    let refused_json = cli("test", &path, &["--json"]);
    assert_eq!(refused_json.status.code(), Some(4));
    let value: Value = serde_json::from_slice(&refused_json.stderr).unwrap();
    assert_eq!(value["data"]["error"]["kind"], "memory_needed");
    let detail = &value["data"]["error"]["detail"];
    assert_eq!(detail["needed"], NEEDED);
    if detail["limit"]["kind"] != "unasked" {
        // Too little memory now, or none measured: that is the reason
        // given, with the same option.
        assert!(
            ["available", "unmeasured"].contains(&detail["limit"]["kind"].as_str().unwrap()),
            "{detail}"
        );
        assert!(
            detail["limit"]["bytes"].as_u64().unwrap() < NEEDED,
            "{detail}"
        );
        // The bytes follow when what is available reads as 5 GiB too.
        assert!(text.contains("decoding needs 5 GiB"), "{text}");
        assert!(text.contains("--max-memory-bytes 5368709120"), "{text}");
    } else {
        assert_eq!(
            detail["limit"],
            json!({"kind": "unasked", "bytes": 4_u64 << 30})
        );
        assert!(
            text.contains(
                "decoding needs 5 GiB of memory, more than the 4 GiB taken without asking"
            ),
            "{text}"
        );
        assert!(
            text.contains("To decode it, give --max-memory-bytes 5368709120 or more."),
            "{text}"
        );
    }

    // With the option the check passes, and the file, which holds 33,000
    // bytes and not the 5 GiB its header declares, fails as damaged.
    let allowed = cli("test", &path, &["--max-memory-bytes", &NEEDED.to_string()]);
    let text = String::from_utf8_lossy(&allowed.stderr);
    assert!(!allowed.status.success());
    assert!(!text.contains("decoding needs"), "{text}");
}

/// In a solid RAR 7 archive past 4 GiB each later file needs more memory
/// than the one before, as its window holds the files before it. A refusal
/// names what the whole test, hash or extraction needs, and giving that
/// amount lets it finish without another refusal (#583). The solid sample's
/// first file is patched to declare 4 GiB and a byte, so the four files
/// need 4,294,967,297 to 4,294,989,497 bytes; the first holds 11,000 bytes
/// and fails as damaged, and the others read. A machine with less memory
/// available than the need, or none measured, refuses for that reason
/// instead, with the same amount.
#[test]
fn a_refusal_names_what_a_solid_rar_needs_through_its_last_file() {
    const FIRST: u64 = (4 << 30) + 1;
    const THIRD: u64 = FIRST + 9_000 + 7_700;
    const LAST: u64 = THIRD + 5_500;
    let fixture = Fixture::new();
    let path = fixture.0.join("crossing.rar");
    fs::write(
        &path,
        first_file_declaring(&fixture_bytes(RAR7_SOLID), FIRST, |info| info),
    )
    .unwrap();
    let refused = |output: std::process::Output, needed: u64| {
        assert_eq!(
            output.status.code(),
            Some(4),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let value: Value = serde_json::from_slice(&output.stderr).unwrap();
        let detail = &value["data"]["error"]["detail"];
        assert_eq!(value["data"]["error"]["kind"], "memory_needed", "{value}");
        assert_eq!(detail["needed"], needed, "{detail}");
        assert!(
            ["unasked", "available", "unmeasured"]
                .contains(&detail["limit"]["kind"].as_str().unwrap()),
            "{detail}"
        );
    };
    for command in ["test", "hash"] {
        refused(cli(command, &path, &["--json"]), LAST);
        let text = String::from_utf8(cli(command, &path, &[]).stderr).unwrap();
        // The hint words it by the reason, but always with this amount.
        assert!(
            text.contains("give --max-memory-bytes 4294989497"),
            "{command}: {text}"
        );
        // A selection needs what its last file needs.
        refused(
            cli(command, &path, &["--json", "--entry", "1", "--entry", "2"]),
            THIRD,
        );

        let read = cli(
            command,
            &path,
            &["--json", "--max-memory-bytes", &LAST.to_string()],
        );
        assert!(read.stderr.is_empty(), "{command}: {read:?}");
        let value: Value = serde_json::from_slice(&read.stdout).unwrap();
        let report = &value["data"]["report"];
        assert_eq!(
            (
                &report["verified"],
                &report["damaged"],
                &report["not_tested"]
            ),
            (&json!(3), &json!(1), &json!(0)),
            "{command}: {report}"
        );
        assert_eq!(report["entries"][0]["result"], "damaged", "{report}");
    }

    let destination = fixture.0.join("out");
    refused(
        extract(
            &path,
            &destination,
            &["--entry", "1", "--entry", "2", "--entry", "3"],
        ),
        LAST,
    );
    assert!(!destination.exists());
    let report = success(extract(
        &path,
        &destination,
        &[
            "--entry",
            "1",
            "--entry",
            "2",
            "--entry",
            "3",
            "--max-memory-bytes",
            &LAST.to_string(),
        ],
    ));
    assert_eq!(report["data"]["report"]["status"], "completed", "{report}");
    for (name, line, lines) in [
        ("b.txt", "beta line\n", 900),
        ("c.txt", "gamma line\n", 700),
        ("d.txt", "delta line\n", 500),
    ] {
        assert_eq!(
            fs::read_to_string(destination.join(name)).unwrap(),
            line.repeat(lines)
        );
    }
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

/// `create ARGS -- ARCHIVE INPUT`
fn create(archive: &Path, input: &str, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("create")
        .args(args)
        .arg("--")
        .arg(archive)
        .arg(input)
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
        ("rar", "smallest", true),
    ] {
        let output = fixture.0.join(format!("{format}-{level}-{solid}.rar"));
        let mut args = vec!["--format", format, "--level", level, "--json"];
        if solid {
            args.push("--solid");
        }
        let created = create(&output, folder, &args);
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
    let text = create(&output, folder, &["--format", "rar4", "--solid"]);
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
    let input = input.to_str().unwrap();
    for (args, message) in [
        (
            vec!["--format", "rar", "--level", "6"],
            "the level of rar is 0 to 5, default 3, or smallest",
        ),
        (
            vec!["--format", "rar4", "--level", "smallest"],
            "the level of rar4 is 0 to 5, default 3.",
        ),
        (
            vec!["--format", "7z", "--level", "smallest"],
            "'--format' says 7z, and the name of the new archive ends in .rar",
        ),
        (
            vec!["--format", "rar", "--level", "best"],
            "'--level' does not accept 'best': write a whole number, or smallest for RAR 5",
        ),
        (
            vec!["--format", "rar", "--level", "0", "--solid"],
            "'--solid' needs a level above 0",
        ),
        (
            vec!["--format", "rar4", "--compression", "stored"],
            "'--compression' does not apply to rar4. It is for zip",
        ),
    ] {
        let result = create(&output, input, &args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(said.contains(message), "{args:?}: {said}");
        assert!(!output.exists(), "{args:?}");
    }
    for (name, args, message) in [
        (
            "out.zip",
            &["--level", "smallest"][..],
            "the level of zip is 1 to 9",
        ),
        (
            "out.zip",
            &["--solid"],
            "'--solid' does not apply to zip. It is for 7z, rar and rar4",
        ),
        ("out.gz", &["--solid"], "'--solid' does not apply to gzip"),
    ] {
        let path = fixture.0.join(name);
        let result = create(&path, input, args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        let said = String::from_utf8_lossy(&result.stderr);
        assert!(said.contains(message), "{args:?}: {said}");
        assert!(!path.exists(), "{args:?}");
    }
    let separate = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["create", "--format", "rar", "--each"])
        .arg(&fixture.0)
        .arg(input)
        .output()
        .unwrap();
    assert_eq!(separate.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&separate.stderr).contains("'--each' does not apply to rar."));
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
            .join("../../tests/fixtures/rars/rar50/flat_links.rar"),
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
    // The link that leads out of the destination is missing.
    let report = left_out(extract(&path, &output, &[]));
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

    let text = Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("extract")
        .arg("--output")
        .arg(fixture.0.join("text"))
        .arg("--")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(text.status.code(), Some(11));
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

fn entry_id(archive: &Path, name: &str) -> String {
    let listed = success(cli("list", archive, &["--json"]));
    listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"]["display"] == name)
        .unwrap_or_else(|| panic!("{name} is listed"))["id"]
        .to_string()
}

fn entry_names(archive: &Path) -> Vec<String> {
    let listed = success(cli("list", archive, &["--json"]));
    listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"]["display"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn delete_rename_and_comment_save_an_official_rar_archive() {
    let fixture = Fixture::new();
    let path = field_notes(&fixture);
    let original = fs::read(&path).unwrap();
    let info = success(cli("info", &path, &["--json"]));
    let operations = info["data"]["capabilities"]["operations"]
        .as_array()
        .unwrap();
    for operation in [
        "delete",
        "rename",
        "edit_comment",
        "save_copy",
        "replace_archive",
    ] {
        assert!(
            operations.iter().any(|value| value == operation),
            "{operation}"
        );
    }

    // Delete one file into a new copy.
    let journal = "Field Notes/Journal/2026-11-28.txt";
    let deleted = fixture.0.join("deleted.rar");
    let report = success(cli(
        "delete",
        &path,
        &[
            "--json",
            "--entry",
            &entry_id(&path, journal),
            "--output",
            deleted.to_str().unwrap(),
        ],
    ));
    assert_eq!(report["data"]["entries_removed"], 1);
    assert_eq!(fs::read(&path).unwrap(), original);
    let info = success(cli("info", &deleted, &["--json"]));
    assert_eq!(info["data"]["entry_count"], 6);
    let details = info["data"]["properties"]["format_details"]
        .as_array()
        .unwrap()
        .clone();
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
    let tested = success(cli("test", &deleted, &["--json"]));
    assert_eq!(tested["data"]["report"]["outcome"], "verified");
    let extracted = fixture.0.join("deleted-out");
    success(extract(&deleted, &extracted, &[]));
    for (name, size, crc) in FILES {
        if name == journal {
            assert!(!extracted.join(name).exists());
            continue;
        }
        let written = fs::read(extracted.join(name)).unwrap();
        assert_eq!(written.len() as u64, size, "{name}");
        assert_eq!(crc32(&written), crc, "{name}");
    }

    // A dry run names the format and gives the ID a save must match.
    let renamed = fixture.0.join("renamed.rar");
    let rename_args = |extra: &[&'static str]| {
        let mut args = vec![
            "--folder".to_owned(),
            "Field Notes/Journal".to_owned(),
            "--name".to_owned(),
            "Diary".to_owned(),
            "--output".to_owned(),
            renamed.to_str().unwrap().to_owned(),
        ];
        args.extend(extra.iter().map(|value| (*value).to_owned()));
        args
    };
    let args = rename_args(&["--dry-run"]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let review = cli("rename", &path, &args);
    assert!(review.status.success());
    let review = String::from_utf8(review.stdout).unwrap();
    assert!(review.starts_with("RAR metadata review\n"), "{review}");
    let args = rename_args(&["--dry-run", "--json"]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let review = success(cli("rename", &path, &args));
    assert_eq!(review["kind"], "rewrite_metadata_preview");
    let id = review["data"]["review_id"].as_str().unwrap().to_owned();
    assert!(!renamed.exists());
    let args = rename_args(&["--json", "--expect-rewrite"]);
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    args.push(&id);
    let report = success(cli("rename", &path, &args));
    assert_eq!(report["data"]["entries_renamed"], 3);
    let names = entry_names(&renamed);
    assert!(
        names.contains(&"Field Notes/Diary/2026-11-29.txt".to_owned()),
        "{names:?}"
    );
    assert!(
        !names.iter().any(|name| name.contains("Journal")),
        "{names:?}"
    );

    // The comment changes in place, then goes.
    let output = cli(
        "comment",
        &renamed,
        &["--text", "Second edition", "--in-place"],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("(archive comment replaced)"));
    let info = success(cli("info", &renamed, &["--json"]));
    assert_eq!(
        info["data"]["properties"]["comment"]["text"],
        "Second edition"
    );
    let output = cli("comment", &renamed, &["--clear", "--in-place"]);
    assert!(output.status.success());
    let info = success(cli("info", &renamed, &["--json"]));
    assert_eq!(info["data"]["comment_hex"], "");
    let tested = success(cli("test", &renamed, &["--json"]));
    assert_eq!(tested["data"]["report"]["outcome"], "verified");
    assert_eq!(fs::read(&path).unwrap(), original);
}

/// `comment --text-file` takes a comment as long as the archive's format
/// holds (#543): the 256 KB official RAR writes for a RAR 5 archive, where
/// it took only a ZIP's 65,535 bytes before, and 65,535 bytes for a ZIP. One
/// byte more is refused, and nothing is written.
#[test]
fn a_comment_file_may_be_as_long_as_the_archive_format_holds() {
    let fixture = Fixture::new();
    let rar = field_notes(&fixture);
    let zip = super::nested::create_zip(&fixture.0, "plain", &[("a.txt", b"a")]);
    let text = |length: usize| {
        let path = fixture.0.join(format!("comment-{length}.txt"));
        fs::write(&path, "c".repeat(length)).unwrap();
        path
    };
    for (archive, limit) in [(&rar, 256 * 1024), (&zip, 65_535)] {
        let output = fixture.0.join(format!("longest-{limit}"));
        let report = success(cli(
            "comment",
            archive,
            &[
                "--json",
                "--text-file",
                text(limit).to_str().unwrap(),
                "--output",
                output.to_str().unwrap(),
            ],
        ));
        assert_eq!(report["data"]["archive_comment_changed"], true);
        let info = success(cli("info", &output, &["--json"]));
        assert_eq!(
            info["data"]["properties"]["comment"]["text"]
                .as_str()
                .map(str::len),
            Some(limit)
        );

        let refused = fixture.0.join(format!("refused-{limit}"));
        let result = cli(
            "comment",
            archive,
            &[
                "--text-file",
                text(limit + 1).to_str().unwrap(),
                "--output",
                refused.to_str().unwrap(),
            ],
        );
        assert!(!result.status.success());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains(&limit.to_string()), "{error}");
        assert!(!refused.exists());
    }
}

/// A save copies the files it keeps without decoding them (#448). With a
/// recovery record in the source, damage the record finds in a kept file
/// stops the save, to a new file and in place, and nothing changes.
#[test]
fn a_damaged_kept_file_stops_a_save_when_the_recovery_record_finds_it() {
    for in_place in [false, true] {
        let fixture = Fixture::new();
        let path = fixture.0.join("recovery.rar");
        // RAR 3.00 wrote one compressed file and a recovery record; its
        // packed data runs from byte 67 to byte 9819.
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/rars/rar15_40/rar300/with_recovery_rar300.rar"),
            &path,
        )
        .unwrap();
        let mut bytes = fs::read(&path).unwrap();
        bytes[5_000] ^= 0x55;
        fs::write(&path, &bytes).unwrap();
        let id = entry_id(&path, "bigtext_64k.bin");
        let output = fixture.0.join("renamed.rar");
        let mut args = vec!["--entry", id.as_str(), "--name", "renamed.bin"];
        let target = output.to_str().unwrap();
        if in_place {
            args.push("--in-place");
        } else {
            args.extend(["--output", target]);
        }
        let saved = cli("rename", &path, &args);
        assert!(!saved.status.success(), "in place: {in_place}");
        let errors = String::from_utf8_lossy(&saved.stderr);
        assert!(
            errors.contains("bigtext_64k.bin is damaged in the source archive")
                && errors.contains("repair the archive with its recovery record first"),
            "in place: {in_place}: {errors}"
        );
        assert_eq!(fs::read(&path).unwrap(), bytes, "in place: {in_place}");
        assert!(!output.exists(), "in place: {in_place}");
    }
}

/// Without a recovery record a save copies a damaged kept file as it is,
/// as `rar d` does, and says it copied kept files unchecked; Test still
/// finds the damage.
#[test]
fn a_save_without_a_recovery_record_says_it_copied_kept_files_unchecked() {
    for in_place in [false, true] {
        let fixture = Fixture::new();
        let folder = fixture.0.join("notes");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.txt"), "alpha line\n".repeat(400)).unwrap();
        fs::write(folder.join("b.txt"), "beta line\n".repeat(400)).unwrap();
        let path = fixture.0.join("stored.rar");
        let created = create(
            &path,
            folder.to_str().unwrap(),
            &["--format", "rar", "--level", "0"],
        );
        assert!(
            created.status.success(),
            "{}",
            String::from_utf8_lossy(&created.stderr)
        );
        let mut bytes = fs::read(&path).unwrap();
        let at = bytes
            .windows(10)
            .position(|window| window == b"alpha line")
            .expect("the stored text");
        bytes[at + 100] ^= 0x20;
        fs::write(&path, &bytes).unwrap();
        let id = entry_id(&path, "notes/b.txt");
        let output = fixture.0.join("edited.rar");
        let mut args = vec!["--entry", id.as_str()];
        let target = output.to_str().unwrap();
        if in_place {
            args.push("--in-place");
        } else {
            args.extend(["--output", target]);
        }
        let saved = cli("delete", &path, &args);
        assert!(
            saved.status.success(),
            "in place: {in_place}: {}",
            String::from_utf8_lossy(&saved.stderr)
        );
        let text = String::from_utf8_lossy(&saved.stdout);
        assert!(
            text.contains("1 kept file was copied without decoding, and the archive has no recovery record to check it against; Test checks it."),
            "in place: {in_place}: {text}"
        );
        assert!(
            !text.contains("CRC32 verified"),
            "in place: {in_place}: {text}"
        );
        let written = if in_place { &path } else { &output };
        let tested = cli("test", written, &["--json"]);
        assert_eq!(tested.status.code(), Some(10), "in place: {in_place}");
        let report: serde_json::Value = serde_json::from_slice(&tested.stdout).unwrap();
        assert_eq!(
            report["data"]["report"]["outcome"], "damaged",
            "in place: {in_place}: {report}"
        );
        assert_eq!(
            report["data"]["report"]["damaged"], 1,
            "in place: {in_place}"
        );
    }
}

#[test]
fn an_encrypted_rar_archive_is_edited_only_with_its_password() {
    let fixture = Fixture::new();
    let path = fixture.0.join("locked.rar");
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/rars/rar50/password_aes.rar"
        ),
        &path,
    )
    .unwrap();
    let original = fs::read(&path).unwrap();
    let output = fixture.0.join("saved.rar");
    let args = [
        "--json",
        "--entry",
        "0",
        "--output",
        output.to_str().unwrap(),
    ];
    let missing = cli(
        "rename",
        &path,
        &[&args[..], &["--name", "renamed.txt"]].concat(),
    );
    assert_eq!(missing.status.code(), Some(15));
    let failure: Value = serde_json::from_slice(&missing.stderr).expect("structured failure");
    assert_eq!(failure["data"]["exit_code"], 15, "{failure}");
    assert!(!output.exists());

    let saved = super::passwords::archive_command(
        "rename",
        &path,
        &[&args[..], &["--name", "renamed.txt", "--password-stdin"]].concat(),
        "password\n",
    );
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let tested = super::passwords::archive_command(
        "test",
        &output,
        &["--json", "--password-stdin"],
        "password\n",
    );
    assert!(
        tested.status.success(),
        "{}",
        String::from_utf8_lossy(&tested.stderr)
    );
}

/// The first bytes of a Windows program, then noise without a RAR
/// signature, `length` bytes in all. Not a RAR self-extractor module.
fn windows_program(length: usize) -> Vec<u8> {
    let mut bytes = b"MZ".to_vec();
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    while bytes.len() < length {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(length);
    assert!(!bytes.windows(4).any(|window| window == b"Rar!"));
    bytes
}

/// A self-extracting RAR (#423): Field Notes after a 70,013-byte program.
#[test]
fn a_self_extracting_rar_lists_tests_extracts_and_shows_where_the_archive_starts() {
    let fixture = Fixture::new();
    let path = fixture.0.join("Field Notes.exe");
    let mut bytes = windows_program(70_013);
    bytes.extend_from_slice(&fixture_bytes(FIELD_NOTES));
    fs::write(&path, &bytes).unwrap();

    let info = success(cli("info", &path, &["--json"]));
    assert_eq!(info["data"]["capabilities"]["provider"], "rars");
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
    assert_eq!(detail("Self-extracting").as_deref(), Some("Yes"));
    assert_eq!(detail("Archive starts at").as_deref(), Some("byte 70,013"));
    let text = cli("info", &path, &[]);
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("Self-extracting: Yes\n"), "{text}");
    assert!(text.contains("Archive starts at: byte 70,013\n"), "{text}");

    let listed = success(cli("list", &path, &["--json"]));
    let entries = listed["data"]["entries"].as_array().unwrap();
    for (name, size, crc) in FILES {
        let entry = entries
            .iter()
            .find(|entry| entry["name"]["display"] == name)
            .unwrap_or_else(|| panic!("{name} is listed"));
        assert_eq!(entry["size"], size, "{name}");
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

    // Deleting a file keeps the program in front of the archive.
    let journal = "Field Notes/Journal/2026-11-28.txt";
    let deleted = fixture.0.join("trimmed.exe");
    let saved = success(cli(
        "delete",
        &path,
        &[
            "--json",
            "--entry",
            &entry_id(&path, journal),
            "--output",
            deleted.to_str().unwrap(),
        ],
    ));
    assert_eq!(saved["data"]["entries_removed"], 1);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let written = fs::read(&deleted).unwrap();
    assert_eq!(&written[..70_013], &bytes[..70_013]);
    let info = success(cli("info", &deleted, &["--json"]));
    assert_eq!(info["data"]["entry_count"], 6);
    let starts = info["data"]["properties"]["format_details"]
        .as_array()
        .unwrap()
        .iter()
        .find(|detail| detail["label"] == "Archive starts at")
        .map(|detail| detail["value"].clone());
    assert_eq!(starts, Some(json!("byte 70,013")));
}

/// A program that only holds the bytes of a RAR signature is reported as a
/// program, with its own exit code, not as a damaged RAR archive.
#[test]
fn a_program_with_only_a_rar_signature_is_reported_as_a_program() {
    let fixture = Fixture::new();
    let path = fixture.0.join("tool.exe");
    let mut bytes = windows_program(9_000);
    bytes.extend_from_slice(b"Rar!\x1a\x07\x01\x00");
    bytes.extend_from_slice(&windows_program(2_000)[2..]);
    fs::write(&path, bytes).unwrap();
    let output = cli("list", &path, &["--json"]);
    assert_eq!(output.status.code(), Some(6));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["data"]["open_failure"]["kind"], "not_archive");
    assert_eq!(
        error["data"]["open_failure"]["content"],
        "a Windows program"
    );
}
