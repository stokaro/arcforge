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
    let status = Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("create")
        .arg(&output)
        .args(&paths)
        .args(["--format", "zip", "--compression", "stored"])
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
    assert!(
        text.contains("Direct Mode: not available: This archive is inside “outer.zip”."),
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
    assert_eq!(output.status.code(), Some(2));
    let failure: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert!(
        failure["data"]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("cannot change an archive inside another one"),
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

/// A file system that ArcForge does not read has its name there as well
/// (#1106).
#[test]
fn an_unread_image_inside_an_archive_has_its_name() {
    let fixture = Fixture::new();
    let mut swap = vec![0; 8192];
    swap[1024] = 1;
    swap[1028] = 9;
    swap[4086..4096].copy_from_slice(b"SWAPSPACE2");
    let outer = create_zip(&fixture.0, "outer.zip", &[("swap.img", &swap)]);
    let output = cli("list", &outer, &["--inner", "0"]);
    assert_eq!(output.status.code(), Some(4));
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(
        message.contains("“swap.img” is a Linux swap space, which ArcForge cannot open yet."),
        "{message}"
    );
    let output = cli("list", &outer, &["--json", "--inner", "0"]);
    let value: Value = serde_json::from_slice(&output.stderr).unwrap();
    let failure = &value["data"]["open_failure"];
    assert_eq!(failure["kind"], "unsupported_format", "{value}");
    assert_eq!(failure["format"], "Linux swap space");
}

/// An XAPK is a ZIP file with APK files, which are ZIP files too (#1053).
#[test]
fn a_package_inside_an_android_package_opens_tests_and_extracts() {
    let fixture = Fixture::new();
    let inner = create_zip(
        &fixture.0,
        "base.apk",
        &[("classes.dex", b"dex\n035\0 code\n")],
    );
    let outer = create_zip(
        &fixture.0,
        "demo.xapk",
        &[
            ("manifest.json", b"{}\n"),
            ("base.apk", &fs::read(inner).unwrap()),
        ],
    );
    let listing = success(cli("list", &outer, &["--json"]));
    let id = entry_id(&listing, "base.apk").to_string();
    let inside = success(cli("list", &outer, &["--inner", &id, "--json"]));
    entry_id(&inside, "classes.dex");
    let tested = cli("test", &outer, &["--inner", &id]);
    assert!(tested.status.success(), "{tested:?}");
    let destination = fixture.0.join("out");
    success(extract(&outer, &destination, &["--inner", &id]));
    assert_eq!(
        fs::read(destination.join("classes.dex")).unwrap(),
        b"dex\n035\0 code\n"
    );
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
        &["--max-inner-depth", "1"],
        &["--max-inner-decoded-bytes", "100"],
        &["--max-inner-temp-bytes", "100"],
        &["--inner", "1", "--max-inner-depth", "4294967296"],
        &["--inner", "1", "--max-inner-decoded-bytes", "0"],
        &["--inner", "1", "--max-inner-temp-bytes", "x"],
        &["--scan-entries", "--inner", "1"],
        &["--scan-entries", "--open-as", "zip"],
        &["--open-as", "zip", "--open-as", "zip"],
    ] {
        let output = cli("list", &outer, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn a_script_bounds_the_depth_decoding_and_spools_of_the_whole_nested_chain() {
    let fixture = Fixture::new();
    let leaf = create_zip(&fixture.0, "leaf.zip", &[("note.txt", b"verified note")]);
    let leaf_bytes = fs::read(&leaf).unwrap();
    let middle = create_zip(&fixture.0, "middle.zip", &[("leaf.zip", &leaf_bytes)]);
    let middle_bytes = fs::read(&middle).unwrap();
    let outer = create_zip(&fixture.0, "outer.zip", &[("middle.zip", &middle_bytes)]);
    let original = fs::read(&outer).unwrap();
    let archive_size_together = (middle_bytes.len() + leaf_bytes.len()).to_string();
    let archive_size_just_under = (middle_bytes.len() + leaf_bytes.len() - 1).to_string();
    let chain = ["--inner", "0", "--inner", "0"];

    for (flag, refused, allowed) in [
        ("--max-inner-depth", "1", "2"),
        (
            "--max-inner-decoded-bytes",
            archive_size_just_under.as_str(),
            &archive_size_together,
        ),
        (
            "--max-inner-temp-bytes",
            archive_size_just_under.as_str(),
            &archive_size_together,
        ),
    ] {
        let destination = fixture.0.join("refused");
        let output = extract(
            &outer,
            &destination,
            &[chain.as_slice(), &[flag, refused]].concat(),
        );
        let failure = archive_failure(output);
        assert_eq!(
            failure["data"]["error"]["kind"], "limit_exceeded",
            "{flag}: {failure}"
        );
        assert_eq!(failure["data"]["inner"]["index"], 1, "{flag}: {failure}");
        assert_eq!(failure["data"]["inner"]["name"], "leaf.zip");
        assert!(!destination.exists());
        assert_eq!(fs::read(&outer).unwrap(), original);

        let listing = success(cli(
            "list",
            &outer,
            &[&["--json"][..], &chain, &[flag, allowed]].concat(),
        ));
        assert_eq!(entry_id(&listing, "note.txt"), 0);
    }
}

#[test]
fn a_nested_decode_budget_requires_a_provider_that_enforces_it_during_the_copy() {
    let fixture = Fixture::new();
    let inner = create_zip(&fixture.0, "inner.zip", &[("note.txt", b"verified note")]);
    let outer = fixture.0.join("outer.tar.gz");
    success(
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["create", "--json", "--format", "tar.gz"])
            .arg(&outer)
            .arg(&inner)
            .output()
            .unwrap(),
    );
    let output = cli(
        "list",
        &outer,
        &[
            "--json",
            "--inner",
            "0",
            "--max-inner-decoded-bytes",
            "4096",
        ],
    );
    let failure = archive_failure(output);
    assert_eq!(failure["data"]["error"]["kind"], "unsupported");
    assert_eq!(failure["data"]["inner"]["name"], "inner.zip");
    let listing = success(cli("list", &outer, &["--json", "--inner", "0"]));
    assert_eq!(entry_id(&listing, "note.txt"), 0);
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
fn nsis_offers_its_payload_and_an_explicit_program_view() {
    let fixture = Fixture::new();
    let setup = fixture.0.join("Notes.exe");
    let bytes = include_bytes!("../../../../tests/fixtures/nsis/solid-lzma.bin");
    fs::write(&setup, bytes).unwrap();
    let listing = success(cli("list", &setup, &["--json"]));
    let path = "Guides/Second.txt";
    let id = entry_id(&listing, path);
    let out = fixture.0.join("payload");
    success(cli(
        "extract",
        &setup,
        &[
            "--json",
            "--entry",
            &id.to_string(),
            "--output",
            out.to_str().unwrap(),
        ],
    ));
    assert_eq!(
        fs::read(out.join(path)).unwrap(),
        b"Data from the second file.\n".repeat(80)
    );
    assert!(!out.join("Guides/First.txt").exists());
    let pe = success(cli("list", &setup, &["--json", "--open-as", "pe@0"]));
    entry_id(&pe, "Sections/1 .rsrc");
    assert_eq!(fs::read(setup).unwrap(), bytes.as_slice());
}

#[test]
fn inno_offers_its_payload_and_an_explicit_program_view() {
    let fixture = Fixture::new();
    let setup = fixture.0.join("Notes.exe");
    let bytes = include_bytes!("../../../../tests/fixtures/inno/solid-zip.bin");
    fs::write(&setup, bytes).unwrap();
    let listing = success(cli("list", &setup, &["--json"]));
    let path = "Guides/Second.txt";
    let id = entry_id(&listing, path);
    let out = fixture.0.join("payload");
    success(cli(
        "extract",
        &setup,
        &[
            "--json",
            "--entry",
            &id.to_string(),
            "--output",
            out.to_str().unwrap(),
        ],
    ));
    assert_eq!(
        fs::read(out.join(path)).unwrap(),
        b"Field notes on paper.\n".repeat(80)
    );
    assert!(!out.join("Guides/First.txt").exists());
    let pe = success(cli("list", &setup, &["--json", "--open-as", "pe@0"]));
    entry_id(&pe, "Sections/1 .rsrc");
    assert_eq!(fs::read(setup).unwrap(), bytes.as_slice());
}

#[test]
fn the_virtual_disk_exports_one_file_through_both_inner_selections() {
    use std::io::Read as _;
    let mut image = Vec::new();
    let packed = include_bytes!("../../../../tests/fixtures/disk/qcow2-v3.img.gz");
    flate2::read::GzDecoder::new(packed.as_slice())
        .take(3 << 20)
        .read_to_end(&mut image)
        .unwrap();
    export_guest_file("Work.qcow2", &image, "qcow2@0");
}

#[test]
fn the_dmg_exports_one_file_through_both_inner_selections() {
    export_guest_file(
        "Work.dmg",
        include_bytes!("../../../../tests/fixtures/disk/ulfo.dmg"),
        "dmg@0",
    );
}

fn export_guest_file(filename: &str, image: &[u8], outer: &str) {
    let fixture = Fixture::new();
    let disk = fixture.0.join(filename);
    fs::write(&disk, image).unwrap();
    let first = success(cli("list", &disk, &["--json"]));
    let logical = entry_id(&first, "Logical disk.img").to_string();
    let mbr = success(cli("list", &disk, &["--json", "--inner", &logical]));
    let partition = entry_id(&mbr, "Partition 1.img").to_string();
    let index = success(cli(
        "list",
        &disk,
        &["--json", "--inner", &logical, "--inner", &partition],
    ));
    let name = "Documents/Field notes.txt";
    let id = entry_id(&index, name).to_string();
    let out = fixture.0.join("selection");
    success(extract(
        &disk,
        &out,
        &["--inner", &logical, "--inner", &partition, "--entry", &id],
    ));
    let file = fs::read(out.join(name)).unwrap();
    assert_eq!(file, b"Blue notes.\n");
    assert_eq!(fs::read_dir(out.join("Documents")).unwrap().count(), 1);
    assert_eq!(fs::read_dir(out).unwrap().count(), 1);
    let info = success(cli(
        "info",
        &disk,
        &["--json", "--inner", &logical, "--inner", &partition],
    ));
    let layers = info["data"]["location"]["layers"].as_array().unwrap();
    assert_eq!(layers.len(), 3);
    for (layer, kind) in layers.iter().zip([outer, "mbr@0", "fat@0"]) {
        assert_eq!(layer["interpretation"]["id"], kind);
    }
    assert_eq!(fs::read(&disk).unwrap(), image);
}

#[test]
fn the_selected_fat_file_extracts_from_one_partition_by_entry_id() {
    use std::io::Read as _;
    let fixture = Fixture::new();
    let disk = fixture.0.join("Journal.img");
    let mut image = Vec::new();
    let packed = include_bytes!("../../../../tests/fixtures/disk/journal.img.gz");
    flate2::read::GzDecoder::new(packed.as_slice())
        .take(3 << 20)
        .read_to_end(&mut image)
        .unwrap();
    fs::write(&disk, &image).unwrap();
    let first = success(cli("list", &disk, &["--json"]));
    let partition = entry_id(&first, "Partition 1.img").to_string();
    let index = success(cli("list", &disk, &["--json", "--inner", &partition]));
    let name = "Documents/Field notes.txt";
    let id = entry_id(&index, name).to_string();
    let out = fixture.0.join("selection");
    success(extract(
        &disk,
        &out,
        &["--inner", &partition, "--entry", &id],
    ));
    let file = fs::read(out.join(name)).unwrap();
    assert_eq!(file, b"Blue notes.\n");
    assert_eq!(fs::read_dir(out.join("Documents")).unwrap().count(), 1);
    assert_eq!(fs::read_dir(out).unwrap().count(), 1);
    assert_eq!(fs::read(&disk).unwrap(), image);
}

#[test]
fn partition_info_and_extract_use_the_selected_slot_and_sector_size() {
    let fixture = Fixture::new();
    let disk = fixture.0.join("Notes.img");
    let bytes = include_bytes!("../../../../tests/fixtures/disk/gpt-4096.img");
    fs::write(&disk, bytes).unwrap();
    let listing = success(cli("list", &disk, &["--json"]));
    let name = "Partition 2 - Files.img";
    let id = entry_id(&listing, name).to_string();
    let info = success(cli("info", &disk, &["--entry", &id, "--json"]));
    let details = info["data"]["entry_properties"][0]["format_details"]
        .as_array()
        .unwrap();
    for (key, value) in [
        ("Partition", "2"),
        ("Byte offset", "204800"),
        ("Sector size", "4096"),
        ("Length", "32768"),
    ] {
        assert!(
            details
                .iter()
                .any(|row| row["label"] == key && row["value"] == value),
            "{details:?}"
        );
    }
    let out = fixture.0.join("selected");
    success(cli(
        "extract",
        &disk,
        &["--json", "--entry", &id, "--output", out.to_str().unwrap()],
    ));
    assert_eq!(
        fs::read(out.join(name)).unwrap(),
        &bytes[50 * 4096..58 * 4096]
    );
    assert_eq!(fs::read_dir(out).unwrap().count(), 1);
    let raw = success(cli("list", &disk, &["--json", "--open-as", "raw-disk"]));
    entry_id(&raw, "Disk image.bin");
    assert_eq!(fs::read(&disk).unwrap(), bytes.as_slice());
}

#[test]
fn firmware_exports_keep_the_address_or_section_identity() {
    let fixture = Fixture::new();
    for (kind, input, path, payload) in [
        (
            "ihex",
            include_bytes!("../../../../tests/fixtures/firmware/sparse.ihex").as_slice(),
            "Data/0xFFFFFE00.bin",
            b"offset two\n".to_vec(),
        ),
        (
            "uefi",
            include_bytes!("../../../../tests/fixtures/firmware/nested.fv").as_slice(),
            "Files/001/Sections/002/Decoded/001/Data.bin",
            b"Archive section\n".repeat(20),
        ),
    ] {
        let file = fixture.0.join(format!("Sample.{kind}"));
        fs::write(&file, input).unwrap();
        let listing = success(cli("list", &file, &["--json"]));
        let id = entry_id(&listing, path);
        assert_eq!(
            id,
            entry_id(&success(cli("list", &file, &["--json"])), path)
        );
        let out = fixture.0.join(format!("{kind}.out"));
        success(cli(
            "extract",
            &file,
            &[
                "--json",
                "--entry",
                &id.to_string(),
                "--output",
                out.to_str().unwrap(),
            ],
        ));
        assert_eq!(fs::read(out.join(path)).unwrap(), payload);
        assert_eq!(fs::read(&file).unwrap(), input);
    }
}

#[test]
fn apple_archive_extracts_a_selected_file_from_a_package_or_standalone_frame() {
    let fixture = Fixture::new();
    for (name, bytes, root) in [
        (
            "Travel.aar",
            include_bytes!("../../../../tests/fixtures/apple-archive/linked.aar").as_slice(),
            "",
        ),
        (
            "Sample.pkg",
            include_bytes!("../../../../tests/fixtures/apple-archive/example.pkg").as_slice(),
            "Example/",
        ),
    ] {
        let file = fixture.0.join(name);
        fs::write(&file, bytes).unwrap();
        let listing = success(cli("list", &file, &["--json"]));
        let path = format!("{root}Documents/Notes.txt");
        let id = entry_id(&listing, &path);
        let out = fixture.0.join(format!("{name}.out"));
        success(cli(
            "extract",
            &file,
            &[
                "--json",
                "--entry",
                &id.to_string(),
                "--output",
                out.to_str().unwrap(),
            ],
        ));
        assert_eq!(fs::read(out.join(&path)).unwrap(), b"Blue color\n");
        assert!(!out.join(format!("{root}Documents/Pattern.bin")).exists());
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
}

#[test]
fn pe_resource_views_export_bitmap_and_original_by_id_and_keep_the_zip_alternative() {
    let fixture = Fixture::new();
    let archive = create_zip(&fixture.0, "contents.zip", &[("nested.txt", b"Notes\n")]);
    let setup = fixture.0.join("resources.bin");
    let mut program = include_bytes!("../../../../tests/fixtures/object-views/bitmap.bin").to_vec();
    let zip_id = format!("zip@{}", program.len());
    program.extend(fs::read(&archive).unwrap());
    fs::write(&setup, &program).unwrap();
    let listing = success(cli("list", &setup, &["--json"]));
    let image = include_bytes!("../../../../tests/fixtures/object-views/card.bmp");
    for (path, expected) in [
        ("Resources/BITMAP/103/1033.bin", &image[14..]),
        ("Converted/BITMAP/103/1033.bmp", image.as_slice()),
    ] {
        let id = entry_id(&listing, path).to_string();
        let dir = fixture.0.join(&id);
        success(cli(
            "extract",
            &setup,
            &[
                "--json",
                "--open-as",
                "pe@0",
                "--entry",
                &id,
                "--output",
                dir.to_str().unwrap(),
            ],
        ));
        assert_eq!(fs::read(dir.join(path)).unwrap(), expected);
    }
    let inside = success(cli("list", &setup, &["--json", "--open-as", &zip_id]));
    assert_eq!(entry_id(&inside, "nested.txt"), 0);
    let text = String::from_utf8(cli("info", &setup, &[]).stdout).unwrap();
    assert!(text.contains("Windows program resources (pe@0)"), "{text}");
    assert_eq!(fs::read(&setup).unwrap(), program);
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
    let mut child = Command::new(env!("CARGO_BIN_EXE_afc"))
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
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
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

/// An entry that holds the very archive it is in opens once, as an entry
/// of a file may hold anything, but the same bytes inside that copy are
/// refused as a cycle: no chain of `--inner` opens goes round without end.
/// The private copies are removed either way.
#[test]
fn an_entry_that_holds_its_own_archive_is_refused_as_a_cycle() {
    let fixture = Fixture::new();
    let path = fixture.0.join("itself.zip");
    let bytes = self_containing_zip();
    fs::write(&path, &bytes).unwrap();
    // The entry decodes, CRC-32 checked, to the archive itself.
    let tested = success(cli("test", &path, &["--json"]));
    assert_eq!(tested["data"]["report"]["damaged"], 0, "{tested}");
    let out = fixture.0.join("out");
    success(extract(&path, &out, &[]));
    assert_eq!(fs::read(out.join("itself.zip")).unwrap(), bytes);

    let temporary = fixture.0.join("tmp");
    fs::create_dir(&temporary).unwrap();
    let inner = |layers: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .arg("list")
            .arg("--json")
            .args(layers)
            .arg("--")
            .arg(&path)
            .env("TMPDIR", &temporary)
            .env("TMP", &temporary)
            .env("TEMP", &temporary)
            .output()
            .unwrap()
    };
    let once = success(inner(&["--inner", "0"]));
    assert_eq!(entry_id(&once, "itself.zip"), 0);
    let twice = archive_failure(inner(&["--inner", "0", "--inner", "0"]));
    assert_eq!(twice["data"]["error"]["kind"], "invalid_archive", "{twice}");
    assert!(
        twice["data"]["error"]["detail"]
            .as_str()
            .unwrap()
            .contains("holds the same bytes as an archive it is inside"),
        "{twice}"
    );
    assert_eq!(twice["data"]["inner"]["index"], 1, "{twice}");
    assert_eq!(
        twice["data"]["inner"]["inside"], "itself.zip › itself.zip",
        "{twice}"
    );
    assert_eq!(session_folders(&temporary), Vec::<PathBuf>::new());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

/// A revision from `list --inner` binds the whole chain: once the
/// enclosing file changes, even in an entry beside the inner archive, a
/// command given that revision stops with `source_changed` and writes
/// nothing.
#[test]
fn an_inner_revision_is_stale_once_the_enclosing_file_changes() {
    let fixture = Fixture::new();
    let outer = nested_fixture(&fixture);
    let listing = success(cli("list", &outer, &["--json"]));
    let inner = entry_id(&listing, "inner.zip").to_string();
    let nested = success(cli("list", &outer, &["--json", "--inner", &inner]));
    let revision = nested["data"]["metadata_revision"].as_str().unwrap();
    let destination = fixture.0.join("out");
    success(extract(
        &outer,
        &destination,
        &["--inner", &inner, "--metadata-revision", revision],
    ));
    fs::remove_dir_all(&destination).unwrap();

    // The same inner archive, beside other notes.
    let changed = create_zip(
        &fixture.0,
        "changed.zip",
        &[
            ("notes.txt", b"other notes\n"),
            ("inner.zip", &fs::read(fixture.0.join("inner.zip")).unwrap()),
        ],
    );
    fs::rename(&changed, &outer).unwrap();
    assert_eq!(
        entry_id(&success(cli("list", &outer, &["--json"])), "inner.zip").to_string(),
        inner
    );
    for (command, args) in [
        ("list", &["--json"][..]),
        ("info", &["--json"][..]),
        ("preview", &["--json", "--entry", "0"][..]),
    ] {
        let stale = archive_failure(cli(
            command,
            &outer,
            &[args, &["--inner", &inner, "--metadata-revision", revision]].concat(),
        ));
        assert_eq!(
            stale["data"]["error"]["kind"], "source_changed",
            "{command}"
        );
    }
    let stale = archive_failure(extract(
        &outer,
        &destination,
        &["--inner", &inner, "--metadata-revision", revision],
    ));
    assert_eq!(stale["data"]["error"]["kind"], "source_changed");
    assert!(!destination.exists());
}

/// `export-entry` reads an inner archive from a private copy made by the
/// command itself. A view revision taken before the enclosing file
/// changed no longer names that archive's view, so the export stops with
/// `source_changed`, writes nothing and leaves no copy behind.
#[test]
fn a_stale_view_of_an_inner_archive_exports_nothing() {
    let fixture = Fixture::new();
    let outer = nested_fixture(&fixture);
    let listing = success(cli("list", &outer, &["--json"]));
    let inner = entry_id(&listing, "inner.zip").to_string();
    let inventory = success(cli("inventory", &outer, &["--inner", &inner]));
    let view = inventory["view_revision"].as_str().unwrap().to_owned();
    let temporary = fixture.0.join("tmp");
    fs::create_dir(&temporary).unwrap();
    let export = |output: &Path| {
        Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["export", "entry", "--inner", &inner, "--entry", "0"])
            .args(["--json", "--view-revision", &view, "--output"])
            .arg(output)
            .arg("--")
            .arg(&outer)
            .env("TMPDIR", &temporary)
            .env("TMP", &temporary)
            .env("TEMP", &temporary)
            .output()
            .unwrap()
    };
    let current = fixture.0.join("current.txt");
    let exported = success(export(&current));
    assert_eq!(exported["data"]["bytes_written"], 10);
    assert_eq!(fs::read(&current).unwrap(), b"deep data\n");

    let changed = create_zip(
        &fixture.0,
        "changed.zip",
        &[
            ("notes.txt", b"other notes\n"),
            ("inner.zip", &fs::read(fixture.0.join("inner.zip")).unwrap()),
        ],
    );
    fs::rename(&changed, &outer).unwrap();
    let stale_output = fixture.0.join("stale.txt");
    let stale = archive_failure(export(&stale_output));
    assert_eq!(stale["data"]["error"]["kind"], "source_changed", "{stale}");
    assert!(!stale_output.exists());
    assert_eq!(session_folders(&temporary), Vec::<PathBuf>::new());
}

/// The bytes of one unit of the Deflate program below: every operation is
/// exactly this long, so an operation's bytes can be printed as literal
/// data by another and copied by a third.
const UNIT: usize = 10;

/// A ZIP whose one entry, `itself.zip`, decodes to the ZIP itself. It is
/// Russ Cox's Lempel-Ziv quine ("Zip Files All The Way Down", 2010) in
/// Deflate: a literal prints the bytes after it, a repeat copies the last
/// bytes printed, and the program prints the local header in front of it,
/// itself and the central directory after it. The CRC-32 the headers give
/// is the file's own, reached through four bytes of the archive comment.
fn self_containing_zip() -> Vec<u8> {
    const CRC: u32 = 0x0a7c_f0e5;
    let base = zip_around_its_program(CRC, [0; 4]);
    let base_crc = crc32(&base);
    // CRC-32 is linear in the bits it reads: find which bits of the four
    // free bytes turn the file's CRC-32 into the one its headers give.
    let mut basis: [Option<(u32, u32)>; 32] = [None; 32];
    for bit in 0..32 {
        let mut value =
            crc32(&zip_around_its_program(CRC, (1_u32 << bit).to_le_bytes())) ^ base_crc;
        let mut mask = 1_u32 << bit;
        for top in (0..32).rev() {
            if value >> top & 1 == 0 {
                continue;
            }
            match basis[top] {
                Some((known, known_mask)) => {
                    value ^= known;
                    mask ^= known_mask;
                }
                None => {
                    basis[top] = Some((value, mask));
                    break;
                }
            }
        }
    }
    let (mut wanted, mut free) = (base_crc ^ CRC, 0_u32);
    for top in (0..32).rev() {
        if wanted >> top & 1 == 1 {
            let (known, known_mask) = basis[top].expect("the free bytes reach every CRC-32");
            wanted ^= known;
            free ^= known_mask;
        }
    }
    let bytes = zip_around_its_program(CRC, free.to_le_bytes());
    assert_eq!(crc32(&bytes), CRC);
    bytes
}

/// The ZIP whose headers give `crc`, with `free` as the last four bytes of
/// its comment.
fn zip_around_its_program(crc: u32, free: [u8; 4]) -> Vec<u8> {
    const NAME: &[u8] = b"itself.zip";
    // Both lengths are whole units: 40 and 90 bytes.
    const COMMENT: usize = 12;
    let prefix_units = (30 + NAME.len()) / UNIT;
    let suffix_units = (46 + NAME.len() + 22 + COMMENT) / UNIT;
    assert_eq!((30 + NAME.len()) % UNIT, 0);
    assert_eq!((46 + NAME.len() + 22 + COMMENT) % UNIT, 0);
    let program_length =
        quine_program(&vec![0; prefix_units * UNIT], &vec![0; suffix_units * UNIT]).len();
    let total = (prefix_units + suffix_units) * UNIT + program_length;
    let (program, total) = (
        u32::try_from(program_length).unwrap(),
        u32::try_from(total).unwrap(),
    );
    let mut local = 0x0403_4b50_u32.to_le_bytes().to_vec();
    for field in [20_u16, 0, 8, 0, 0x21] {
        local.extend(field.to_le_bytes());
    }
    for field in [crc, program, total] {
        local.extend(field.to_le_bytes());
    }
    for field in [NAME.len() as u16, 0] {
        local.extend(field.to_le_bytes());
    }
    local.extend(NAME);
    let mut suffix = Vec::new();
    suffix.extend(0x0201_4b50_u32.to_le_bytes());
    for field in [20_u16, 20, 0, 8, 0, 0x21] {
        suffix.extend(field.to_le_bytes());
    }
    for field in [crc, program, total] {
        suffix.extend(field.to_le_bytes());
    }
    for field in [NAME.len() as u16, 0, 0, 0, 0] {
        suffix.extend(field.to_le_bytes());
    }
    for field in [0_u32, 0] {
        suffix.extend(field.to_le_bytes());
    }
    suffix.extend(NAME);
    let directory = suffix.len() as u32;
    suffix.extend(0x0605_4b50_u32.to_le_bytes());
    for field in [0_u16, 0, 1, 1] {
        suffix.extend(field.to_le_bytes());
    }
    suffix.extend(directory.to_le_bytes());
    suffix.extend((local.len() as u32 + program).to_le_bytes());
    suffix.extend((COMMENT as u16).to_le_bytes());
    suffix.extend(b"ArcForge");
    suffix.extend(free);
    let mut zip = local.clone();
    zip.extend(quine_program(&local, &suffix));
    zip.extend(&suffix);
    assert_eq!(zip.len() as u32, total);
    zip
}

/// The Deflate program that prints `prefix`, itself and `suffix`, each a
/// whole number of units. `L(n)` prints the `n` units after it and `R(n)`
/// copies the last `n` units printed.
fn quine_program(prefix: &[u8], suffix: &[u8]) -> Vec<u8> {
    let (p, s) = (prefix.len() / UNIT, suffix.len() / UNIT);
    let literal = |units: usize| deflate_literal(units);
    let repeat = |units: usize| deflate_repeat(units, units == s + 1);
    let mut program = Vec::new();
    let mut put = |parts: &[&[u8]]| parts.iter().for_each(|part| program.extend(*part));
    put(&[&literal(p + 1), prefix, &literal(p + 1)]);
    put(&[&repeat(p + 1)]);
    put(&[&literal(1), &repeat(p + 1)]);
    put(&[&literal(1), &literal(1)]);
    put(&[
        &literal(4),
        &repeat(p + 1),
        &literal(1),
        &literal(1),
        &literal(4),
    ]);
    put(&[&repeat(4)]);
    put(&[
        &literal(4),
        &repeat(4),
        &literal(4),
        &repeat(4),
        &literal(4),
    ]);
    put(&[&repeat(4)]);
    put(&[
        &literal(4),
        &repeat(4),
        &literal(0),
        &literal(0),
        &literal(s + 1),
    ]);
    put(&[&repeat(4)]);
    put(&[&literal(0), &literal(0)]);
    put(&[&literal(s + 1), &repeat(s + 1), suffix]);
    put(&[&repeat(s + 1)]);
    program
}

/// `L(units)`: four empty blocks of fixed codes, which only fill the
/// unit, then the header of a stored block of `units` units.
fn deflate_literal(units: usize) -> Vec<u8> {
    let mut bits = Bits::default();
    for _ in 0..4 {
        bits.empty_fixed_block();
    }
    bits.stored_header(u16::try_from(units * UNIT).unwrap(), false);
    let bytes = bits.bytes();
    assert_eq!(bytes.len(), UNIT);
    bytes
}

/// `R(units)`: a block of fixed codes that copies `units` units from as
/// far back, empty blocks to fill the unit, and an empty stored block that
/// ends it on a byte; the last one ends the stream.
fn deflate_repeat(units: usize, last: bool) -> Vec<u8> {
    let length = u32::try_from(units * UNIT).unwrap();
    (0..4)
        .map(|fill| {
            let mut bits = Bits::default();
            bits.number(0, 1);
            bits.number(1, 2);
            bits.copy(length, length);
            bits.code(0, 7);
            for _ in 0..fill {
                bits.empty_fixed_block();
            }
            bits.stored_header(0, last);
            bits.bytes()
        })
        .find(|bytes| bytes.len() == UNIT)
        .expect("a repeat fits one unit")
}

/// Deflate bits, packed from the low bit of each byte.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    /// `count` bits of `value`, low bit first, as Deflate stores numbers.
    fn number(&mut self, value: u32, count: u32) {
        self.0.extend((0..count).map(|bit| value >> bit & 1 == 1));
    }

    /// A Huffman code of `count` bits, high bit first.
    fn code(&mut self, value: u32, count: u32) {
        self.0
            .extend((0..count).rev().map(|bit| value >> bit & 1 == 1));
    }

    fn empty_fixed_block(&mut self) {
        self.number(0, 1);
        self.number(1, 2);
        self.code(0, 7);
    }

    fn stored_header(&mut self, length: u16, last: bool) {
        self.number(u32::from(last), 1);
        self.number(0, 2);
        while !self.0.len().is_multiple_of(8) {
            self.0.push(false);
        }
        self.number(length.into(), 16);
        self.number((!length).into(), 16);
    }

    /// A copy of `length` bytes from `distance` back, in fixed codes.
    fn copy(&mut self, length: u32, distance: u32) {
        const LENGTHS: [u32; 28] = [
            3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99,
            115, 131, 163, 195, 227,
        ];
        const LENGTH_EXTRA: [u32; 28] = [
            0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5,
        ];
        const DISTANCES: [u32; 16] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193];
        const DISTANCE_EXTRA: [u32; 16] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6];
        assert!((3..258).contains(&length) && (1..257).contains(&distance));
        let index = LENGTHS.iter().rposition(|&base| base <= length).unwrap();
        let symbol = 257 + index as u32;
        if symbol < 280 {
            self.code(symbol - 256, 7);
        } else {
            self.code(0xc0 + symbol - 280, 8);
        }
        self.number(length - LENGTHS[index], LENGTH_EXTRA[index]);
        let index = DISTANCES
            .iter()
            .rposition(|&base| base <= distance)
            .unwrap();
        self.code(index as u32, 5);
        self.number(distance - DISTANCES[index], DISTANCE_EXTRA[index]);
    }

    fn bytes(&self) -> Vec<u8> {
        assert_eq!(self.0.len() % 8, 0);
        self.0
            .chunks(8)
            .map(|byte| {
                byte.iter()
                    .enumerate()
                    .fold(0, |value, (bit, &set)| value | u8::from(set) << bit)
            })
            .collect()
    }
}

pub(super) fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                crc >> 1 ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
