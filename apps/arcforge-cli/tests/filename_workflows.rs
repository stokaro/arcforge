//! Separate CLI processes: explicit choices, metadata guards and zero preflight writes.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!(
            "arcforge-filename-cli-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        let hex: String = include_str!("../../../tests/fixtures/python-cp850.hex")
            .split_whitespace()
            .collect();
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
            .collect();
        fs::write(directory.join("source.zip"), bytes).unwrap();
        Self(directory)
    }
    fn source(&self) -> PathBuf {
        self.0.join("source.zip")
    }
    fn profile(&self) -> PathBuf {
        self.0.join("explicit.json")
    }
    fn export(&self) {
        let report = success(cli(
            "names export-profile",
            &self.source(),
            &[
                "--json",
                "--filename-encoding",
                "cp850",
                "--output",
                self.profile().to_str().unwrap(),
            ],
        ));
        assert_eq!(report["kind"], "names-export-profile");
        assert_eq!(report["data"]["profile"]["schema_version"], 1);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn cli(command: &str, archive: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(command.split(' '))
        .args(arguments)
        .arg("--")
        .arg(archive)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn failure(output: Output) -> Value {
    assert_eq!(
        output.status.code(),
        Some(4),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(value["kind"], "error");
    assert_eq!(value["data"]["exit_code"], 4);
    value
}

#[test]
fn filename_preview_shows_before_after_and_group_scope_without_mutation() {
    let fixture = Fixture::new();
    let original = fs::read(fixture.source()).unwrap();
    let preview = success(cli(
        "names preview",
        &fixture.source(),
        &["--json", "--filename-encoding", "cp850"],
    ));
    assert_eq!(preview["kind"], "names-preview");
    assert_eq!(preview["data"]["rows"][0]["previous_path"], "S¢ren.txt");
    assert_eq!(preview["data"]["rows"][0]["proposed_path"], "Søren.txt");
    assert_eq!(preview["data"]["rows"][0]["previous_state"], "provisional");
    assert_eq!(preview["data"]["rows"][0]["state"], "resolved");
    assert_eq!(preview["data"]["rows"][1]["proposed_path"], "café.txt");
    assert_eq!(preview["data"]["can_place"], true);
    let group = success(cli(
        "names preview",
        &fixture.source(),
        &["--json", "--entry", "0", "--filename-encoding", "cp850"],
    ));
    assert_eq!(group["data"]["rows"].as_array().unwrap().len(), 1);
    assert_eq!(
        group["data"]["proposed_policy"]["archive"]["encoding"],
        Value::Null
    );
    assert_eq!(
        group["data"]["proposed_policy"]["entries"]["0"]["encoding"],
        "cp850"
    );
    assert_eq!(fs::read(fixture.source()).unwrap(), original);
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
}

#[test]
fn explicit_profile_restores_in_new_process_and_never_becomes_ambient_history() {
    let fixture = Fixture::new();
    let original = fs::read(fixture.source()).unwrap();
    fixture.export();
    let loaded = success(cli(
        "list",
        &fixture.source(),
        &[
            "--json",
            "--filename-profile",
            fixture.profile().to_str().unwrap(),
        ],
    ));
    assert_eq!(loaded["data"]["entries"][0]["name"]["display"], "Søren.txt");
    assert_eq!(loaded["data"]["entries"][0]["name"]["state"], "resolved");
    let ordinary = success(cli("list", &fixture.source(), &["--json"]));
    assert_eq!(
        ordinary["data"]["entries"][0]["name"]["display"],
        "S¢ren.txt"
    );
    assert_eq!(
        ordinary["data"]["entries"][0]["name"]["state"],
        "provisional"
    );
    let renamed = fixture.0.join("renamed.zip");
    fs::copy(fixture.source(), &renamed).unwrap();
    let copied = success(cli(
        "list",
        &renamed,
        &[
            "--json",
            "--filename-profile",
            fixture.profile().to_str().unwrap(),
        ],
    ));
    assert_eq!(loaded["data"]["policy"], copied["data"]["policy"]);
    assert_eq!(copied["data"]["entries"][0]["name"]["display"], "Søren.txt");
    assert_eq!(fs::read(fixture.source()).unwrap(), original);
}

#[test]
fn local_only_change_rejects_stale_explicit_profile_before_placement() {
    let fixture = Fixture::new();
    fixture.export();
    let mut changed = fs::read(fixture.source()).unwrap();
    changed[30] = b'X';
    fs::write(fixture.source(), &changed).unwrap();
    let destination = fixture.0.join("output");
    let result = failure(cli(
        "extract",
        &fixture.source(),
        &[
            "--json",
            "--filename-profile",
            fixture.profile().to_str().unwrap(),
            "--output",
            destination.to_str().unwrap(),
        ],
    ));
    assert_eq!(result["data"]["error"]["kind"], "filename_profile");
    assert_eq!(result["data"]["error"]["detail"]["kind"], "stale");
    assert!(!destination.exists());
    assert_eq!(fs::read(fixture.source()).unwrap(), changed);
}

#[test]
fn unresolved_placement_returns_revision_bound_resolution_options_without_output() {
    let fixture = Fixture::new();
    let destination = fixture.0.join("output");
    let result = failure(cli(
        "extract",
        &fixture.source(),
        &[
            "--json",
            "--names",
            "stop",
            "--output",
            destination.to_str().unwrap(),
        ],
    ));
    assert_eq!(
        result["data"]["error"]["kind"],
        "filename_encoding_required"
    );
    assert_eq!(
        result["data"]["filename_resolution"]["affected_entry_ids"],
        serde_json::json!([0])
    );
    assert_eq!(
        result["data"]["filename_resolution"]["entries"][0]["accept_current_cp437"],
        "0=cp437"
    );
    assert_eq!(
        result["data"]["filename_resolution"]["metadata_revision"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    assert!(!destination.exists());
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);

    // Without that option it is extracted, and the report has the guess.
    let options = ["--json", "--output", destination.to_str().unwrap()];
    let result = success(cli("extract", &fixture.source(), &options));
    let guessed = &result["data"]["report"]["guessed_names"];
    if cfg!(target_os = "linux") {
        // The file has the bytes of the archive, which nobody had to guess.
        assert!(guessed.is_null(), "{result}");
    } else {
        assert_eq!(guessed.as_array().unwrap().len(), 1, "{result}");
        assert_eq!(guessed[0]["entry_id"], 0);
        assert_eq!(guessed[0]["encoding"], "cp437");
    }
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 2);
}

/// The name is read in Windows-1251, so accepting it as CP437 would change it.
#[test]
fn a_provisional_name_in_another_code_page_is_not_offered_as_cp437() {
    let fixture = Fixture::new();
    let source = fixture.0.join("setup.exe");
    let installer = include_bytes!("../../../tests/fixtures/nsis/ansi-russian-english.bin");
    fs::write(&source, installer).unwrap();
    let destination = fixture.0.join("output");
    let output = destination.to_str().unwrap();
    let strict = ["--json", "--names", "stop", "--output", output];
    let result = failure(cli("extract", &source, &strict));
    let entry = &result["data"]["filename_resolution"]["entries"][0];
    assert_eq!(entry["display"], "Привет.txt");
    assert_eq!(entry["accept_current_cp437"], Value::Null);
    assert!(!destination.exists());
    let options = ["--json", "--filename-encoding", "cp1251"];
    success(cli(
        "extract",
        &source,
        &[&options[..], &["--output", output]].concat(),
    ));
    assert!(destination.join("Привет.txt").is_file());
}

#[test]
fn conversion_previews_full_effects_then_saves_a_readable_utf8_copy_with_same_payloads() {
    let fixture = Fixture::new();
    let original = fs::read(fixture.source()).unwrap();
    let listing = success(cli(
        "list",
        &fixture.source(),
        &["--json", "--filename-encoding", "cp850"],
    ));
    let revision = listing["data"]["metadata_revision"].as_str().unwrap();
    let preview = success(cli(
        "names convert",
        &fixture.source(),
        &[
            "--json",
            "--dry-run",
            "--filename-encoding",
            "cp850",
            "--metadata-revision",
            revision,
        ],
    ));
    assert_eq!(preview["kind"], "names-convert-plan");
    assert_eq!(
        preview["data"]["metadata_policy"]["operation"],
        "convert_filenames"
    );
    assert!(
        preview["data"]["metadata_policy"]["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|group| group["scope"] == "retained_entries"
                && group["rules"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|rule| rule["field"] == "comments" && rule["action"] == "preserve"))
    );
    assert_eq!(preview["data"]["rows"].as_array().unwrap().len(), 2);
    assert_eq!(preview["data"]["rows"][0]["name_after"], "Søren.txt");
    assert_eq!(preview["data"]["rows"][0]["central_flags_before"], 0);
    assert_eq!(preview["data"]["rows"][0]["flags_after"], 2048);
    assert_eq!(preview["data"]["rows"][0]["representation_changed"], true);
    assert_eq!(preview["data"]["rows"][1]["representation_changed"], false);
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
    let destination = fixture.0.join("utf8.zip");
    let converted = success(cli(
        "names convert",
        &fixture.source(),
        &[
            "--json",
            "--filename-encoding",
            "cp850",
            "--metadata-revision",
            revision,
            "--output",
            destination.to_str().unwrap(),
        ],
    ));
    assert_eq!(converted["kind"], "names-convert");
    assert_eq!(converted["data"]["report"]["entries_converted"], 1);
    assert_eq!(converted["data"]["report"]["retained_crc32_verified"], true);
    assert_eq!(converted["data"]["plan"]["rows"], preview["data"]["rows"]);
    assert_eq!(
        converted["data"]["plan"]["metadata_policy"],
        preview["data"]["metadata_policy"]
    );
    let reopened = success(cli("list", &destination, &["--json"]));
    assert_eq!(
        reopened["data"]["entries"][0]["name"]["display"],
        "Søren.txt"
    );
    for id in 0..2 {
        assert_eq!(reopened["data"]["entries"][id]["name"]["state"], "resolved");
        assert_eq!(reopened["data"]["entries"][id]["flags"], 2048);
        let id = id.to_string();
        let old = success(cli("hash", &fixture.source(), &["--json", "--entry", &id]));
        let new = success(cli("hash", &destination, &["--json", "--entry", &id]));
        assert_eq!(
            old["data"]["report"]["entries"][0]["sha256"],
            new["data"]["report"]["entries"][0]["sha256"]
        );
    }
    assert_eq!(
        reopened["data"]["entries"][1]["raw_name_hex"],
        listing["data"]["entries"][1]["raw_name_hex"]
    );
    let extracted = fixture.0.join("extracted");
    success(cli(
        "extract",
        &destination,
        &["--json", "--output", extracted.to_str().unwrap()],
    ));
    assert!(extracted.join("Søren.txt").is_file());
    assert!(extracted.join("café.txt").is_file());
    assert_eq!(fs::read(fixture.source()).unwrap(), original);
}

#[test]
fn selected_conversion_requires_a_revision_and_preserves_an_unresolved_unselected_record() {
    let fixture = Fixture::new();
    // Make the second name an explicit UTF-8 choice without an EFS declaration,
    // while the unselected first entry remains unresolved CP437 fallback.
    let initial = success(cli("list", &fixture.source(), &["--json"]));
    let mut bytes = fs::read(fixture.source()).unwrap();
    let local = initial["data"]["entries"][1]["local_header_offset"]
        .as_u64()
        .unwrap() as usize;
    bytes[local + 7] &= !8;
    let central = bytes
        .windows(4)
        .enumerate()
        .filter_map(|(index, value)| (value == b"PK\x01\x02").then_some(index))
        .nth(1)
        .unwrap();
    bytes[central + 9] &= !8;
    fs::write(fixture.source(), &bytes).unwrap();
    let before = success(cli("list", &fixture.source(), &["--json"]));
    let revision = before["data"]["metadata_revision"].as_str().unwrap();
    let destination = fixture.0.join("selected.zip");
    let missing = cli(
        "names convert",
        &fixture.source(),
        &[
            "--json",
            "--entry",
            "1",
            "--output",
            destination.to_str().unwrap(),
        ],
    );
    assert_eq!(missing.status.code(), Some(2));
    assert!(!destination.exists());
    let saved = success(cli(
        "names convert",
        &fixture.source(),
        &[
            "--json",
            "--entry",
            "1",
            "--entry-encoding",
            "1=utf8",
            "--metadata-revision",
            revision,
            "--output",
            destination.to_str().unwrap(),
        ],
    ));
    assert_eq!(saved["data"]["plan"]["rows"].as_array().unwrap().len(), 1);
    assert_eq!(saved["data"]["plan"]["rows"][0]["entry_id"], 1);
    assert_eq!(saved["data"]["report"]["entries_converted"], 1);
    let after = success(cli("list", &destination, &["--json"]));
    for field in [
        "raw_name_hex",
        "raw_local_name_hex",
        "flags",
        "local_flags",
        "raw_extra_hex",
        "raw_local_extra_hex",
        "raw_comment_hex",
    ] {
        assert_eq!(
            before["data"]["entries"][0][field], after["data"]["entries"][0][field],
            "untouched field {field}"
        );
    }
    assert_eq!(after["data"]["entries"][0]["name"]["state"], "provisional");
    assert_eq!(after["data"]["entries"][1]["name"]["display"], "café.txt");
    assert_eq!(after["data"]["entries"][1]["flags"], 2048);
    assert_eq!(fs::read(fixture.source()).unwrap(), bytes);
}

#[test]
fn legacy_entry_comments_require_an_independent_explicit_conversion_choice() {
    let fixture = Fixture::new();
    let mut bytes = fs::read(fixture.source()).unwrap();
    let central = bytes
        .windows(4)
        .position(|value| value == b"PK\x01\x02")
        .unwrap();
    let name_len =
        u16::from_le_bytes(bytes[central + 28..central + 30].try_into().unwrap()) as usize;
    let extra_len =
        u16::from_le_bytes(bytes[central + 30..central + 32].try_into().unwrap()) as usize;
    bytes[central + 32..central + 34].copy_from_slice(&1_u16.to_le_bytes());
    bytes.insert(central + 46 + name_len + extra_len, 0x9b);
    let eocd = bytes.len() - 22;
    let central_size = u32::from_le_bytes(bytes[eocd + 12..eocd + 16].try_into().unwrap());
    bytes[eocd + 12..eocd + 16].copy_from_slice(&(central_size + 1).to_le_bytes());
    fs::write(fixture.source(), &bytes).unwrap();
    let destination = fixture.0.join("comments.zip");
    let refused = failure(cli(
        "names convert",
        &fixture.source(),
        &[
            "--json",
            "--filename-encoding",
            "cp850",
            "--output",
            destination.to_str().unwrap(),
        ],
    ));
    assert_eq!(refused["data"]["error"]["kind"], "unsupported");
    assert!(!destination.exists());
    let preview = success(cli(
        "names convert",
        &fixture.source(),
        &[
            "--json",
            "--filename-encoding",
            "cp850",
            "--comment-encoding",
            "cp850",
            "--output",
            destination.to_str().unwrap(),
            "--dry-run",
        ],
    ));
    assert_eq!(preview["kind"], "names-convert-plan");
    assert_eq!(preview["data"]["rows"][0]["comment_before_hex"], "9b");
    let rewrite = &preview["data"]["rewrite"];
    assert_eq!(rewrite["publication"], "new_file");
    assert_eq!(rewrite["entries"][0]["comment"]["output_bytes"], 2);
    assert!(!destination.exists());
    assert_eq!(fs::read(fixture.source()).unwrap(), bytes);
    let saved = success(cli(
        "names convert",
        &fixture.source(),
        &[
            "--json",
            "--filename-encoding",
            "cp850",
            "--comment-encoding",
            "cp850",
            "--output",
            destination.to_str().unwrap(),
            "--expect-rewrite",
            rewrite["review_id"].as_str().unwrap(),
        ],
    ));
    assert_eq!(saved["data"]["plan"]["rows"][0]["comment_before_hex"], "9b");
    assert_eq!(saved["data"]["plan"]["rows"][0]["comment_after"], "ø");
    let reopened = success(cli("list", &destination, &["--json"]));
    assert_eq!(reopened["data"]["entries"][0]["raw_comment_hex"], "c3b8");
    assert_eq!(fs::read(fixture.source()).unwrap(), bytes);
}

#[test]
fn profile_and_conversion_failures_preserve_existing_destinations() {
    let fixture = Fixture::new();
    let original = fs::read(fixture.source()).unwrap();
    let profile_failure = failure(cli(
        "names export-profile",
        &fixture.source(),
        &[
            "--json",
            "--filename-encoding",
            "cp850",
            "--output",
            fixture.source().to_str().unwrap(),
        ],
    ));
    assert_eq!(profile_failure["data"]["error"]["detail"]["kind"], "exists");
    let conversion_failure = failure(cli(
        "names convert",
        &fixture.source(),
        &[
            "--json",
            "--filename-encoding",
            "cp850",
            "--output",
            fixture.source().to_str().unwrap(),
        ],
    ));
    assert_eq!(
        conversion_failure["data"]["error"]["kind"],
        "destination_exists"
    );
    assert_eq!(fs::read(fixture.source()).unwrap(), original);
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
}

#[test]
fn profile_loading_rejects_corrupt_future_version_and_mixed_policy_options() {
    let fixture = Fixture::new();
    fixture.export();
    let saved = fs::read(fixture.profile()).unwrap();
    let mut future: Value = serde_json::from_slice(&saved).unwrap();
    future["schema_version"] = serde_json::json!(999);
    for (bytes, kind) in [
        (b"{partial".to_vec(), "invalid"),
        (serde_json::to_vec(&future).unwrap(), "unsupported_version"),
    ] {
        fs::write(fixture.profile(), &bytes).unwrap();
        let invalid = failure(cli(
            "list",
            &fixture.source(),
            &[
                "--json",
                "--filename-profile",
                fixture.profile().to_str().unwrap(),
            ],
        ));
        assert_eq!(invalid["data"]["error"]["detail"]["kind"], kind);
        assert_eq!(fs::read(fixture.profile()).unwrap(), bytes);
    }
    fs::write(fixture.profile(), saved).unwrap();
    let conflict = cli(
        "list",
        &fixture.source(),
        &[
            "--json",
            "--filename-profile",
            fixture.profile().to_str().unwrap(),
            "--filename-encoding",
            "cp437",
        ],
    );
    assert_eq!(conflict.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("cannot be combined"));
}

#[test]
fn explicit_profile_and_preview_are_locale_independent_and_ignore_gui_store() {
    let fixture = Fixture::new();
    fixture.export();
    let mut profile: Value = serde_json::from_slice(&fs::read(fixture.profile()).unwrap()).unwrap();
    profile["archive"]["encoding"] = serde_json::json!("cp437");
    let preferences = fixture.0.join("config").join("ArcForge");
    fs::create_dir_all(&preferences).unwrap();
    let store = serde_json::json!({"schema_version":1,"kind":"arcforge-filename-decisions","profiles":[profile]});
    fs::write(
        preferences.join("filename-decisions.json"),
        serde_json::to_vec(&store).unwrap(),
    )
    .unwrap();
    for locale in ["C", "en_US.UTF-8", "ru_RU.UTF-8"] {
        for explicit in [false, true] {
            let mut command = Command::new(env!("CARGO_BIN_EXE_afc"));
            command.args(["list", "--json"]);
            if explicit {
                command.arg("--filename-profile").arg(fixture.profile());
            }
            let output = command
                .arg("--")
                .arg(fixture.source())
                .env("XDG_CONFIG_HOME", fixture.0.join("config"))
                .env("APPDATA", fixture.0.join("config"))
                .env("LC_ALL", locale)
                .env("LANG", locale)
                .env_remove("DISPLAY")
                .env_remove("WAYLAND_DISPLAY")
                .stdin(std::process::Stdio::null())
                .output()
                .unwrap();
            let listed = success(output);
            let name = &listed["data"]["entries"][0]["name"];
            assert_eq!(
                name["display"],
                if explicit { "Søren.txt" } else { "S¢ren.txt" }
            );
            assert_eq!(
                name["state"],
                if explicit { "resolved" } else { "provisional" }
            );
        }
    }
}

fn export_native_profile(fixture: &Fixture, path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args([
            "names",
            "export-profile",
            "--json",
            "--filename-encoding",
            "cp850",
            "--output",
        ])
        .arg(path)
        .arg("--")
        .arg(fixture.source())
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

fn load_native_profile(fixture: &Fixture, path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["list", "--json", "--filename-profile"])
        .arg(path)
        .arg("--")
        .arg(fixture.source())
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap()
}

fn assert_native_profile_round_trip(fixture: &Fixture, path: &Path) {
    let original = fs::read(fixture.source()).unwrap();
    success(export_native_profile(fixture, path));
    let profile: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(profile["archive"]["encoding"], "cp850");
    assert_eq!(
        success(load_native_profile(fixture, path))["data"]["entries"][0]["name"]["display"],
        "Søren.txt"
    );
    assert_eq!(fs::read(fixture.source()).unwrap(), original);
}

#[test]
fn explicit_profile_paths_preserve_native_unicode_filenames() {
    let fixture = Fixture::new();
    let path = fixture.0.join("профиль 資料 𐐷.json");
    assert_native_profile_round_trip(&fixture, &path);
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn explicit_profile_paths_honor_filesystem_support_for_non_utf8_names() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let fixture = Fixture::new();
    let path = fixture
        .0
        .join(OsString::from_vec(b"profile-\xff.json".to_vec()));
    // OsString can hold arbitrary Unix bytes; an actual filesystem may reject
    // them (for example, EILSEQ on our APFS runners). Probe that same parent.
    let native_rejection = match fs::write(&path, b"native path capability probe") {
        Ok(()) => {
            fs::remove_file(&path).unwrap();
            None
        }
        Err(error) => Some(error),
    };
    // Lossy fallback must neither overwrite nor read this different valid name.
    let lossy_path = fixture
        .0
        .join(path.file_name().unwrap().to_string_lossy().as_ref());
    assert_ne!(path, lossy_path);
    let sentinel = b"preserve the distinct Unicode filename";
    fs::write(&lossy_path, sentinel).unwrap();
    if let Some(error) = native_rejection {
        assert!(
            error.raw_os_error().is_some(),
            "expected a real filesystem rejection: {error}"
        );
        let original = fs::read(fixture.source()).unwrap();
        let before: std::collections::BTreeSet<_> = fs::read_dir(&fixture.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        let rejected = failure(export_native_profile(&fixture, &path));
        assert_eq!(rejected["data"]["error"]["kind"], "filename_profile");
        assert_eq!(rejected["data"]["error"]["detail"]["kind"], "io");
        assert_eq!(
            rejected["data"]["error"]["detail"]["detail"],
            format!(
                "could not give the complete file the name “{}”: {error}",
                Path::new(path.file_name().unwrap()).display()
            )
        );
        let after: std::collections::BTreeSet<_> = fs::read_dir(&fixture.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(
            after, before,
            "rejected native name must not leave a profile or staging file"
        );
        assert_eq!(fs::read(fixture.source()).unwrap(), original);
    } else {
        assert_native_profile_round_trip(&fixture, &path);
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 3);
    }
    assert_eq!(fs::read(lossy_path).unwrap(), sentinel);
}

#[test]
fn conversion_noop_is_explicit_and_does_not_create_an_empty_change_copy() {
    let fixture = Fixture::new();
    let listing = success(cli("list", &fixture.source(), &["--json"]));
    let revision = listing["data"]["metadata_revision"].as_str().unwrap();
    let plan = success(cli(
        "names convert",
        &fixture.source(),
        &[
            "--json",
            "--dry-run",
            "--entry",
            "1",
            "--metadata-revision",
            revision,
        ],
    ));
    assert_eq!(plan["data"]["rows"][0]["representation_changed"], false);
    let output = fixture.0.join("no-change.zip");
    let rejected = failure(cli(
        "names convert",
        &fixture.source(),
        &[
            "--json",
            "--entry",
            "1",
            "--metadata-revision",
            revision,
            "--output",
            output.to_str().unwrap(),
        ],
    ));
    assert_eq!(rejected["data"]["error"]["kind"], "unsupported");
    assert!(!output.exists());
}

#[test]
fn mixed_entry_profile_matches_the_shared_preview_policy_across_processes() {
    let fixture = Fixture::new();
    let source = fs::read(fixture.source()).unwrap();
    let initial = success(cli("list", &fixture.source(), &["--json"]));
    let revision = initial["data"]["metadata_revision"].as_str().unwrap();
    let flags = [
        "--json",
        "--metadata-revision",
        revision,
        "--entry-encoding",
        "0=cp850",
        "--entry-name",
        "1=local-efs",
    ];
    let preview = success(cli("names preview", &fixture.source(), &flags));
    assert_eq!(preview["data"]["rows"][0]["proposed_path"], "Søren.txt");
    assert_eq!(preview["data"]["rows"][1]["proposed_path"], "café.txt");
    let mut export_flags = flags.to_vec();
    let profile_path = fixture.profile();
    export_flags.extend(["--output", profile_path.to_str().unwrap()]);
    success(cli(
        "names export-profile",
        &fixture.source(),
        &export_flags,
    ));
    let loaded = success(cli(
        "list",
        &fixture.source(),
        &[
            "--json",
            "--filename-profile",
            profile_path.to_str().unwrap(),
        ],
    ));
    assert_eq!(loaded["data"]["policy"], preview["data"]["proposed_policy"]);
    assert_eq!(
        loaded["data"]["entries"][1]["name"]["selected_candidate"],
        "local-efs"
    );
    let profile_preview = success(cli(
        "names preview",
        &fixture.source(),
        &[
            "--json",
            "--filename-profile",
            profile_path.to_str().unwrap(),
        ],
    ));
    assert_eq!(profile_preview["data"]["rows"], preview["data"]["rows"]);
    assert_eq!(
        profile_preview["data"]["proposed_policy"],
        preview["data"]["proposed_policy"]
    );
    assert_eq!(fs::read(fixture.source()).unwrap(), source);
}
