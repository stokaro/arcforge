use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn fixture_bytes(hex: &str) -> Vec<u8> {
    let hex: String = hex.split_whitespace().collect();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!(
            "arcforge-cli-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).expect("isolated test directory");
        let bytes = fixture_bytes(include_str!("../../../tests/fixtures/python-zipfile.hex"));
        fs::write(directory.join("sample.zip"), bytes).unwrap();
        Self(directory)
    }
    fn path(&self) -> PathBuf {
        self.0.join("sample.zip")
    }
    fn adapter_inventory() -> Self {
        let fixture = Self::new();
        let bytes = fixture_bytes(include_str!(
            "../../../tests/fixtures/adapter-inventory.hex"
        ));
        fs::write(fixture.path(), bytes).unwrap();
        fixture
    }
    fn name_evidence() -> Self {
        let fixture = Self::new();
        let hex: String = include_str!("../../../tests/fixtures/zip-name-evidence.hex")
            .split_whitespace()
            .collect();
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
            .collect();
        fs::write(fixture.path(), bytes).unwrap();
        fixture
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `afc COMMAND ARGS -- ARCHIVE`, where a command can have several words.
fn cli(command: &str, archive: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(command.split(' '))
        .args(args)
        .arg("--")
        .arg(archive)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run independent CLI process")
}

/// `afc create ARGS -- ARCHIVE INPUT`.
fn create(archive: &Path, input: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("create")
        .args(args)
        .arg("--")
        .args([archive, input])
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run creation without a display")
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).expect("structured success")
}

/// The result of a command that left something out, which ends with 11.
fn incomplete(output: Output) -> Value {
    assert_eq!(
        output.status.code(),
        Some(11),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).expect("a structured result")
}

fn extract(archive: &Path, destination: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("extract")
        .arg("--json")
        .args(args)
        .arg("--output")
        .arg(destination)
        .arg("--")
        .arg(archive)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run extraction without a display")
}

/// The report of an extraction that left out files (exit code 11).
fn left_out(output: Output) -> Value {
    assert_eq!(output.status.code(), Some(11), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).expect("structured report");
    value["data"]["report"].clone()
}

fn archive_failure(output: Output) -> Value {
    assert_eq!(output.status.code(), Some(4));
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).expect("structured failure");
    assert_eq!(value["kind"], "error");
    assert_eq!(value["data"]["exit_code"], 4);
    value
}

#[test]
fn independent_python_zip_lists_inspects_and_previews_without_changing_source() {
    let fixture = Fixture::new();
    let original = fs::read(fixture.path()).unwrap();
    let listing = success(cli("list", &fixture.path(), &["--json"]));
    assert_eq!(listing["kind"], "list");
    assert_eq!(listing["data"]["entries"].as_array().unwrap().len(), 2);
    assert_eq!(
        listing["data"]["entries"][0]["name"]["display"],
        "hello.txt"
    );
    assert_eq!(
        listing["data"]["entries"][1]["name"]["display"],
        "folder/Привет.txt"
    );
    assert_eq!(
        listing["data"]["entries"][1]["name"]["provenance"],
        "declared_utf8"
    );
    assert_eq!(
        listing["data"]["entries"][0]["raw_name_hex"],
        "68656c6c6f2e747874"
    );
    let info = success(cli("info", &fixture.path(), &["--json"]));
    assert_eq!(info["data"]["entry_count"], 2);
    assert_eq!(
        info["data"]["metadata_revision"],
        listing["data"]["metadata_revision"]
    );
    assert_eq!(info["data"]["provisional_names"], 0);
    for (id, expected) in [("0", "Hello from ArcForge.\n"), ("1", "Привет из ZIP.\n")] {
        let preview = success(cli("preview", &fixture.path(), &["--json", "--entry", id]));
        assert_eq!(preview["data"]["preview"]["text"], expected);
        assert_eq!(preview["data"]["preview"]["crc32_verified"], true);
    }
    assert_eq!(fs::read(fixture.path()).unwrap(), original);
}

#[test]
fn list_container_reports_parents_synthetic_folders_and_recorded_facts() {
    let fixture = Fixture::new();
    let listing = success(cli("list", &fixture.path(), &["--container", "--json"]));
    assert_eq!(listing["kind"], "container");
    let data = &listing["data"];
    assert_eq!(data["schema"], "arcforge.container-entries");
    assert_eq!(data["scope"]["format"], "zip");
    let entries = data["entries"].as_array().unwrap();
    let folder = entries
        .iter()
        .find(|entry| entry["origin"] == "synthetic_folder")
        .unwrap();
    assert_eq!(folder["path"], "folder");
    assert_eq!(folder["raw_name_hex"], Value::Null);
    assert_eq!(folder["size"], Value::Null);
    let child = entries
        .iter()
        .find(|entry| entry["path"] == "folder/Привет.txt")
        .unwrap();
    assert_eq!(child["parent"], folder["id"]);
    assert_eq!(child["codec"], "deflate");
    assert_eq!(child["checksums"][0]["algorithm"], "crc32");

    let refused = cli("list", &fixture.path(), &["--container"]);
    assert_eq!(refused.status.code(), Some(2));
}

#[test]
fn test_reads_every_entry_and_goes_on_past_a_damaged_one() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let checked = success(cli("test", &path, &["--json"]));
    assert_eq!(checked["kind"], "test");
    let report = &checked["data"]["report"];
    assert_eq!(report["whole_archive"], true);
    assert_eq!(report["outcome"], "verified");
    assert_eq!(report["entries"][0]["entry_id"], 0);
    assert_eq!(report["entries"][1]["entry_id"], 1);
    assert_eq!(report["entries"][1]["result"], "verified");

    // Damage the first entry: the second is still read and reported.
    let mut bytes = fs::read(&path).unwrap();
    let name = b"hello.txt";
    let data = bytes
        .windows(name.len())
        .position(|window| window == name)
        .unwrap()
        + name.len();
    bytes[data] ^= 0xff;
    fs::write(&path, &bytes).unwrap();
    let output = cli("test", &path, &["--json"]);
    assert_eq!(output.status.code(), Some(10), "damaged");
    assert!(output.stderr.is_empty());
    let failed: Value = serde_json::from_slice(&output.stdout).expect("report on stdout");
    let report = &failed["data"]["report"];
    assert_eq!(report["outcome"], "damaged");
    assert_eq!(report["entries"][0]["result"], "damaged");
    assert!(report["entries"][0]["reason"].is_string());
    assert_eq!(report["entries"][1]["result"], "verified");
    assert_eq!(
        (report["verified"].clone(), report["damaged"].clone()),
        (json!(1), json!(1))
    );

    let text = cli("test", &path, &[]);
    assert_eq!(text.status.code(), Some(10));
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("Damaged\tentry 0\thello.txt: "), "{text}");
    assert!(
        text.contains("Damaged: 1 of 2 entries failed; 1 verified, 0 not checked."),
        "{text}"
    );
    assert!(!text.contains("Verified archive"), "{text}");

    let subset = success(cli("test", &path, &["--entry", "1", "--json"]));
    assert_eq!(subset["data"]["report"]["whole_archive"], false);
    assert_eq!(
        subset["data"]["report"]["entries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn hash_streams_entry_bytes_and_checks_the_expected_sha256() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let sha = "10bc4978287c4ed20b57480eeaa7353c4fa765b6236da396e2d77280c58f642d";
    let matched = success(cli(
        "hash",
        &path,
        &["--entry", "0", "--expect", sha, "--json"],
    ));
    assert_eq!(matched["kind"], "hash");
    assert_eq!(matched["data"]["algorithm"], "sha256");
    assert_eq!(matched["data"]["byte_domain"], "uncompressed_entry");
    assert_eq!(matched["data"]["matches_expected"], true);
    assert_eq!(matched["data"]["report"]["entries"][0]["sha256"], sha);
    assert_eq!(
        matched["data"]["report"]["entries"][0]["result"],
        "verified"
    );
    let wrong = "0".repeat(64);
    let failure = archive_failure(cli(
        "hash",
        &path,
        &["--entry", "0", "--expect", &wrong, "--json"],
    ));
    assert_eq!(failure["data"]["error"]["kind"], "hash_mismatch");
    assert_eq!(failure["data"]["error"]["detail"]["entry_id"], 0);
    assert_eq!(failure["data"]["error"]["detail"]["actual_sha256"], sha);
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
}

#[test]
fn inventory_reopens_the_same_view_and_emits_protocol_data_only() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let first = cli("inventory", &path, &[]);
    let repeated = cli("inventory", &path, &[]);
    assert_eq!(
        first.stdout, repeated.stdout,
        "same archive and filename policy"
    );
    assert_eq!(
        first.stdout.iter().filter(|&&byte| byte == b'\n').count(),
        1
    );
    let result = success(first);
    assert_eq!(result["schema"], "arcforge.archive-inventory");
    assert_eq!(result["version"], 1);
    assert_eq!(result["entries"][0]["id"], 0);
    assert_eq!(result["entries"][0]["name"]["path"], "hello.txt");
    assert_eq!(
        result["entries"][0]["name"]["raw_hex"],
        "68656c6c6f2e747874"
    );
    assert_eq!(result["entries"][1]["id"], 1);
    assert_eq!(result["entries"][0]["kind"], "file");
    assert!(result["source"]["native_path"]["hex"].is_string());
    assert_eq!(result["view_revision"].as_str().unwrap().len(), 64);
    assert!(
        result["capabilities"]["operations"]
            .as_array()
            .unwrap()
            .contains(&json!("list"))
    );

    let other_policy = success(cli("inventory", &path, &["--filename-encoding", "cp850"]));
    assert_ne!(result["view_revision"], other_policy["view_revision"]);
    assert_eq!(
        result["source"]["metadata_revision"],
        other_policy["source"]["metadata_revision"]
    );
}

#[test]
fn inventory_retains_duplicate_records_and_unknown_metadata() {
    let fixture = Fixture::adapter_inventory();
    let path = fixture.path();
    // Python zipfile wrote three stored records with DOS dates and a DOS
    // creator, including two same.txt records with different payloads.
    let result = success(cli("inventory", &path, &[]));
    let entries = result["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0]["name"]["path"], "same.txt");
    assert_eq!(entries[1]["name"]["path"], "same.txt");
    assert_eq!(entries[2]["name"]["path"], "folder/same.txt");
    assert_eq!(entries[0]["id"], 0);
    assert_eq!(entries[1]["id"], 1);
    assert_eq!(entries[2]["id"], 2);
    assert_ne!(entries[0]["crc32"], entries[1]["crc32"]);
    assert!(entries[0]["posix_permissions"].is_null());
    assert!(entries[0]["modified"]["utc_seconds"].is_null());
    assert!(entries[0]["modified"]["dos_seconds"].is_number());
}

fn export_entry(archive: &Path, output: &Path, id: &str, view: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args([
            "export",
            "entry",
            "--entry",
            id,
            "--view-revision",
            view,
            "--output",
        ])
        .arg(output)
        .arg("--json")
        .args(args)
        .arg("--")
        .arg(archive)
        .output()
        .expect("run entry export")
}

#[test]
fn export_entry_selects_the_exact_duplicate_and_uses_the_caller_filename() {
    let fixture = Fixture::adapter_inventory();
    let path = fixture.path();
    let source = fs::read(&path).unwrap();
    let policy = ["--filename-encoding", "cp850"];
    let inventory = success(cli("inventory", &path, &policy));
    let view = inventory["view_revision"].as_str().unwrap();
    #[cfg(target_os = "linux")]
    let leaf = {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::OsStr::from_bytes(b"caller-\xff")
    };
    #[cfg(not(target_os = "linux"))]
    let leaf = std::ffi::OsStr::new("caller-資料");
    let output = fixture.0.join(leaf);
    let result = success(export_entry(&path, &output, "1", view, &policy));
    assert_eq!(result["kind"], "export-entry");
    assert_eq!(result["data"]["view_revision"], view);
    assert_eq!(result["data"]["entry_id"], 1);
    assert_eq!(result["data"]["bytes_written"], 7);
    assert_eq!(result["data"]["crc32_verified"], true);
    assert_eq!(fs::read(output).unwrap(), b"second\n");
    assert_eq!(fs::read(path).unwrap(), source);
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
}

#[test]
fn export_entry_rejects_mismatched_views_limits_and_corrupt_payloads() {
    let fixture = Fixture::adapter_inventory();
    let path = fixture.path();
    let output = fixture.0.join("output");
    let inventory = success(cli("inventory", &path, &[]));
    let view = inventory["view_revision"].as_str().unwrap();
    for (id, args, kind) in [
        ("1", &["--filename-encoding", "cp850"][..], "source_changed"),
        ("42", &[], "entry_not_found"),
        ("1", &["--max-entry-bytes", "6"][..], "limit_exceeded"),
        ("1", &["--max-read-bytes", "1"][..], "limit_exceeded"),
    ] {
        let result = archive_failure(export_entry(&path, &output, id, view, args));
        assert_eq!(result["data"]["error"]["kind"], kind);
        assert!(!output.exists());
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    }

    let mut source = fs::read(&path).unwrap();
    let payload = source
        .windows(7)
        .position(|bytes| bytes == b"second\n")
        .unwrap();
    source[payload] ^= 0x40;
    fs::write(&path, &source).unwrap();
    assert_eq!(success(cli("inventory", &path, &[]))["view_revision"], view);
    let result = archive_failure(export_entry(&path, &output, "1", view, &[]));
    assert_eq!(result["data"]["error"]["kind"], "invalid_archive");
    assert!(!output.exists());
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    assert_eq!(fs::read(&path).unwrap(), source);

    fs::write(
        &path,
        fixture_bytes(include_str!("../../../tests/fixtures/python-zipfile.hex")),
    )
    .unwrap();
    let result = archive_failure(export_entry(&path, &output, "1", view, &[]));
    assert_eq!(result["data"]["error"]["kind"], "source_changed");
    assert!(!output.exists());
}

#[test]
fn export_entry_leaves_existing_files_and_links_intact() {
    let fixture = Fixture::adapter_inventory();
    let path = fixture.path();
    let inventory = success(cli("inventory", &path, &[]));
    let view = inventory["view_revision"].as_str().unwrap();
    let victim = fixture.0.join("keep");
    fs::write(&victim, b"unrelated").unwrap();
    let hardlink = fixture.0.join("hardlink");
    fs::hard_link(&victim, &hardlink).unwrap();
    let targets = [&victim, &hardlink, &path];
    for output in targets {
        let before = fs::read(output).unwrap();
        let result = archive_failure(export_entry(&path, output, "1", view, &[]));
        assert_eq!(result["data"]["error"]["kind"], "destination_exists");
        assert_eq!(fs::read(output).unwrap(), before);
    }
    #[cfg(unix)]
    {
        let missing = fixture.0.join("missing");
        let symlink = fixture.0.join("dangling");
        std::os::unix::fs::symlink(&missing, &symlink).unwrap();
        let result = archive_failure(export_entry(&path, &symlink, "1", view, &[]));
        assert_eq!(result["data"]["error"]["kind"], "destination_exists");
        assert_eq!(fs::read_link(symlink).unwrap(), missing);
        assert!(!missing.exists());
    }
}

#[cfg(windows)]
#[test]
fn export_entry_refuses_windows_device_names() {
    let fixture = Fixture::adapter_inventory();
    let path = fixture.path();
    let inventory = success(cli("inventory", &path, &[]));
    let view = inventory["view_revision"].as_str().unwrap();
    for leaf in ["NUL", "con.txt", "LPT¹.bin"] {
        let result = archive_failure(export_entry(&path, &fixture.0.join(leaf), "1", view, &[]));
        assert_eq!(result["data"]["error"]["kind"], "invalid_destination");
    }
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
}

#[test]
fn inventory_round_trips_the_native_archive_path() {
    let fixture = Fixture::new();
    let name = "архив 資料 𐐷.zip";
    #[cfg(target_os = "linux")]
    let name = {
        use std::os::unix::ffi::OsStringExt;
        let mut bytes = name.as_bytes().to_vec();
        bytes.extend_from_slice(b"-\xff");
        std::ffi::OsString::from_vec(bytes)
    };
    let path = fixture.0.join(name);
    fs::rename(fixture.path(), &path).expect("rename archive to native test path");
    let result = success(cli("inventory", &path, &[]));
    let round_trip = decode_inventory_path(&result["source"]["native_path"]);
    assert_eq!(
        fs::canonicalize(&round_trip).unwrap(),
        fs::canonicalize(&path).unwrap()
    );
    let reopened = success(cli("inventory", Path::new(&round_trip), &[]));
    assert_eq!(reopened["view_revision"], result["view_revision"]);
}

fn decode_inventory_path(encoded: &Value) -> std::ffi::OsString {
    let bytes = fixture_bytes(encoded["hex"].as_str().unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        assert_eq!(encoded["encoding"], "unix-bytes");
        std::ffi::OsString::from_vec(bytes)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        assert_eq!(encoded["encoding"], "windows-utf16le");
        let (pairs, remainder) = bytes.as_chunks::<2>();
        assert!(remainder.is_empty());
        let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
        std::ffi::OsString::from_wide(&units)
    }
}

#[cfg(windows)]
#[test]
fn inventory_anchors_a_drive_relative_source_across_working_directories() {
    use std::path::{Component, Prefix};

    let fixture = Fixture::new();
    let original = fixture.path();
    let canonical = fs::canonicalize(&original).unwrap();
    let Some(Component::Prefix(prefix)) = canonical.components().next() else {
        panic!("the test ZIP must have a Windows volume");
    };
    let drive = match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => char::from(letter),
        _ => panic!("the test ZIP must be on a local drive"),
    };
    let relative = format!("{drive}:sample.zip");
    let run_from = |path: &Path, working: &Path| {
        success(
            Command::new(env!("CARGO_BIN_EXE_afc"))
                .current_dir(working)
                .arg("inventory")
                .arg("--")
                .arg(path)
                .output()
                .unwrap(),
        )
    };
    let inventory = run_from(Path::new(&relative), &fixture.0);
    let absolute = PathBuf::from(decode_inventory_path(&inventory["source"]["native_path"]));
    assert!(absolute.is_absolute(), "{absolute:?}");
    let other = fixture.0.join("other");
    fs::create_dir(&other).unwrap();
    let reopened = run_from(&absolute, &other);
    assert_eq!(reopened["view_revision"], inventory["view_revision"]);
    assert_eq!(fs::canonicalize(absolute).unwrap(), canonical);
}

#[test]
fn inventory_keeps_lossless_names_and_escapes_display_controls() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let mut bytes = fs::read(&path).unwrap();
    let original = b"hello.txt";
    let name = b"line\n\x1b.tx";
    let offsets: Vec<_> = bytes
        .windows(original.len())
        .enumerate()
        .filter_map(|(offset, window)| (window == original).then_some(offset))
        .collect();
    assert_eq!(offsets.len(), 2);
    for offset in offsets {
        bytes[offset..offset + original.len()].copy_from_slice(name);
    }
    fs::write(&path, bytes).unwrap();
    let inventory = success(cli("inventory", &path, &[]));
    let name = &inventory["entries"][0]["name"];
    assert_eq!(name["path"], "line\n\u{1b}.tx");
    assert!(
        !name["display"]
            .as_str()
            .unwrap()
            .chars()
            .any(char::is_control)
    );
}

#[test]
fn list_csv_preserves_the_ordinal_revision_and_quoted_multiline_name() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let mut bytes = fs::read(&path).unwrap();
    let original_name = b"hello.txt";
    let quoted_name = b"line,\r\n\"x";
    let offsets: Vec<_> = bytes
        .windows(original_name.len())
        .enumerate()
        .filter_map(|(offset, window)| (window == original_name).then_some(offset))
        .collect();
    assert_eq!(offsets.len(), 2);
    for offset in offsets {
        bytes[offset..offset + original_name.len()].copy_from_slice(quoted_name);
    }
    fs::write(&path, bytes).unwrap();
    let metadata = success(cli("info", &path, &["--json"]));
    let revision = metadata["data"]["metadata_revision"].as_str().unwrap();
    let output = cli("list", &path, &["--csv"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let csv = String::from_utf8(output.stdout).unwrap();
    assert!(csv.starts_with(
        "entry_id,metadata_revision,kind,size,compressed_size,name_state,path,raw_name_hex\r\n"
    ));
    assert!(csv.contains(&format!(
        "\r\n0,{revision},file,21,21,resolved,\"line,\r\n\"\"x\",6c696e652c0d0a2278\r\n"
    )));
    assert!(csv.contains(&format!("\r\n1,{revision},file,")));
    assert_eq!(
        cli("list", &path, &["--csv", "--json"]).status.code(),
        Some(2)
    );
}

#[test]
fn rename_and_extract_require_an_unambiguous_destination() {
    let fixture = Fixture::new();
    let source = fs::read(fixture.path()).unwrap();
    let run = |operation: &str, arguments: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .arg(operation)
            .arg("sample.zip")
            .args(arguments)
            .current_dir(&fixture.0)
            .output()
            .unwrap()
    };
    for (spelling, explicit) in [("--json", "./--json"), ("-h", "./-h")] {
        let omitted = run(
            "rename",
            &["--entry", "0", "--name", "renamed", "--output", spelling],
        );
        assert_eq!(omitted.status.code(), Some(2), "{spelling}");
        assert!(String::from_utf8_lossy(&omitted.stderr).contains("'--output' needs a value"));
        assert!(!fixture.0.join(spelling).exists());

        fs::create_dir(fixture.0.join(spelling)).unwrap();
        let omitted = run("extract", &["--into", spelling]);
        assert_eq!(omitted.status.code(), Some(2), "{spelling}");
        assert!(String::from_utf8_lossy(&omitted.stderr).contains("'--into' needs a value"));
        assert_eq!(fs::read_dir(fixture.0.join(spelling)).unwrap().count(), 0);
        success(run("extract", &["--json", "--into", explicit]));
        assert!(fs::read_dir(fixture.0.join(spelling)).unwrap().count() > 0);
        fs::remove_dir_all(fixture.0.join(spelling)).unwrap();

        success(run(
            "rename",
            &[
                "--json", "--entry", "0", "--name", "renamed", "--output", explicit,
            ],
        ));
        let renamed = success(cli("list", &fixture.0.join(spelling), &["--json"]));
        assert_eq!(renamed["data"]["entries"][0]["name"]["display"], "renamed");
    }
    assert_eq!(fs::read(fixture.path()).unwrap(), source);
}

/// The desktop app offers Direct Mode for a ZIP64 archive saved over its own
/// file, and `info` reports the same answer (#102).
#[test]
fn info_reports_direct_mode_for_a_zip64_archive() {
    let fixture = Fixture::new();
    let path = fixture.0.join("container.bin");
    fs::write(
        &path,
        fixture_bytes(include_str!("../../../tests/fixtures/python-zip64.hex")),
    )
    .unwrap();
    let info = success(cli("info", &path, &["--json"]));
    assert_eq!(info["data"]["direct_mode"], json!({"available": true}));
    let text = String::from_utf8(cli("info", &path, &[]).stdout).unwrap();
    assert!(text.contains("Direct Mode: available\n"), "{text}");
}

#[test]
fn info_and_commands_use_zip64_capabilities_from_the_opened_bytes() {
    let fixture = Fixture::new();
    let path = fixture.0.join("container.bin");
    let bytes = fixture_bytes(include_str!("../../../tests/fixtures/python-zip64.hex"));
    fs::write(&path, &bytes).unwrap();
    let info = success(cli("info", &path, &["--json"]));
    assert_eq!(info["data"]["format"], "zip64");
    assert_eq!(info["data"]["capabilities"]["provider"], "zip-rs");
    let operations = info["data"]["capabilities"]["operations"]
        .as_array()
        .unwrap();
    assert!(operations.contains(&json!("save_copy")));
    assert!(operations.contains(&json!("replace_archive")));
    assert_eq!(info["data"]["capabilities"]["multi_disk"], true);
    assert_eq!(info["data"]["classic_zip_delete_copy"], false);
    let listing = success(cli("list", &path, &["--json"]));
    assert_eq!(
        listing["data"]["capabilities"],
        info["data"]["capabilities"]
    );
    let preview = success(cli("preview", &path, &["--json", "--entry", "0"]));
    assert_eq!(preview["data"]["preview"]["text"], "Hello from ZIP64.\n");
    let destination = fixture.0.join("extracted");
    let extracted = success(extract(&path, &destination, &[]));
    assert_eq!(extracted["data"]["report"]["crc32_verified"], true);
    assert_eq!(
        fs::read(destination.join("hello.txt")).unwrap(),
        b"Hello from ZIP64.\n"
    );
    let copy = fixture.0.join("copy.zip");
    let output = copy.to_str().unwrap();
    let failed = archive_failure(cli(
        "rename",
        &path,
        &[
            "--json",
            "--entry",
            "0",
            "--name",
            "other.txt",
            "--output",
            output,
            "--max-entry-bytes",
            "2",
        ],
    ));
    assert_eq!(failed["data"]["error"]["kind"], "limit_exceeded");
    assert!(!copy.exists());
    let saved = success(cli(
        "rename",
        &path,
        &[
            "--json",
            "--entry",
            "0",
            "--name",
            "other.txt",
            "--output",
            output,
            "--max-entry-bytes",
            "19",
        ],
    ));
    assert_eq!(saved["data"]["retained_crc32_verified"], true);
    let saved_preview = success(cli("preview", &copy, &["--json", "--entry", "0"]));
    assert_eq!(
        saved_preview["data"]["preview"]["text"],
        "Hello from ZIP64.\n"
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn delete_writes_a_new_archive_without_changing_the_original() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = fs::read(&source).unwrap();
    let output = fixture.0.join("edited.zip");
    let args = [
        "--json",
        "--entry",
        "0",
        "--output",
        output.to_str().unwrap(),
    ];
    let deleted = success(cli("delete", &source, &args));
    assert_eq!(deleted["kind"], "delete");
    assert_eq!(deleted["data"]["entries_removed"], 1);
    let listed = success(cli("list", &output, &["--json"]));
    let entries = listed["data"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["name"]["display"], "folder/Привет.txt");
    let preview = success(cli("preview", &output, &["--entry", "0", "--json"]));
    assert_eq!(preview["data"]["preview"]["text"], "Привет из ZIP.\n");
    let saved = fs::read(&output).unwrap();
    let failed = archive_failure(cli("delete", &source, &args));
    assert_eq!(failed["data"]["error"]["kind"], "destination_exists");
    assert_eq!(failed["data"]["outcome"], "unchanged");
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read(&output).unwrap(), saved);
}

#[test]
fn a_zip_save_reports_verification_of_the_retained_data() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let text_output = fixture.0.join("text-report.zip");
    let text = cli(
        "delete",
        &source,
        &["--entry", "0", "--output", text_output.to_str().unwrap()],
    );
    assert!(text.status.success(), "{:?}", text.stderr);
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("Retained data verified."), "{text}");
    assert!(!text.contains("CRC32"), "{text}");
}

#[test]
fn explicit_overwrite_and_in_place_saves_replace_only_the_named_archive() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = fs::read(&source).unwrap();
    let existing = fixture.0.join("existing.zip");
    fs::write(&existing, b"older file").unwrap();
    let target = existing.to_str().unwrap();

    let replaced = success(cli(
        "delete",
        &source,
        &["--json", "--entry", "0", "--output", target, "--overwrite"],
    ));
    assert_eq!(replaced["data"]["publication"], "replace_existing");
    assert_eq!(replaced["data"]["post_commit_warnings"], json!([]));
    let listed = success(cli("list", &existing, &["--json"]));
    assert_eq!(listed["data"]["entries"].as_array().unwrap().len(), 1);
    assert_eq!(fs::read(&source).unwrap(), original);

    let renamed = success(cli(
        "rename",
        &source,
        &[
            "--json",
            "--entry",
            "1",
            "--name",
            "Renamed.txt",
            "--in-place",
        ],
    ));
    assert_eq!(renamed["data"]["publication"], "replace_source");
    let listed = success(cli("list", &source, &["--json"]));
    let entries = listed["data"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1]["name"]["display"], "folder/Renamed.txt");
    let preview = success(cli("preview", &source, &["--entry", "1", "--json"]));
    assert_eq!(preview["data"]["preview"]["text"], "Привет из ZIP.\n");
    // Only the source and the explicitly replaced file exist; nothing staged remains.
    let mut names: Vec<_> = fs::read_dir(&fixture.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["existing.zip", "sample.zip"]);
}

#[test]
fn replacing_saves_report_unchanged_outcomes_and_reject_ambiguous_targets() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = fs::read(&source).unwrap();
    // --overwrite creates a name that does not exist yet.
    let created = fixture.0.join("created.zip");
    let report = success(cli(
        "delete",
        &source,
        &[
            "--json",
            "--entry",
            "0",
            "--output",
            created.to_str().unwrap(),
            "--overwrite",
        ],
    ));
    assert_eq!(report["data"]["publication"], "new_file");
    assert!(created.is_file());
    let missing = fixture.0.join("missing.zip");
    let missing = missing.to_str().unwrap();

    let read_only = fixture.0.join("read-only.zip");
    fs::write(&read_only, b"keep me").unwrap();
    let mut permissions = fs::metadata(&read_only).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&read_only, permissions).unwrap();
    let failure = archive_failure(cli(
        "delete",
        &source,
        &[
            "--json",
            "--entry",
            "0",
            "--output",
            read_only.to_str().unwrap(),
            "--overwrite",
        ],
    ));
    assert_eq!(failure["data"]["error"]["kind"], "destination_not_writable");
    assert_eq!(failure["data"]["outcome"], "unchanged");
    assert_eq!(fs::read(&read_only).unwrap(), b"keep me");

    for (operation, args, message) in [
        (
            "delete",
            vec!["--entry", "0", "--in-place", "--output", missing],
            "'--in-place' cannot be combined with '--output'",
        ),
        (
            "delete",
            vec!["--entry", "0", "--overwrite"],
            "'--overwrite' is about the file of '--output', which is missing",
        ),
        (
            "list",
            vec!["--in-place"],
            "unknown option '--in-place' for 'list'",
        ),
        ("delete", vec!["--entry", "0"], "or '--in-place'"),
        (
            "names convert",
            vec!["--dry-run", "--in-place", "--output", missing],
            "'--in-place' cannot be combined with '--output'",
        ),
    ] {
        let output = cli(operation, &source, &args);
        assert_eq!(output.status.code(), Some(2), "{operation} {args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(message), "{stderr}");
    }
    assert_eq!(fs::read(&source).unwrap(), original);
    let mut permissions = fs::metadata(&read_only).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)] // Test cleanup only.
    permissions.set_readonly(false);
    fs::set_permissions(&read_only, permissions).unwrap();
}

#[test]
fn rename_changes_a_folder_prefix_and_preserves_each_payload_and_the_source() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = fs::read(&source).unwrap();
    let output = fixture.0.join("renamed.zip");
    let changed = success(cli(
        "rename",
        &source,
        &[
            "--json",
            "--folder",
            "folder",
            "--name",
            "Папка",
            "--output",
            output.to_str().unwrap(),
        ],
    ));
    assert_eq!(changed["kind"], "rename");
    assert_eq!(changed["data"]["entries_renamed"], 1);
    let listed = success(cli("list", &output, &["--json"]));
    assert_eq!(listed["data"]["entries"][0]["name"]["display"], "hello.txt");
    assert_eq!(
        listed["data"]["entries"][1]["name"]["display"],
        "Папка/Привет.txt"
    );
    let preview = success(cli("preview", &output, &["--entry", "1", "--json"]));
    assert_eq!(preview["data"]["preview"]["text"], "Привет из ZIP.\n");
    assert_eq!(fs::read(source).unwrap(), original);
}

#[test]
fn comment_replaces_and_removes_the_archive_comment_in_new_copies() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = fs::read(&source).unwrap();
    let commented = fixture.0.join("commented.zip");
    let changed = success(cli(
        "comment",
        &source,
        &[
            "--json",
            "--text",
            "Архив\nsecond line",
            "--output",
            commented.to_str().unwrap(),
        ],
    ));
    assert_eq!(changed["kind"], "comment");
    assert_eq!(changed["data"]["archive_comment_changed"], true);
    let info = success(cli("info", &commented, &["--json"]));
    let comment = &info["data"]["properties"]["comment"];
    assert_eq!(comment["text"], "Архив\nsecond line");
    assert_eq!(comment["encoding"], "utf-8");
    assert!(
        info["data"]["capabilities"]["operations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|operation| operation == "edit_comment")
    );

    // A file supplies multi-line text; --clear removes the comment again.
    let text_file = fixture.0.join("comment.txt");
    fs::write(&text_file, "from a file\n").unwrap();
    let from_file = fixture.0.join("from-file.zip");
    let output = cli(
        "comment",
        &commented,
        &[
            "--text-file",
            text_file.to_str().unwrap(),
            "--output",
            from_file.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("(archive comment replaced)"));
    let cleared = fixture.0.join("cleared.zip");
    let output = cli(
        "comment",
        &from_file,
        &["--clear", "--output", cleared.to_str().unwrap()],
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("(archive comment removed)"));
    let info = success(cli("info", &cleared, &["--json"]));
    assert_eq!(info["data"]["comment_hex"], "");
    let listed = success(cli("list", &cleared, &["--json"]));
    assert_eq!(listed["data"]["entries"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn comment_rejects_missing_conflicting_or_invalid_text_before_writing() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let output = fixture.0.join("never.zip");
    let output_path = output.to_str().unwrap();
    let not_utf8 = fixture.0.join("latin1.txt");
    fs::write(&not_utf8, b"caf\xe9").unwrap();
    for (args, message) in [
        (
            vec!["--output", output_path],
            "'comment' needs one of '--text'",
        ),
        (
            vec!["--text", "a", "--clear", "--output", output_path],
            "'--text' cannot be combined with '--clear'",
        ),
        (vec!["--text", "a"], "--in-place"),
        (
            vec!["--text", "a", "--entry", "0", "--output", output_path],
            "unknown option '--entry' for 'comment'",
        ),
        (
            vec![
                "--text-file",
                not_utf8.to_str().unwrap(),
                "--output",
                output_path,
            ],
            "--text-file must contain UTF-8 text",
        ),
        (
            vec!["--text", "end PK\u{5}\u{6}", "--output", output_path],
            "end-record signature",
        ),
    ] {
        let result = cli("comment", &source, &args);
        assert_ne!(result.status.code(), Some(0), "{args:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "{args:?}: {stderr}");
        assert!(!output.exists());
    }
    let result = cli("list", &source, &["--clear"]);
    assert_eq!(result.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("unknown option '--clear' for 'list'")
    );
    // The file is read only after the arguments are valid.
    let missing = fixture.0.join("missing.txt");
    let result = cli("list", &source, &["--text-file", missing.to_str().unwrap()]);
    assert_eq!(result.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("unknown option '--text-file' for 'list'")
    );
}

#[test]
fn per_entry_choices_bind_metadata_across_processes_and_reject_stale_revisions() {
    let fixture = Fixture::new();
    let listing = success(cli("list", &fixture.path(), &["--json"]));
    let revision = listing["data"]["metadata_revision"].as_str().unwrap();
    assert_eq!(revision.len(), 64);
    let decoded = success(cli(
        "list",
        &fixture.path(),
        &[
            "--json",
            "--metadata-revision",
            revision,
            "--entry-encoding",
            "1=cp866",
        ],
    ));
    assert_eq!(
        decoded["data"]["entries"][1]["name"]["display"],
        "folder/Привет.txt"
    );
    let recovered = success(cli(
        "list",
        &fixture.path(),
        &[
            "--json",
            "--metadata-revision",
            revision,
            "--recover-entry",
            "1=cp866",
        ],
    ));
    assert_eq!(
        recovered["data"]["entries"][1]["name"]["provenance"],
        "recovery"
    );
    assert_ne!(
        recovered["data"]["entries"][1]["name"]["display"],
        "folder/Привет.txt"
    );
    assert_eq!(
        recovered["data"]["entries"][1]["raw_name_hex"],
        listing["data"]["entries"][1]["raw_name_hex"]
    );
    let mut bytes = fs::read(fixture.path()).unwrap();
    *bytes.last_mut().unwrap() ^= 1; // Change only the EOCD comment.
    fs::write(fixture.path(), bytes).unwrap();
    let rejected = cli(
        "preview",
        &fixture.path(),
        &["--json", "--entry", "0", "--metadata-revision", revision],
    );
    assert_eq!(rejected.status.code(), Some(4));
    assert!(rejected.stdout.is_empty());
    let error: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(error["data"]["error"]["kind"], "source_changed");
}

#[test]
fn local_and_central_name_candidates_are_inspectable_and_explicitly_selectable() {
    let fixture = Fixture::name_evidence();
    let before = fs::read(fixture.path()).unwrap();
    let listing = success(cli("list", &fixture.path(), &["--json"]));
    let entry = &listing["data"]["entries"][0];
    assert_eq!(entry["name"]["state"], "conflict");
    assert_eq!(entry["raw_name_hex"], entry["raw_local_name_hex"]);
    assert_ne!(entry["raw_extra_hex"], entry["raw_local_extra_hex"]);
    let candidates = entry["name"]["candidates"].as_array().unwrap();
    for (id, display) in [
        ("central-unicode:0", "Central name.txt"),
        ("local-unicode:0", "Local name.txt"),
    ] {
        assert!(
            candidates
                .iter()
                .any(|candidate| candidate["id"] == id && candidate["display"] == display)
        );
    }
    let unresolved = fixture.0.join("unresolved");
    let failure = archive_failure(extract(&fixture.path(), &unresolved, &["--names", "stop"]));
    assert_eq!(
        failure["data"]["error"]["kind"],
        "filename_encoding_required"
    );
    assert!(!unresolved.exists());
    // Otherwise the file gets the name that the list shows, and the report
    // says that there is another one.
    let extracted = success(extract(&fixture.path(), &unresolved, &[]));
    let guessed = &extracted["data"]["report"]["guessed_names"];
    assert_eq!(guessed.as_array().unwrap().len(), 1, "{extracted}");
    assert_eq!(guessed[0]["two_names"], true);
    let shown = entry["name"]["display"].as_str().unwrap();
    assert_eq!(guessed[0]["path"], shown);
    assert_eq!(
        fs::read(unresolved.join(shown)).unwrap(),
        b"Filename evidence stays tied to this entry.\n"
    );
    let revision = listing["data"]["metadata_revision"].as_str().unwrap();
    let args = [
        "--metadata-revision",
        revision,
        "--entry-name",
        "0=local-unicode:0",
    ];
    let selected = success(cli(
        "list",
        &fixture.path(),
        &[
            "--json",
            "--metadata-revision",
            revision,
            "--entry-name",
            "0=local-unicode:0",
        ],
    ));
    let name = &selected["data"]["entries"][0]["name"];
    assert_eq!(name["state"], "resolved");
    assert_eq!(name["display"], "Local name.txt");
    assert_eq!(name["selected_candidate"], "local-unicode:0");
    assert_ne!(name["provenance"], "recovery");
    let destination = fixture.0.join("selected");
    success(extract(&fixture.path(), &destination, &args));
    assert_eq!(
        fs::read(destination.join("Local name.txt")).unwrap(),
        b"Filename evidence stays tied to this entry.\n"
    );
    assert!(!destination.join("Central name.txt").exists());
    assert!(!destination.join("legacy.txt").exists());
    let recovered = success(cli(
        "list",
        &fixture.path(),
        &[
            "--json",
            "--metadata-revision",
            revision,
            "--recover-entry",
            "0=utf-8",
        ],
    ));
    let name = &recovered["data"]["entries"][0]["name"];
    assert_eq!(name["display"], "legacy.txt");
    assert_eq!(name["provenance"], "recovery");
    assert!(name["selected_candidate"].is_null());
    assert_eq!(fs::read(fixture.path()).unwrap(), before);
}

#[test]
fn candidate_selection_requires_revision_and_rejects_ambiguous_override_syntax() {
    let fixture = Fixture::name_evidence();
    let listing = success(cli("list", &fixture.path(), &["--json"]));
    let revision = listing["data"]["metadata_revision"].as_str().unwrap();
    for args in [
        vec!["--entry-name", "0=local-unicode:0"],
        vec![
            "--metadata-revision",
            revision,
            "--entry-name",
            "wrong=local-unicode:0",
        ],
        vec!["--metadata-revision", revision, "--entry-name", "0=unknown"],
        vec![
            "--metadata-revision",
            revision,
            "--entry-name",
            "0=local-unicode:0",
            "--entry-name",
            "0=central-unicode:0",
        ],
        vec![
            "--metadata-revision",
            revision,
            "--entry-name",
            "0=local-unicode:0",
            "--entry-encoding",
            "0=utf-8",
        ],
        vec![
            "--metadata-revision",
            revision,
            "--recover-entry",
            "0=utf-8",
            "--entry-name",
            "0=local-unicode:0",
        ],
    ] {
        let output = cli("list", &fixture.path(), &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn changing_only_local_name_evidence_invalidates_cross_process_selection() {
    let fixture = Fixture::name_evidence();
    let listing = success(cli("list", &fixture.path(), &["--json"]));
    let revision = listing["data"]["metadata_revision"].as_str().unwrap();
    let mut bytes = fs::read(fixture.path()).unwrap();
    let position = bytes
        .windows(b"Local name.txt".len())
        .position(|name| name == b"Local name.txt")
        .unwrap();
    bytes[position] = b'F';
    fs::write(fixture.path(), bytes).unwrap();
    let failure = archive_failure(cli(
        "list",
        &fixture.path(),
        &[
            "--json",
            "--metadata-revision",
            revision,
            "--entry-name",
            "0=local-unicode:0",
        ],
    ));
    assert_eq!(failure["data"]["error"]["kind"], "source_changed");
}

#[test]
fn archive_errors_and_usage_are_noninteractive_and_never_report_partial_success() {
    let fixture = Fixture::new();
    for args in [
        vec!["--entry-encoding", "0=cp866"],
        vec!["--filename-encoding-mode", "force"],
        vec!["--filename-encoding", "iso-8859-1"],
        vec!["--metadata-revision", "not-a-revision"],
        vec!["--json", "--json"],
        vec!["--max-bytes", "1"],
    ] {
        let invalid = cli("list", &fixture.path(), &args);
        assert_eq!(invalid.status.code(), Some(2), "{args:?}");
        assert!(invalid.stdout.is_empty());
    }
    let limited = cli(
        "preview",
        &fixture.path(),
        &["--json", "--entry", "1", "--max-bytes", "4"],
    );
    assert_eq!(limited.status.code(), Some(4));
    assert!(limited.stdout.is_empty());
    let error: Value = serde_json::from_slice(&limited.stderr).unwrap();
    assert_eq!(error["data"]["error"]["kind"], "limit_exceeded");
    fs::write(fixture.path(), b"not a ZIP archive").unwrap();
    // A file that is not an archive has its own code (#150).
    let broken = cli("list", &fixture.path(), &["--json"]);
    assert_eq!(broken.status.code(), Some(6));
    assert!(broken.stdout.is_empty());
    let error: Value = serde_json::from_slice(&broken.stderr).unwrap();
    assert_eq!(error["kind"], "error");
    assert_eq!(error["data"]["exit_code"], json!(6));
    assert_eq!(error["data"]["open_failure"]["kind"], "not_archive");
}

#[test]
fn native_archive_paths_are_reopened_without_lossy_conversion() {
    let names = [
        PathBuf::from("архив 資料 𐐷.zip"),
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::ffi::OsStringExt;
            PathBuf::from(std::ffi::OsString::from_vec(b"archive-\xff.zip".to_vec()))
        },
    ];
    for name in names {
        let fixture = Fixture::new();
        let path = fixture.0.join(name);
        fs::rename(fixture.path(), &path).expect("rename archive to native test path");
        let preview = success(cli("preview", &path, &["--json", "--entry", "0"]));
        assert_eq!(preview["data"]["preview"]["text"], "Hello from ArcForge.\n");
    }
}

#[test]
fn extraction_streams_all_or_selected_independent_entries_and_preserves_source() {
    let fixture = Fixture::new();
    let original = fs::read(fixture.path()).unwrap();
    for (name, args, expected_ids) in [
        ("all", vec![], json!([0, 1])),
        ("selected", vec!["--entry", "1"], json!([1])),
        (
            "repeated",
            vec!["--entry", "1", "--entry", "0"],
            json!([0, 1]),
        ),
    ] {
        let destination = fixture.0.join(name);
        let result = success(extract(&fixture.path(), &destination, &args));
        assert_eq!(result["kind"], "extract");
        let report = &result["data"]["report"];
        assert_eq!(report["status"], "completed");
        assert_eq!(report["destination_created"], true);
        assert_eq!(report["completed_entries"], expected_ids);
        assert!(report["incomplete"].is_null());
        assert!(report["error"].is_null());
        assert_eq!(
            fs::read(destination.join("folder/Привет.txt")).unwrap(),
            "Привет из ZIP.\n".as_bytes()
        );
        if name == "selected" {
            assert!(!destination.join("hello.txt").exists());
            assert_eq!(report["files_written"], 1);
        } else {
            assert_eq!(
                fs::read(destination.join("hello.txt")).unwrap(),
                b"Hello from ArcForge.\n"
            );
            assert_eq!(report["files_written"], 2);
        }
    }
    assert_eq!(fs::read(fixture.path()).unwrap(), original);
}

#[test]
fn extraction_rejects_existing_destination_and_invalid_options_before_writing() {
    let fixture = Fixture::new();
    let destination = fixture.0.join("existing");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("sentinel"), b"unchanged").unwrap();
    let failure = archive_failure(extract(&fixture.path(), &destination, &[]));
    assert_eq!(failure["data"]["error"]["kind"], "destination_exists");
    assert_eq!(
        fs::read(destination.join("sentinel")).unwrap(),
        b"unchanged"
    );
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
    for args in [
        vec![],
        vec!["--output", ""],
        vec!["--output", "unused", "--max-bytes", "1"],
        vec!["--output", "unused", "--entry", "0", "--entry", "0"],
        vec!["--output", "one", "--output", "two"],
        vec!["--output", "unused", "--entry-encoding", "0=cp866"],
    ] {
        let invalid = cli("extract", &fixture.path(), &args);
        assert_eq!(invalid.status.code(), Some(2), "{args:?}");
        assert!(invalid.stdout.is_empty());
    }
}

#[test]
fn extraction_requires_resolved_names_and_current_revision_before_creating_output() {
    let fixture = Fixture::new();
    let mut bytes = fs::read(fixture.path()).unwrap();
    let offsets: Vec<_> = bytes
        .windows(b"hello.txt".len())
        .enumerate()
        .filter_map(|(offset, name)| (name == b"hello.txt").then_some(offset))
        .collect();
    assert_eq!(offsets.len(), 2); // Independent local and central filename bytes.
    for offset in offsets {
        bytes[offset] = 0xe9;
    }
    fs::write(fixture.path(), &bytes).unwrap();
    let listing = success(cli("list", &fixture.path(), &["--json"]));
    let revision = listing["data"]["metadata_revision"].as_str().unwrap();
    let destination = fixture.0.join("unresolved");
    let failure = archive_failure(extract(&fixture.path(), &destination, &["--names", "stop"]));
    assert_eq!(
        failure["data"]["error"]["kind"],
        "filename_encoding_required"
    );
    assert!(!destination.exists());

    let destination = fixture.0.join("resolved");
    let args = [
        "--metadata-revision",
        revision,
        "--entry-encoding",
        "0=windows-1252",
        "--entry",
        "0",
    ];
    let result = success(extract(&fixture.path(), &destination, &args));
    assert_eq!(result["data"]["report"]["completed_entries"], json!([0]));
    assert_eq!(
        fs::read(destination.join("éello.txt")).unwrap(),
        b"Hello from ArcForge.\n"
    );
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(fixture.path(), &bytes).unwrap();
    let stale_destination = fixture.0.join("stale");
    let failure = archive_failure(extract(&fixture.path(), &stale_destination, &args));
    assert_eq!(failure["data"]["error"]["kind"], "source_changed");
    assert!(!stale_destination.exists());
}

#[test]
fn a_file_with_a_wrong_crc_is_left_out_and_the_exit_code_says_so() {
    let fixture = Fixture::new();
    let mut bytes = fs::read(fixture.path()).unwrap();
    let offset = bytes
        .windows(b"Hello from ArcForge.\n".len())
        .position(|data| data == b"Hello from ArcForge.\n")
        .unwrap();
    bytes[offset] ^= 1;
    fs::write(fixture.path(), &bytes).unwrap();
    let destination = fixture.0.join("retained");
    let report = left_out(extract(&fixture.path(), &destination, &[]));
    assert_eq!(report["status"], "completed");
    assert_eq!(report["destination_created"], true);
    assert_eq!(
        report["skipped"],
        json!([{"entry_id": 0, "path": "hello.txt", "reason": "damaged"}])
    );
    assert!(report["incomplete"].is_null() && report["error"].is_null());
    assert_eq!(report["files_written"], 1);
    let written = fs::read(destination.join("folder").join("Привет.txt")).unwrap();
    assert_eq!(report["bytes_written"], written.len());
    assert!(!destination.join("hello.txt").exists());
    assert_eq!(fs::read(fixture.path()).unwrap(), bytes);
}

#[test]
fn extraction_output_paths_preserve_native_unicode_and_supported_native_bytes() {
    let names = [
        PathBuf::from("результат 資料 𐐷"),
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::ffi::OsStringExt;
            PathBuf::from(std::ffi::OsString::from_vec(b"output-\xff".to_vec()))
        },
    ];
    for name in names {
        let fixture = Fixture::new();
        let destination = fixture.0.join(name);
        let report = success(extract(&fixture.path(), &destination, &["--entry", "0"]));
        assert_eq!(report["data"]["report"]["status"], "completed");
        assert_eq!(
            fs::read(destination.join("hello.txt")).unwrap(),
            b"Hello from ArcForge.\n"
        );
    }
}
#[test]
fn explicit_listing_export_preserves_record_identity_and_refuses_overwrite() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let bytes = fs::read(&source).unwrap();
    let destination = fixture.0.join("listing.csv");
    let info = success(cli("info", &source, &["--entry", "1", "--json"]));
    use arcforge_core::archive::{
        ArchiveLimits, CancellationToken, FilenamePolicy, archive_properties, entry_properties,
        open_archive,
    };
    let cancel = CancellationToken::new();
    let snapshot = open_archive(
        &source,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &cancel,
    )
    .unwrap();
    let mut properties = archive_properties(
        &snapshot,
        &std::collections::BTreeSet::new(),
        &std::collections::BTreeSet::from([1]),
        &cancel,
    )
    .unwrap();
    // Snapshot IDs identify one opening, so use the CLI's independently opened ID.
    properties.snapshot_id = info["data"]["snapshot_id"].as_str().unwrap().into();
    assert_eq!(
        info["data"]["properties"],
        serde_json::to_value(properties).unwrap()
    );
    assert_eq!(
        info["data"]["entry_properties"],
        serde_json::to_value([entry_properties(&snapshot, &snapshot.entries[1])]).unwrap()
    );
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["export", "listing"])
        .arg(&source)
        .args(["--entry", "1", "--format", "csv", "--output"])
        .arg(&destination)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["data"]["records"], 1);
    assert_eq!(result["data"]["scope"], "selection");
    let exported = fs::read(&destination).unwrap();
    assert!(String::from_utf8_lossy(&exported).contains("\"entry\""));
    let second = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["export", "listing"])
        .arg(&source)
        .arg("--output")
        .arg(&destination)
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(4));
    assert_eq!(fs::read(&destination).unwrap(), exported);
    assert_eq!(fs::read(&source).unwrap(), bytes);
}

#[test]
fn move_places_files_and_folders_in_an_existing_folder() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = fs::read(&source).unwrap();
    let listing = success(cli("list", &source, &["--json"]));
    let first = listing["data"]["entries"][0]["name"]["display"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!first.contains('/'), "{first}");

    let into_folder = fixture.0.join("into-folder.zip");
    let moved = success(cli(
        "move",
        &source,
        &[
            "--json",
            "--entry",
            "0",
            "--to",
            "folder",
            "--output",
            into_folder.to_str().unwrap(),
        ],
    ));
    assert_eq!(moved["kind"], "move");
    assert_eq!(moved["data"]["entries_renamed"], 1);
    let listed = success(cli("list", &into_folder, &["--json"]));
    let names = listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"]["display"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [format!("folder/{first}"), "folder/Привет.txt".into()]
    );

    // The file moves back to the root; / names the root.
    let to_root = fixture.0.join("to-root.zip");
    let output = cli(
        "move",
        &into_folder,
        &[
            "--entry",
            "1",
            "--to",
            "/",
            "--output",
            to_root.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("(1 moved)"));
    let listed = success(cli("list", &to_root, &["--json"]));
    assert_eq!(
        listed["data"]["entries"][1]["name"]["display"],
        "Привет.txt"
    );
    let preview = success(cli("preview", &to_root, &["--entry", "1", "--json"]));
    assert_eq!(preview["data"]["preview"]["text"], "Привет из ZIP.\n");
    assert_eq!(fs::read(&source).unwrap(), original);
}

/// A stored ZIP of empty entries, enough to arrange folders for a move.
fn empty_entries_zip(names: &[&str]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut central = Vec::new();
    for name in names {
        let offset = u32::try_from(bytes.len()).unwrap();
        let name = name.as_bytes();
        let length = u16::try_from(name.len()).unwrap();
        bytes.extend(0x0403_4b50_u32.to_le_bytes());
        for word in [20_u16, 0x800, 0, 0, 0] {
            bytes.extend(word.to_le_bytes());
        }
        for word in [0_u32; 3] {
            bytes.extend(word.to_le_bytes());
        }
        bytes.extend(length.to_le_bytes());
        bytes.extend(0_u16.to_le_bytes());
        bytes.extend(name);
        central.extend(0x0201_4b50_u32.to_le_bytes());
        for word in [0x0314_u16, 20, 0x800, 0, 0, 0] {
            central.extend(word.to_le_bytes());
        }
        for word in [0_u32; 3] {
            central.extend(word.to_le_bytes());
        }
        for word in [length, 0, 0, 0, 0] {
            central.extend(word.to_le_bytes());
        }
        let mode: u32 = if name.ends_with(b"/") {
            0o40755
        } else {
            0o100644
        };
        central.extend((mode << 16).to_le_bytes());
        central.extend(offset.to_le_bytes());
        central.extend(name);
    }
    let start = u32::try_from(bytes.len()).unwrap();
    let count = u16::try_from(names.len()).unwrap();
    bytes.extend(&central);
    bytes.extend(0x0605_4b50_u32.to_le_bytes());
    for word in [0_u16, 0, count, count] {
        bytes.extend(word.to_le_bytes());
    }
    bytes.extend(u32::try_from(central.len()).unwrap().to_le_bytes());
    bytes.extend(start.to_le_bytes());
    bytes.extend(0_u16.to_le_bytes());
    bytes
}

#[test]
fn ordinary_rename_and_copy_can_preview_the_selected_publication_without_writes() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = empty_entries_zip(&["old.txt", "dest/"]);
    fs::write(&source, &original).unwrap();
    let output = fixture.0.join("copy.zip");
    let rename = success(cli(
        "rename",
        &source,
        &[
            "--entry",
            "0",
            "--name",
            "new.txt",
            "--in-place",
            "--dry-run",
            "--json",
        ],
    ));
    assert_eq!(rename["kind"], "rewrite_metadata_preview");
    assert_eq!(rename["data"]["publication"], "replace_source");
    assert_eq!(rename["data"]["file_metadata"]["stage_verified"], false);
    let copy = success(cli(
        "copy",
        &source,
        &[
            "--entry",
            "0",
            "--to",
            "dest",
            "--output",
            output.to_str().unwrap(),
            "--dry-run",
            "--json",
        ],
    ));
    assert_eq!(copy["kind"], "rewrite_metadata_preview");
    assert_eq!(copy["data"]["publication"], "new_file");
    assert!(copy["data"]["entries"].as_array().unwrap().is_empty());
    assert!(!output.exists());
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
}

#[test]
fn ordinary_rewrites_plan_the_existing_destination_without_writing_either_file() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = empty_entries_zip(&["old.txt", "dest/"]);
    fs::write(&source, &original).unwrap();
    let target = fixture.0.join("target.zip");
    let previous = b"previous destination";
    fs::write(&target, previous).unwrap();
    #[cfg(unix)]
    let reviewed_mode = {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o6754)).unwrap();
        fs::metadata(&target).unwrap().permissions().mode() & 0o7777
    };
    let common = [
        "--output",
        target.to_str().unwrap(),
        "--overwrite",
        "--dry-run",
        "--json",
    ];
    for (command, operands) in [
        ("delete", &["--entry", "0"][..]),
        ("move", &["--entry", "0", "--to", "dest"][..]),
        ("mkdir", &[][..]),
        ("comment", &["--text", "new archive comment"][..]),
    ] {
        let args = [common.as_slice(), operands].concat();
        let preview = success(if command == "mkdir" {
            mkdir(&source, "fresh", &args)
        } else {
            cli(command, &source, &args)
        });
        assert_eq!(preview["kind"], "rewrite_metadata_preview", "{command}");
        assert_eq!(preview["data"]["publication"], "replace_existing");
        assert_eq!(preview["data"]["file_metadata"]["stage_verified"], false);
        assert_eq!(
            preview["data"]["file_metadata"]["stage_warnings"],
            json!([])
        );
        #[cfg(unix)]
        assert_eq!(
            preview["data"]["file_metadata"]["mode"],
            json!({"original": reviewed_mode, "output": 0o754})
        );
        if command == "comment" {
            assert_eq!(
                preview["data"]["archive_comment"],
                json!({"original_bytes": 0, "output_bytes": 19})
            );
        }
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(&target).unwrap(), previous);
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
    }
}

#[test]
fn rewrite_approval_rejects_changed_edits_and_replaced_files_then_accepts_a_fresh_review() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = empty_entries_zip(&["old.txt"]);
    fs::write(&source, &original).unwrap();
    let target = fixture.0.join("target.zip");
    let previous = b"previous destination";
    fs::write(&target, previous).unwrap();
    let replacement = fixture.0.join("replacement.zip");
    let common = [
        "--entry",
        "0",
        "--output",
        target.to_str().unwrap(),
        "--overwrite",
        "--json",
    ];
    let review = || {
        let args = [common.as_slice(), &["--name", "new.txt", "--dry-run"]].concat();
        success(cli("rename", &source, &args))["data"]["review_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let write = |name, id: &str| {
        let args = [common.as_slice(), &["--name", name, "--expect-rewrite", id]].concat();
        cli("rename", &source, &args)
    };
    let assert_stale = |out| {
        let result = archive_failure(out);
        assert_eq!(result["data"]["error"]["kind"], "rewrite_review_changed");
        assert_eq!(result["data"]["outcome"], "unchanged");
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(fs::read(&target).unwrap(), previous);
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
    };

    let first = review();
    assert_eq!(first.len(), 64);
    assert_stale(write("alt.txt", &first));
    fs::write(&replacement, previous).unwrap();
    fs::remove_file(&target).unwrap();
    fs::rename(&replacement, &target).unwrap();
    assert_stale(write("new.txt", &first));

    let second = review();
    assert_ne!(first, second);
    fs::write(&replacement, &original).unwrap();
    fs::remove_file(&source).unwrap();
    fs::rename(&replacement, &source).unwrap();
    assert_stale(write("new.txt", &second));

    let fresh = review();
    assert_ne!(fresh, second);
    let saved = success(write("new.txt", &fresh));
    assert_eq!(saved["data"]["entries_renamed"], 1);
    let listed = success(cli("list", &target, &["--json"]));
    assert_eq!(listed["data"]["entries"][0]["name"]["display"], "new.txt");
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
}

#[test]
fn update_dry_run_keeps_the_input_plan_and_reports_the_selected_replacement() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = empty_entries_zip(&["old.txt"]);
    fs::write(&source, &original).unwrap();
    let target = fixture.0.join("target.zip");
    fs::write(&target, b"previous destination").unwrap();
    let disk = fixture.0.join("old.txt");
    fs::write(&disk, b"replacement payload").unwrap();
    let preview = success(update(
        &source,
        &[&disk],
        &[
            "--output",
            target.to_str().unwrap(),
            "--overwrite",
            "--dry-run",
            "--json",
        ],
    ));
    assert_eq!(preview["kind"], "update-plan");
    assert_eq!(preview["data"]["summary"]["replaced"], 1);
    assert_eq!(preview["data"]["plan"]["items"][0]["action"], "replace");
    let rewrite = &preview["data"]["rewrite"];
    assert_eq!(rewrite["publication"], "replace_existing");
    assert_eq!(rewrite["file_metadata"]["stage_verified"], false);
    assert_eq!(rewrite["entries"][0]["output_path"], "old.txt");
    assert!(rewrite["entries"][0]["replacement"].is_object());
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read(&target).unwrap(), b"previous destination");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 3);

    let review_without_target = success(update(&source, &[&disk], &["--dry-run", "--json"]));
    assert!(review_without_target["data"].get("rewrite").is_none());

    let original_modified = fs::metadata(&disk).unwrap().modified().unwrap();
    let new_disk = fixture.0.join("new-disk-file");
    fs::write(&new_disk, b"replacement payload").unwrap();
    fs::File::options()
        .write(true)
        .open(&new_disk)
        .unwrap()
        .set_modified(original_modified)
        .unwrap();
    fs::remove_file(&disk).unwrap();
    fs::rename(new_disk, &disk).unwrap();
    let stale = archive_failure(update(
        &source,
        &[&disk],
        &[
            "--output",
            target.to_str().unwrap(),
            "--overwrite",
            "--expect-rewrite",
            rewrite["review_id"].as_str().unwrap(),
            "--json",
        ],
    ));
    assert_eq!(stale["data"]["error"]["kind"], "rewrite_review_changed");
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read(&target).unwrap(), b"previous destination");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 3);
}

#[test]
fn move_takes_repeated_folders_and_can_replace_the_archive_in_place() {
    let fixture = Fixture::new();
    let source = fixture.path();
    fs::write(
        &source,
        empty_entries_zip(&["a/x.txt", "b/y.txt", "c/", "c/z.txt", "dest/"]),
    )
    .unwrap();
    let moved = success(cli(
        "move",
        &source,
        &[
            "--json",
            "--folder",
            "a",
            "--folder",
            "c/",
            "--to",
            "dest",
            "--in-place",
        ],
    ));
    assert_eq!(moved["kind"], "move");
    assert_eq!(moved["data"]["entries_renamed"], 3);
    assert_eq!(moved["data"]["publication"], "replace_source");
    let listed = success(cli("list", &source, &["--json"]));
    let names = listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"]["display"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "dest/a/x.txt",
            "b/y.txt",
            "dest/c/",
            "dest/c/z.txt",
            "dest/"
        ]
    );
}

#[test]
fn move_rejects_incomplete_or_impossible_requests_before_writing() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let original = fs::read(&source).unwrap();
    let output = fixture.0.join("never.zip");
    let output_path = output.to_str().unwrap();
    for (args, message) in [
        (
            vec!["--entry", "0", "--output", output_path],
            "'move' needs --to <folder>",
        ),
        (
            vec!["--to", "folder", "--output", output_path],
            "at least one '--entry' or '--folder'",
        ),
        (vec!["--entry", "0", "--to", "folder"], "--in-place"),
        (
            vec![
                "--entry",
                "0",
                "--to",
                "folder",
                "--name",
                "x",
                "--output",
                output_path,
            ],
            "unknown option '--name' for 'move'",
        ),
        (
            vec![
                "--folder",
                "folder",
                "--folder",
                "folder",
                "--to",
                "/",
                "--output",
                output_path,
            ],
            "selected more than once",
        ),
    ] {
        let result = cli("move", &source, &args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "{args:?}: {stderr}");
        assert!(!output.exists());
    }
    for (args, detail) in [
        (
            vec![
                "--json",
                "--entry",
                "0",
                "--to",
                "missing",
                "--output",
                output_path,
            ],
            "does not exist",
        ),
        (
            vec![
                "--json",
                "--folder",
                "folder",
                "--to",
                "folder",
                "--output",
                output_path,
            ],
            "into itself",
        ),
        (
            vec![
                "--json",
                "--entry",
                "1",
                "--to",
                "folder",
                "--output",
                output_path,
            ],
            "at least one change",
        ),
    ] {
        let failure = archive_failure(cli("move", &source, &args));
        assert_eq!(failure["data"]["error"]["kind"], "unsupported", "{args:?}");
        assert!(
            failure["data"]["error"]["detail"]
                .as_str()
                .unwrap()
                .contains(detail),
            "{args:?}: {failure}"
        );
        assert!(!output.exists());
    }
    let result = cli(
        "rename",
        &source,
        &["--entry", "0", "--name", "x", "--to", "/", "--in-place"],
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("unknown option '--to' for 'rename'"));
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn new_folder_adds_an_empty_folder_record_or_explains_the_refusal() {
    let fixture = Fixture::new();
    let source = fixture.path();
    fs::write(
        &source,
        empty_entries_zip(&["docs/", "docs/a.txt", "b.txt"]),
    )
    .unwrap();
    let output = fixture.0.join("folders.zip");
    let output_path = output.to_str().unwrap();
    let added = success(mkdir(
        &source,
        "docs/Reports",
        &["--json", "--output", output_path],
    ));
    assert_eq!(added["kind"], "mkdir");
    assert_eq!(added["data"]["folders_created"], 1);
    assert_eq!(added["data"]["entries_retained"], 3);
    let listed = success(cli("list", &output, &["--json"]));
    let last = listed["data"]["entries"]
        .as_array()
        .unwrap()
        .last()
        .unwrap();
    assert_eq!(last["name"]["display"], "docs/Reports/");
    assert_eq!(last["is_directory"], true);

    // A slash at either end changes nothing: the path is inside the archive.
    let text = mkdir(&source, "/Empty/", &["--in-place"]);
    assert_eq!(text.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&text.stdout).contains("(1 folder added)"));

    let original = fs::read(&source).unwrap();
    let never = fixture.0.join("never.zip");
    let never_path = never.to_str().unwrap();
    for (folder, args, message) in [
        ("x", vec![], "--in-place"),
        (
            "x",
            vec!["--to", "docs", "--output", never_path],
            "unknown option '--to' for 'mkdir'",
        ),
        (
            "x",
            vec!["--entry", "0", "--output", never_path],
            "unknown option '--entry' for 'mkdir'",
        ),
        (
            "x",
            vec!["--output", never_path, "--output", never_path],
            "'--output' was given more than once",
        ),
        ("/", vec!["--output", never_path], "has no name in it"),
        ("", vec!["--output", never_path], "has no name in it"),
    ] {
        let result = mkdir(&source, folder, &args);
        assert_eq!(result.status.code(), Some(2), "{folder} {args:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "{folder} {args:?}: {stderr}");
    }
    let result = cli("mkdir", &source, &["--output", never_path]);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("'mkdir' needs <folder>"));
    for (name, detail) in [
        ("DOCS", "already exists"),
        ("B.TXT", "already exists"),
        ("missing/x", "does not exist"),
        ("a:b", "cannot be used"),
    ] {
        let failure = archive_failure(mkdir(&source, name, &["--json", "--output", never_path]));
        assert_eq!(failure["data"]["error"]["kind"], "unsupported", "{name}");
        assert!(
            failure["data"]["error"]["detail"]
                .as_str()
                .unwrap()
                .contains(detail),
            "{name}: {failure}"
        );
    }
    assert!(!never.exists());
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[path = "archive/everyday.rs"]
mod everyday;

#[path = "archive/extract_into.rs"]
mod extract_into;

#[path = "archive/open_failures.rs"]
mod open_failures;

#[path = "archive/contract.rs"]
mod contract;
#[path = "archive/conversion.rs"]
mod conversion;

#[path = "archive/large_open.rs"]
mod large_open;

#[path = "archive/integrity.rs"]
mod integrity;

#[path = "archive/cab.rs"]
mod cab;
#[path = "archive/sevenz.rs"]
mod sevenz;
#[path = "archive/streams.rs"]
mod streams;
#[path = "archive/wim.rs"]
mod wim;

#[path = "archive/rar.rs"]
mod rar;

#[path = "archive/tar.rs"]
mod tar;

#[path = "archive/packages.rs"]
mod packages;

#[path = "archive/mail.rs"]
mod mail;

#[path = "archive/mac_files.rs"]
mod mac_files;

#[path = "archive/stuffit.rs"]
mod stuffit;

#[path = "archive/ace.rs"]
mod ace;

#[path = "archive/arc.rs"]
mod arc;

#[path = "archive/arj_chm.rs"]
mod arj_chm;

#[path = "archive/asar.rs"]
mod asar;
#[path = "archive/engines.rs"]
mod engines;
#[path = "archive/games.rs"]
mod games;
#[path = "archive/installers.rs"]
mod installers;
#[path = "archive/installshield.rs"]
mod installshield;
#[path = "archive/lha.rs"]
mod lha;
#[path = "archive/outlook.rs"]
mod outlook;

#[path = "archive/warnings.rs"]
mod warnings;

#[path = "archive/apple_double.rs"]
mod apple_double;

#[path = "archive/write_limits.rs"]
mod write_limits;

#[path = "archive/volumes.rs"]
mod volumes;

#[path = "archive/layouts.rs"]
mod layouts;
#[path = "archive/left_out.rs"]
mod left_out;
#[cfg(unix)]
#[path = "archive/permissions.rs"]
mod permissions;

#[path = "archive/recovery.rs"]
mod recovery;

#[path = "archive/passwords.rs"]
mod passwords;

#[path = "archive/zip_passwords.rs"]
mod zip_passwords;

#[path = "archive/nested.rs"]
mod nested;

#[path = "archive/post_actions.rs"]
mod post_actions;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "archive/midnight_commander.rs"]
mod midnight_commander;

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "archive/mc_extfs.rs"]
mod mc_extfs;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "archive/mc_installer.rs"]
mod mc_installer;

/// `mkdir ARGS... -- ARCHIVE FOLDER`
fn mkdir(archive: &Path, folder: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("mkdir")
        .args(args)
        .arg("--")
        .arg(archive)
        .arg(folder)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run independent CLI process")
}

/// `update ARGS... -- ARCHIVE PATHS...`
fn update(archive: &Path, paths: &[&Path], args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("update")
        .args(args)
        .arg("--")
        .arg(archive)
        .args(paths)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("run independent CLI process")
}

#[test]
fn update_preview_refuses_the_same_unsupported_zip_flags_as_update() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let mut original = fs::read(&source).unwrap();
    let central = original
        .windows(4)
        .position(|bytes| bytes == b"PK\x01\x02")
        .expect("the fixture's first central directory header");
    // hello.txt is the first entry in both header sequences. Set bit 14.
    original[7] |= 0x40;
    original[central + 9] |= 0x40;
    fs::write(&source, &original).unwrap();
    let input = fixture.0.join("hello.txt");
    fs::write(&input, b"replacement").unwrap();
    let destination = fixture.0.join("updated.zip");
    let output_path = destination.to_str().unwrap();
    let preview = archive_failure(update(&source, &[&input], &["--json", "--dry-run"]));
    let actual = archive_failure(update(
        &source,
        &[&input],
        &["--json", "--output", output_path],
    ));
    let error = &preview["data"]["error"];
    assert_eq!(*error, actual["data"]["error"]);
    assert_eq!(error["kind"], "unsupported");
    assert_eq!(
        error["detail"],
        "entry 0 uses ZIP flags that cannot be saved"
    );
    assert!(!destination.exists());
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn update_plans_then_adds_and_replaces_files_from_disk() {
    let fixture = Fixture::new();
    let source = fixture.path();
    fs::write(&source, empty_entries_zip(&["docs/", "docs/a.txt"])).unwrap();
    let original = fs::read(&source).unwrap();
    let disk = fixture.0.join("disk");
    fs::create_dir(&disk).unwrap();
    fs::write(disk.join("a.txt"), "replacement").unwrap();
    fs::write(disk.join("new.txt"), "new").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(disk.join("new.txt"))
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000))
        .unwrap();
    let paths = [disk.join("a.txt"), disk.join("new.txt")];
    let paths = paths.iter().map(PathBuf::as_path).collect::<Vec<_>>();
    let output = fixture.0.join("updated.zip");

    let plan = success(update(
        &source,
        &paths,
        &["--json", "--to", "docs", "--dry-run"],
    ));
    assert_eq!(plan["kind"], "update-plan");
    assert_eq!(plan["data"]["summary"]["added"], 1);
    assert_eq!(plan["data"]["summary"]["replaced"], 1);
    let policy = &plan["data"]["plan"]["metadata_policy"];
    assert_eq!(policy["operation"], "update");
    assert!(policy["groups"].as_array().unwrap().iter().any(|group| {
        group["scope"] == "replaced_entries"
            && group["rules"]
                .as_array()
                .unwrap()
                .iter()
                .any(|rule| rule["field"] == "extra_fields" && rule["action"] == "drop")
    }));
    assert_eq!(plan["data"]["plan"]["items"][0]["path"], "docs/a.txt");
    assert_eq!(plan["data"]["plan"]["items"][0]["action"], "replace");
    let replacement = &plan["data"]["plan"]["items"][0];
    assert_eq!(
        replacement["replacement_metadata"]["permissions"],
        serde_json::json!({"action": "unix_mode", "mode": replacement["metadata"]["disk_mode"]})
    );
    assert!(
        replacement["replacement_metadata"]["discarded_central_extra_fields"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let addition = &plan["data"]["plan"]["items"][1];
    assert!(addition.get("replacement_metadata").is_none());
    assert_eq!(addition["path"], "docs/new.txt");
    assert_eq!(
        addition["metadata"]["modification_time"],
        serde_json::json!({"action": "utc", "utc_seconds": 1000, "has_dos_date": false})
    );
    let text = update(&source, &paths, &["--to", "docs", "--dry-run"]);
    assert!(text.status.success());
    let text = String::from_utf8_lossy(&text.stdout);
    assert!(text.contains("add      docs/new.txt"), "{text}");
    assert!(text.contains("1970-01-01 00:16:40 UTC only"), "{text}");
    assert!(
        text.lines()
            .any(|row| row.starts_with("replace") && row.contains("Stored mode "))
    );
    assert!(text.contains("1 to add, 1 to replace"), "{text}");
    assert!(text.contains("Metadata for replaced ZIP records"), "{text}");
    assert_eq!(fs::read(&source).unwrap(), original);

    let saved = success(update(
        &source,
        &paths,
        &[
            "--json",
            "--to",
            "/docs",
            "--output",
            output.to_str().unwrap(),
        ],
    ));
    assert_eq!(saved["kind"], "update");
    assert_eq!(saved["data"]["changed"], true);
    assert_eq!(saved["data"]["report"]["files_added"], 1);
    assert_eq!(saved["data"]["report"]["files_replaced"], 1);
    assert_eq!(
        saved["data"]["report"]["metadata_policy"]["operation"],
        "rewrite"
    );
    let listed = success(cli("list", &output, &["--json"]));
    let names = listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"]["display"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(names, ["docs/", "docs/a.txt", "docs/new.txt"]);
    assert_eq!(
        listed["data"]["entries"][2]["modified"],
        "1970-01-01 00:16:40 UTC"
    );
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn update_stops_at_paths_it_cannot_add_unless_told_to_skip_them() {
    let fixture = Fixture::new();
    let source = fixture.path();
    fs::write(&source, empty_entries_zip(&["a.txt"])).unwrap();
    let disk = fixture.0.join("disk");
    fs::create_dir(&disk).unwrap();
    fs::write(disk.join("b.txt"), "b").unwrap();
    let missing = disk.join("missing.txt");
    let present = disk.join("b.txt");
    let paths = [present.as_path(), missing.as_path()];
    let output = fixture.0.join("skipped.zip");
    let output_path = output.to_str().unwrap();

    let stopped = update(&source, &paths, &["--output", output_path]);
    assert_eq!(stopped.status.code(), Some(4));
    let stderr = String::from_utf8_lossy(&stopped.stderr);
    assert!(stderr.contains("missing.txt (does not exist)"), "{stderr}");
    assert!(stderr.contains("nothing was saved"), "{stderr}");
    assert!(!output.exists());
    let stopped = update(&source, &paths, &["--json", "--output", output_path]);
    assert_eq!(stopped.status.code(), Some(4));
    let error: Value = serde_json::from_slice(&stopped.stderr).unwrap();
    assert_eq!(error["data"]["error"]["kind"], "input_problems");
    assert!(!output.exists());

    let saved = incomplete(update(
        &source,
        &paths,
        &["--json", "--skip-problems", "--output", output_path],
    ));
    assert_eq!(saved["data"]["report"]["files_added"], 1);
    assert_eq!(saved["data"]["summary"]["problems"], 1);
}

#[test]
fn update_with_nothing_to_change_writes_no_archive() {
    let fixture = Fixture::new();
    let source = fixture.path();
    fs::write(&source, empty_entries_zip(&["a.txt"])).unwrap();
    let new = fixture.0.join("new.txt");
    fs::write(&new, "new").unwrap();
    let output = fixture.0.join("unchanged.zip");
    let result = update(
        &source,
        &[new.as_path()],
        &["--mode", "freshen", "--output", output.to_str().unwrap()],
    );
    assert!(result.status.success());
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        stdout.starts_with("Nothing to change; no archive was written."),
        "{stdout}"
    );
    assert!(!output.exists());
}

#[test]
fn update_rejects_incomplete_or_conflicting_options() {
    let fixture = Fixture::new();
    let source = fixture.path();
    let file = fixture.0.join("file.txt");
    fs::write(&file, "x").unwrap();
    let never = fixture.0.join("never.zip");
    let never = never.to_str().unwrap();
    for (paths, args, message) in [
        (vec![], vec!["--output", never], "'update' needs <path>..."),
        (vec![file.as_path()], vec![], "or '--in-place'"),
        (
            vec![file.as_path()],
            vec!["--dry-run", "--output", never, "--in-place"],
            "'--output' cannot be combined with '--in-place'",
        ),
        (
            vec![file.as_path()],
            vec!["--mode", "merge", "--dry-run"],
            "'--mode' takes add, update, freshen or sync, not 'merge'",
        ),
        (
            vec![file.as_path()],
            vec!["--entry", "0", "--dry-run"],
            "unknown option '--entry' for 'update'",
        ),
    ] {
        let result = update(&source, &paths, &args);
        assert_eq!(result.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(message), "{args:?}: {stderr}");
    }
    let result = cli(
        "move",
        &source,
        &["--entry", "0", "--to", "/", "--mode", "add", "--in-place"],
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("unknown option '--mode' for 'move'"));
    assert!(!Path::new(never).exists());
}

#[test]
fn copy_duplicates_entries_and_folders_and_names_copies_like_the_file_manager() {
    let fixture = Fixture::new();
    let source = fixture.path();
    fs::write(
        &source,
        empty_entries_zip(&["docs/", "docs/a.txt", "other/"]),
    )
    .unwrap();
    let original = fs::read(&source).unwrap();
    let output = fixture.0.join("copied.zip");
    let copied = success(cli(
        "copy",
        &source,
        &[
            "--json",
            "--entry",
            "1",
            "--folder",
            "docs",
            "--to",
            "other",
            "--output",
            output.to_str().unwrap(),
        ],
    ));
    assert_eq!(copied["kind"], "copy");
    // The file inside the copied folder is copied with it.
    assert_eq!(copied["data"]["copies"], serde_json::json!(["other/docs/"]));
    assert_eq!(copied["data"]["report"]["entries_copied"], 2);
    assert_eq!(fs::read(&source).unwrap(), original);

    let same = fixture.0.join("same.zip");
    let result = cli(
        "copy",
        &source,
        &[
            "--entry",
            "1",
            "--to",
            "docs",
            "--output",
            same.to_str().unwrap(),
        ],
    );
    assert!(result.status.success());
    let text = String::from_utf8_lossy(&result.stdout);
    let expected = arcforge_core::archive::copy_name("a.txt", 1, false);
    assert!(text.contains(&format!("Copy: docs/{expected}")), "{text}");
    let listed = success(cli("list", &same, &["--json"]));
    let names = listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"]["display"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        ["docs/", "docs/a.txt", "other/", &format!("docs/{expected}")]
    );

    let result = cli(
        "copy",
        &source,
        &["--entry", "1", "--output", same.to_str().unwrap()],
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("'copy' needs --to <folder>"));
}

#[test]
fn portable_cleanup_previews_and_removes_verified_sidecars_only() {
    let fixture = Fixture::new();
    let folder = fixture.0.join("Input");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("notes.txt"), b"document").unwrap();
    fs::write(folder.join(".DS_Store"), b"a user file").unwrap();
    let mut apple_double = vec![0; 26];
    apple_double[..4].copy_from_slice(&0x0005_1607_u32.to_be_bytes());
    apple_double[4..8].copy_from_slice(&0x0002_0000_u32.to_be_bytes());
    apple_double[24..26].copy_from_slice(&1_u16.to_be_bytes());
    for value in [2_u32, 38, 4] {
        apple_double.extend_from_slice(&value.to_be_bytes());
    }
    apple_double.extend_from_slice(b"fork");
    fs::write(folder.join("._notes.txt"), &apple_double).unwrap();
    fs::write(folder.join("._standalone.txt"), &apple_double).unwrap();
    let source = fixture.0.join("source.zip");
    let output = fixture.0.join("clean.zip");
    success(create(&source, &folder, &["--json"]));
    let original = fs::read(&source).unwrap();
    let preview = success(cli("cleanup", &source, &["--dry-run", "--json"]));
    assert_eq!(preview["kind"], "cleanup-plan");
    let plan = &preview["data"];
    assert_eq!(plan["removals"].as_array().unwrap().len(), 1);
    assert_eq!(plan["removals"][0]["path"], "Input/._notes.txt");
    assert_eq!(plan["retained_candidates"].as_array().unwrap().len(), 2);
    assert!(!output.exists());
    let targeted = success(cli(
        "cleanup",
        &source,
        &["--dry-run", "--output", output.to_str().unwrap(), "--json"],
    ));
    assert_eq!(targeted["data"]["id"], plan["id"]);
    assert_eq!(targeted["data"]["removals"], plan["removals"]);
    assert_eq!(targeted["data"]["rewrite"]["publication"], "new_file");
    assert_eq!(
        targeted["data"]["rewrite"]["file_metadata"]["stage_verified"],
        false
    );
    assert!(!output.exists());
    assert_eq!(fs::read(&source).unwrap(), original);
    let wrong = "0".repeat(64);
    let stale = archive_failure(cli(
        "cleanup",
        &source,
        &[
            "--output",
            output.to_str().unwrap(),
            "--expect-plan",
            &wrong,
            "--json",
        ],
    ));
    assert_eq!(stale["data"]["error"]["kind"], "unsupported");
    assert!(!output.exists());
    let args = [
        "--output",
        output.to_str().unwrap(),
        "--expect-plan",
        plan["id"].as_str().unwrap(),
        "--expect-rewrite",
        targeted["data"]["rewrite"]["review_id"].as_str().unwrap(),
        "--json",
    ];
    success(cli("cleanup", &source, &args));
    let listed = success(cli("list", &output, &["--json"]));
    let paths: Vec<_> = listed["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"]["display"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            "Input/",
            "Input/.DS_Store",
            "Input/._standalone.txt",
            "Input/notes.txt"
        ]
    );
    assert_eq!(fs::read(&source).unwrap(), original);
}

#[test]
fn create_separate_names_duplicate_inputs_and_leaves_sources_in_place() {
    let fixture = Fixture::new();
    let first = fixture.0.join("first");
    let second = fixture.0.join("second");
    let output = fixture.0.join("outputs");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    fs::create_dir(&output).unwrap();
    let one = first.join("notes.txt");
    let two = second.join("notes.txt");
    fs::write(&one, b"first").unwrap();
    fs::write(&two, b"second").unwrap();
    let run = |preview| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_afc"));
        command
            .args(["create", "--json", "--format", "zip", "--each"])
            .arg(&output);
        if preview {
            command.arg("--dry-run");
        }
        command.arg("--").arg(&two).arg(&one).output().unwrap()
    };
    let preview = success(run(true));
    assert_eq!(preview["kind"], "create-batch-plan");
    assert_eq!(
        preview["data"]["plan"]["archives"][0]["filename"],
        "notes.txt.zip"
    );
    assert_eq!(
        preview["data"]["plan"]["archives"][1]["filename"],
        "notes.txt (2).zip"
    );
    assert!(fs::read_dir(&output).unwrap().next().is_none());
    let created = success(run(false));
    assert_eq!(created["kind"], "create-batch");
    assert_eq!(created["data"]["archives"].as_array().unwrap().len(), 2);
    for (name, expected) in [("notes.txt.zip", "first"), ("notes.txt (2).zip", "second")] {
        let entry = success(cli("list", &output.join(name), &["--json"]));
        assert_eq!(entry["data"]["entries"].as_array().unwrap().len(), 1);
        assert_eq!(entry["data"]["entries"][0]["name"]["display"], "notes.txt");
        let preview = success(cli(
            "preview",
            &output.join(name),
            &["--entry", "0", "--json"],
        ));
        assert_eq!(preview["data"]["preview"]["text"], expected);
    }
    assert_eq!(fs::read(one).unwrap(), b"first");
    assert_eq!(fs::read(two).unwrap(), b"second");
}

#[test]
fn create_previews_then_writes_a_selected_native_folder() {
    let fixture = Fixture::new();
    let inputs = fixture.0.join("-inputs");
    fs::create_dir(&inputs).unwrap();
    fs::create_dir(inputs.join("empty")).unwrap();
    fs::write(inputs.join("café.txt"), b"native input").unwrap();
    let output = fixture.0.join("created.zip");
    let options = ["--json", "--compression", "stored"];

    let planned = success(create(
        &output,
        &inputs,
        &[&options[..], &["--dry-run"]].concat(),
    ));
    assert_eq!(planned["kind"], "create-plan");
    assert_eq!(planned["data"]["summary"]["added"], 3);
    let policy = &planned["data"]["plan"]["metadata_policy"];
    assert_eq!(policy["operation"], "create");
    assert!(
        policy["groups"][0]["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(
                |rule| rule["field"] == "extended_attributes_and_resource_forks"
                    && rule["action"] == "unsupported"
            )
    );
    assert!(!output.exists());

    let created = success(create(&output, &inputs, &options));
    assert_eq!(created["kind"], "create");
    assert_eq!(created["data"]["metadata_policy"], *policy);
    assert_eq!(created["data"]["report"]["files"], 1);
    assert_eq!(created["data"]["report"]["folders"], 2);
    let extraction = fixture.0.join("extracted");
    success(extract(&output, &extraction, &[]));
    assert_eq!(
        fs::read(extraction.join("-inputs/café.txt")).unwrap(),
        b"native input"
    );
    assert!(extraction.join("-inputs/empty").is_dir());

    let original = fs::read(&output).unwrap();
    let failure = archive_failure(create(&output, &inputs, &options));
    assert_eq!(failure["data"]["error"]["kind"], "destination_exists");
    assert_eq!(fs::read(&output).unwrap(), original);
    assert_eq!(fs::read(inputs.join("café.txt")).unwrap(), b"native input");
}

#[test]
fn create_requires_explicit_skipping_and_valid_compression_options() {
    let fixture = Fixture::new();
    let existing = fixture.path();
    let output = fixture.0.join("out.zip");
    let missing = fixture.0.join("missing");
    let execute = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["create", "--json"])
            .args(extra)
            .arg("--")
            .args([&output, &existing, &missing])
            .output()
            .unwrap()
    };

    let invalid = execute(&["--compression", "stored", "--level", "9"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(!output.exists());
    let rejected = archive_failure(execute(&[]));
    assert_eq!(rejected["data"]["error"]["kind"], "input_unavailable");
    assert!(!output.exists());
    let created = incomplete(execute(&["--skip-problems"]));
    assert_eq!(created["data"]["report"]["skipped"], 1);
    assert_eq!(created["data"]["report"]["files"], 1);
}

/// The methods that few programs read: a ZIP has them only when they are
/// asked for, and the plan says the memory of LZMA.
#[test]
fn create_writes_bzip2_and_lzma_when_asked() {
    let fixture = Fixture::new();
    let input = fixture.0.join("compress.txt");
    let text = "input to compress".repeat(9_000);
    fs::write(&input, &text).unwrap();
    for (method, id, level) in [("bzip2", 12_u16, 9), ("lzma", 14, 6)] {
        let output = fixture.0.join(format!("{method}.zip"));
        let options = ["--json", "--compression", method];
        let plan = success(create(&output, &input, &[&options[..], &["-n"]].concat()));
        let controls = &plan["data"]["compression_plan"];
        assert_eq!(controls["level"]["value"], level, "{controls}");
        assert!(controls["encoder_memory_bytes"].as_u64().unwrap() > 1 << 20);
        success(create(&output, &input, &options));
        let bytes = fs::read(&output).unwrap();
        assert_eq!(bytes[8..10], id.to_le_bytes(), "{method}");
        let extracted = fixture.0.join(method);
        success(extract(&output, &extracted, &[]));
        assert_eq!(
            fs::read(extracted.join("compress.txt")).unwrap(),
            text.as_bytes()
        );
        fs::remove_file(&output).unwrap();
        for wrong in ["0", "10"] {
            let run = create(
                &output,
                &input,
                &[&options[..], &["--level", wrong]].concat(),
            );
            assert_eq!(run.status.code(), Some(2), "{method} {wrong}");
        }
    }
    let output = fixture.0.join("memory.zip");
    let options = ["--json", "--compression", "lzma", "--level", "9"];
    let small = ["--max-memory-bytes", "1000000"];
    archive_failure(create(&output, &input, &[&options[..], &small].concat()));
    assert!(!output.exists());

    let said = |options: &[&str]| {
        let run = create(&output, &input, options);
        let text = String::from_utf8([run.stdout, run.stderr].concat()).unwrap();
        (run.status.code(), text)
    };
    let (code, text) = said(&[&options[1..], &small].concat());
    assert_eq!(code, Some(4), "{text}");
    assert!(text.contains("compressing needs"), "{text}");
    assert!(text.contains("Give a lower --level, or --max-memory-bytes"));
    assert!(!text.contains("decod"), "{text}");
    for (method, range) in [
        ("bzip2", "bzip2 is 1 to 9, default 9"),
        ("lzma", "lzma is 1 to 9, default 6"),
        ("deflate", "zip is 1 to 9, default 6"),
    ] {
        let (code, text) = said(&["--compression", method, "--level", "0"]);
        assert_eq!(code, Some(2), "{text}");
        assert!(text.contains(range), "{text}");
        // Only Deflate has a thread for each file.
        let (code, text) = said(&["--compression", method, "-n"]);
        assert_eq!(code, Some(0), "{text}");
        assert_eq!(text.contains("in parallel"), method == "deflate", "{text}");
    }
}

#[test]
fn create_uses_the_supported_deflate_levels_on_actual_files() {
    let fixture = Fixture::new();
    let input = fixture.0.join("compress.txt");
    fs::write(&input, "input to compress".repeat(500)).unwrap();
    for level in ["0", "1", "9"] {
        let output = fixture.0.join(format!("level-{level}.zip"));
        let run = create(&output, &input, &["--json", "--level", level]);
        if level == "0" {
            assert_eq!(run.status.code(), Some(2));
            assert!(!output.exists());
        } else {
            success(run);
            let list = success(cli("list", &output, &["--json"]));
            assert_eq!(list["data"]["entries"][0]["compression_method"], 8);
        }
    }
}

#[test]
fn create_takes_a_name_like_an_option_only_where_it_cannot_be_one() {
    let fixture = Fixture::new();
    let run = |arguments: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(arguments)
            .current_dir(&fixture.0)
            .output()
            .unwrap()
    };
    let missing_path = run(&["create", "--json", "sample.zip"]);
    assert_eq!(missing_path.status.code(), Some(2));
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    // After -- and behind ./ it is a name.
    let zip = ["create", "--json", "--format", "zip"];
    success(run(&[&zip[..], &["--", "--json", "sample.zip"]].concat()));
    assert!(fixture.0.join("--json").is_file());
    success(run(&[&zip[..], &["./--help", "sample.zip"]].concat()));
    assert!(fixture.0.join("--help").is_file());
}

#[test]
fn file_outputs_reject_directory_spellings_without_publishing_sibling_files() {
    let fixture = Fixture::new();
    let input = fixture.path();
    let old = fs::read(&input).unwrap();
    let suffixes: &[&str] = if cfg!(windows) {
        &["/", "/.", "\\", "\\."]
    } else {
        &["/", "/."]
    };
    for (index, suffix) in suffixes.iter().enumerate() {
        let output = fixture.0.join("wanted.zip");
        let raw_output = format!("{}{suffix}", output.to_str().unwrap());
        for (operation, kind) in [
            ("create", "invalid_destination"),
            ("delete", "invalid_destination"),
            ("export listing", "invalid_destination"),
            ("names export-profile", "filename_profile"),
        ] {
            let mut args = vec!["--json", "--output", &raw_output];
            if operation == "delete" {
                args.extend(["--entry", "0"]);
            }
            let error = archive_failure(if operation == "create" {
                create(Path::new(&raw_output), &input, &["--json"])
            } else {
                cli(operation, &input, &args)
            });
            assert_eq!(error["data"]["error"]["kind"], kind, "{operation}: {error}");
            if operation == "names export-profile" {
                assert_eq!(
                    error["data"]["error"]["detail"]["detail"],
                    "invalid destination: new filename profile under an existing parent"
                );
            }
            assert!(!output.exists());
        }
        let directory = fixture.0.join(format!("extract-{index}"));
        let raw_directory = format!("{}{suffix}", directory.to_str().unwrap());
        success(cli(
            "extract",
            &input,
            &["--json", "--output", &raw_directory],
        ));
        assert!(directory.join("hello.txt").is_file());
    }
    assert_eq!(fs::read(input).unwrap(), old);
}

#[test]
fn create_preflight_reports_an_occupied_destination_and_bounds_all_verification_reads() {
    let fixture = Fixture::new();
    let input = fixture.path();
    let occupied = fixture.0.join("occupied.zip");
    fs::write(&occupied, b"existing").unwrap();
    let preview = success(create(&occupied, &input, &["--json", "--dry-run"]));
    assert_eq!(preview["data"]["blocked"]["kind"], "destination_exists");
    assert_eq!(fs::read(occupied).unwrap(), b"existing");

    let output = fixture.0.join("too-little.zip");
    let error = archive_failure(create(
        &output,
        &input,
        &["--json", "--max-read-bytes", "70"],
    ));
    assert_eq!(error["data"]["error"]["kind"], "limit_exceeded");
    assert!(!output.exists());
}
